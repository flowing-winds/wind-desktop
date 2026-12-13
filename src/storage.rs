use std::env;
use std::ffi::{c_void, OsString};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::slice;

use chrono::Local;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};

use crate::models::{Category, Item, Library, Settings, Theme};
use crate::desktop;

const CURRENT_SCHEMA_VERSION: u32 = 1;
const BACKUP_LIMIT: usize = 3;

#[derive(Debug, Clone)]
pub struct StoragePaths {
    pub roaming_root: PathBuf,
    pub local_root: PathBuf,
    pub settings_file: PathBuf,
    pub library_file: PathBuf,
    pub legacy_file: PathBuf,
    pub assets_dir: PathBuf,
    pub icons_dir: PathBuf,
    pub backgrounds_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub migration_marker: PathBuf,
}

impl StoragePaths {
    pub fn discover() -> Result<Self, String> {
        let (roaming_root, local_root) = if let Some(home) = env::var_os("WIND_DESKTOP_HOME") {
            if home.is_empty() {
                default_storage_roots()?
            } else {
                let root = PathBuf::from(home);
                (root.clone(), root)
            }
        } else {
            default_storage_roots()?
        };

        let roaming_root = roaming_root.join("WindDesktop");
        let local_root = local_root.join("WindDesktop");
        let assets_dir = local_root.join("assets");

        Ok(Self {
            settings_file: roaming_root.join("settings.json"),
            library_file: local_root.join("library.json"),
            legacy_file: roaming_root.join("data.json"),
            icons_dir: assets_dir.join("icons"),
            backgrounds_dir: assets_dir.join("backgrounds"),
            backups_dir: local_root.join("backups"),
            logs_dir: local_root.join("logs"),
            cache_dir: local_root.join("cache"),
            migration_marker: local_root.join("migration-v1.done"),
            assets_dir,
            roaming_root,
            local_root,
        })
    }

    pub fn ensure_directories(&self) -> Result<(), String> {
        for path in [
            &self.roaming_root,
            &self.local_root,
            &self.assets_dir,
            &self.icons_dir,
            &self.backgrounds_dir,
            &self.backups_dir,
            &self.logs_dir,
            &self.cache_dir,
        ] {
            fs::create_dir_all(path).map_err(|error| {
                format!("failed to create directory {}: {error}", path.display())
            })?;
        }
        Ok(())
    }
}

fn default_storage_roots() -> Result<(PathBuf, PathBuf), String> {
    let roaming = known_folder(&FOLDERID_RoamingAppData)?;
    let local = known_folder(&FOLDERID_LocalAppData)?;
    Ok((roaming, local))
}

fn known_folder(id: &windows_sys::core::GUID) -> Result<PathBuf, String> {
    let mut raw: *mut u16 = null_mut();
    let result = unsafe {
        SHGetKnownFolderPath(
            id,
            KF_FLAG_DEFAULT as u32,
            null_mut(),
            &mut raw as *mut *mut u16,
        )
    };
    if result < 0 {
        return Err(format!("SHGetKnownFolderPath failed with HRESULT 0x{result:08X}"));
    }
    if raw.is_null() {
        return Err("SHGetKnownFolderPath returned a null path".to_string());
    }

    let length = unsafe { (0usize..).take_while(|index| *raw.add(*index) != 0).count() };
    let value = OsString::from_wide(unsafe { slice::from_raw_parts(raw, length) });
    unsafe {
        CoTaskMemFree(raw as *const c_void);
    }
    Ok(PathBuf::from(value))
}

#[derive(Debug)]
struct Loaded<T> {
    value: T,
    from_backup: bool,
}

#[derive(Debug)]
pub struct AppData {
    pub settings: Settings,
    pub library: Library,
    pub paths: StoragePaths,
}

impl AppData {
    pub fn load() -> Result<Self, String> {
        let paths = StoragePaths::discover()?;
        paths.ensure_directories()?;

        let settings_loaded = load_json_with_backups::<Settings>(
            &paths.settings_file,
            &paths.backups_dir,
            "settings",
        )?;
        let library_loaded = load_json_with_backups::<Library>(
            &paths.library_file,
            &paths.backups_dir,
            "library",
        )?;

        let settings_exists = paths.settings_file.is_file();
        let library_exists = paths.library_file.is_file();
        let legacy_needed = (!settings_exists || !library_exists) && paths.legacy_file.is_file();
        let legacy = if legacy_needed {
            Some(load_legacy_state(&paths)?)
        } else {
            None
        };

        let mut save_settings = !settings_exists;
        let mut save_library = !library_exists;
        let mut migrated = false;

        let mut settings = if let Some(loaded) = settings_loaded {
            save_settings |= loaded.from_backup;
            loaded.value
        } else if let Some(legacy) = legacy.as_ref() {
            migrated = true;
            settings_from_legacy(legacy, &paths)?
        } else {
            Settings::default()
        };

        let mut library = if let Some(loaded) = library_loaded {
            save_library |= loaded.from_backup;
            loaded.value
        } else if let Some(legacy) = legacy.as_ref() {
            migrated = true;
            library_from_legacy(legacy, &paths)?
        } else {
            Library::default()
        };

        settings.normalize();
        library.normalize();

        if settings.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(format!(
                "settings schema version {} is newer than supported version {}",
                settings.schema_version, CURRENT_SCHEMA_VERSION
            ));
        }
        if library.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(format!(
                "library schema version {} is newer than supported version {}",
                library.schema_version, CURRENT_SCHEMA_VERSION
            ));
        }

        let app_data = Self {
            settings,
            library,
            paths,
        };

        if save_settings || migrated {
            app_data.save_settings()?;
        }
        if save_library || migrated {
            app_data.save_library()?;
        }
        if migrated {
            let marker = format!(
                "migratedAt={}\nlegacySource={}\n",
                Local::now().to_rfc3339(),
                app_data.paths.legacy_file.display()
            );
            let _ = fs::write(&app_data.paths.migration_marker, marker);
        }

        Ok(app_data)
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_settings()?;
        self.save_library()
    }

    pub fn save_settings(&self) -> Result<(), String> {
        write_json_atomic(
            &self.paths.settings_file,
            &self.paths.backups_dir,
            "settings",
            &self.settings,
        )
    }

    pub fn save_library(&self) -> Result<(), String> {
        write_json_atomic(
            &self.paths.library_file,
            &self.paths.backups_dir,
            "library",
            &self.library,
        )
    }

    pub fn transfer_items(
        &mut self, source: &str, target: &str, ids: &[String], columns: u32,
    ) -> Result<Vec<String>, String> {
        let previous = self.library.clone();
        let selected = ids.iter().cloned().collect();
        let moving = desktop::transfer_items(&mut self.library, source, target, &selected, columns)?;
        if !moving.is_empty() {
            if let Err(error) = self.save_library() {
                self.library = previous;
                return Err(error);
            }
        }
        Ok(moving)
    }
}

pub fn import_icon(source: &Path, paths: &StoragePaths) -> Result<String, String> {
    if !source.is_file() {
        return Err("请选择有效的图标文件".to_string());
    }
    let file_name = source
        .file_name()
        .ok_or_else(|| "图标文件缺少文件名".to_string())?;
    let destination = unique_destination(&paths.icons_dir, file_name);
    fs::copy(source, &destination).map_err(|error| {
        format!(
            "复制图标到资源目录失败 {}: {error}",
            destination.display()
        )
    })?;
    let stored_name = destination
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "图标文件名不是有效 Unicode".to_string())?;
    Ok(format!("icons/{stored_name}"))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LegacyState {
    version: u32,
    theme: Theme,
    categories: Vec<Category>,
    items: Vec<Item>,
    item_order: Vec<String>,
}

fn load_legacy_state(paths: &StoragePaths) -> Result<LegacyState, String> {
    let candidates = [
        paths.legacy_file.clone(),
        paths.legacy_file.with_extension("json.bak.1"),
        paths.legacy_file.with_extension("json.bak.2"),
        paths.legacy_file.with_extension("json.bak.3"),
    ];
    let mut last_error = None;
    for candidate in candidates {
        if !candidate.is_file() {
            continue;
        }
        match read_json_file::<LegacyState>(&candidate) {
            Ok(state) => {
                if state.version > CURRENT_SCHEMA_VERSION {
                    return Err(format!(
                        "legacy schema version {} is newer than supported version {}",
                        state.version, CURRENT_SCHEMA_VERSION
                    ));
                }
                return Ok(state);
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| "legacy data.json was not found".to_string()))
}

fn settings_from_legacy(legacy: &LegacyState, paths: &StoragePaths) -> Result<Settings, String> {
    let mut settings = Settings {
        schema_version: CURRENT_SCHEMA_VERSION,
        theme: legacy.theme.clone(),
        ..Settings::default()
    };

    if let Some(background) = settings.theme.background_image.take() {
        settings.theme.background_image = Some(migrate_asset_reference(
            &background,
            &paths.backgrounds_dir,
            "backgrounds",
        )?);
    }
    Ok(settings)
}

fn library_from_legacy(legacy: &LegacyState, paths: &StoragePaths) -> Result<Library, String> {
    let mut library = Library {
        schema_version: CURRENT_SCHEMA_VERSION,
        categories: legacy.categories.clone(),
        items: legacy.items.clone(),
        item_order: legacy.item_order.clone(),
        ..Library::default()
    };

    for item in &mut library.items {
        if let Some(icon) = item.icon_url.take() {
            item.icon_url = Some(migrate_asset_reference(
                &icon,
                &paths.icons_dir,
                "icons",
            )?);
        }
    }
    Ok(library)
}

fn migrate_asset_reference(
    value: &str,
    destination_dir: &Path,
    relative_prefix: &str,
) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("data:")
        || value.starts_with("file://")
    {
        return Ok(value.to_string());
    }

    let source = Path::new(value);
    if !source.is_absolute() {
        return Ok(value.replace('\\', "/"));
    }
    if !source.is_file() {
        return Ok(value.to_string());
    }

    let file_name = source
        .file_name()
        .ok_or_else(|| format!("asset path has no file name: {}", source.display()))?;
    fs::create_dir_all(destination_dir).map_err(|error| {
        format!(
            "failed to create asset directory {}: {error}",
            destination_dir.display()
        )
    })?;
    let destination = unique_destination(destination_dir, file_name);
    fs::copy(source, &destination).map_err(|error| {
        format!(
            "failed to copy asset {} to {}: {error}",
            source.display(),
            destination.display()
        )
    })?;

    let migrated_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("asset file name is not valid UTF-8: {}", destination.display()))?;
    Ok(format!("{relative_prefix}/{migrated_name}"))
}

fn unique_destination(directory: &Path, file_name: &std::ffi::OsStr) -> PathBuf {
    let direct = directory.join(file_name);
    if !direct.exists() {
        return direct;
    }

    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("asset");
    let extension = path.extension().and_then(|value| value.to_str());

    for index in 2..10_000 {
        let candidate_name = match extension {
            Some(extension) => format!("{stem}-{index}.{extension}"),
            None => format!("{stem}-{index}"),
        };
        let candidate = directory.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    directory.join(format!("{stem}-{}", std::process::id()))
}

fn load_json_with_backups<T: DeserializeOwned>(
    path: &Path,
    backups_dir: &Path,
    prefix: &str,
) -> Result<Option<Loaded<T>>, String> {
    if !path.is_file() {
        return Ok(None);
    }

    match read_json_file(path) {
        Ok(value) => Ok(Some(Loaded {
            value,
            from_backup: false,
        })),
        Err(primary_error) => {
            for backup in matching_backups(backups_dir, prefix)? {
                if let Ok(value) = read_json_file(&backup) {
                    return Ok(Some(Loaded {
                        value,
                        from_backup: true,
                    }));
                }
            }
            Err(primary_error)
        }
    }
}

fn read_json_file<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    serde_json::from_str(&contents)
        .map_err(|error| format!("failed to parse {}: {error}", path.display()))
}

fn write_json_atomic<T: Serialize>(
    target: &Path,
    backups_dir: &Path,
    prefix: &str,
    value: &T,
) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("target has no parent: {}", target.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
    fs::create_dir_all(backups_dir).map_err(|error| {
        format!(
            "failed to create backup directory {}: {error}",
            backups_dir.display()
        )
    })?;

    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("failed to serialize {}: {error}", target.display()))?;
    bytes.push(b'\n');

    if target.is_file() {
        create_backup(target, backups_dir, prefix)?;
    }

    let file_name = target
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("data.json");
    let temporary = target.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));

    let write_result = (|| -> Result<(), String> {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temporary)
            .map_err(|error| {
                format!("failed to open temporary file {}: {error}", temporary.display())
            })?;
        file.write_all(&bytes)
            .map_err(|error| format!("failed to write {}: {error}", temporary.display()))?;
        file.sync_all()
            .map_err(|error| format!("failed to flush {}: {error}", temporary.display()))?;
        drop(file);
        replace_file(&temporary, target)
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    write_result?;
    let _ = prune_backups(backups_dir, prefix);
    Ok(())
}

fn create_backup(target: &Path, backups_dir: &Path, prefix: &str) -> Result<(), String> {
    let now = Local::now();
    let timestamp = format!(
        "{}-{:09}",
        now.format("%Y%m%d-%H%M%S"),
        now.timestamp_subsec_nanos()
    );
    let destination = backups_dir.join(format!("{prefix}-{timestamp}.json"));
    fs::copy(target, &destination).map_err(|error| {
        format!(
            "failed to back up {} to {}: {error}",
            target.display(),
            destination.display()
        )
    })?;
    Ok(())
}

fn matching_backups(backups_dir: &Path, prefix: &str) -> Result<Vec<PathBuf>, String> {
    if !backups_dir.is_dir() {
        return Ok(Vec::new());
    }
    let prefix_with_dash = format!("{prefix}-");
    let mut files = Vec::new();
    for entry in fs::read_dir(backups_dir)
        .map_err(|error| format!("failed to read {}: {error}", backups_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("failed to read backup entry: {error}"))?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_file() && name.starts_with(&prefix_with_dash) && name.ends_with(".json") {
            files.push(path);
        }
    }
    files.sort_by(|left, right| right.file_name().cmp(&left.file_name()));
    Ok(files)
}

fn prune_backups(backups_dir: &Path, prefix: &str) -> Result<(), String> {
    for backup in matching_backups(backups_dir, prefix)?.into_iter().skip(BACKUP_LIMIT) {
        fs::remove_file(&backup)
            .map_err(|error| format!("failed to remove old backup {}: {error}", backup.display()))?;
    }
    Ok(())
}

fn replace_file(source: &Path, target: &Path) -> Result<(), String> {
    let source_wide: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let target_wide: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        MoveFileExW(
            source_wide.as_ptr(),
            target_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(format!(
            "failed to replace {}: {}",
            target.display(),
            std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct TestDocument {
        value: u32,
    }

    fn unique_test_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "wind-desktop-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn legacy_state_deserializes_existing_schema() {
        let json = r##"
        {
          "version": 1,
          "theme": {
            "mode": "dark",
            "backgroundImage": null,
            "clock": { "show": true, "size": 4.5, "color": "#fff", "shadow": true },
            "icon": { "size": 60, "radius": 16, "opacity": 1.0, "gap": 50, "showName": true }
          },
          "categories": [
            { "id": "General", "label": "常用", "icon": "home", "isCustom": false }
          ],
          "items": [
            { "id": "one", "name": "Example", "path": "C:\\Example.lnk", "kind": "file", "category": "General" }
          ],
          "itemOrder": ["one"]
        }
        "##;
        let state: LegacyState = serde_json::from_str(json).unwrap();
        assert_eq!(state.categories.len(), 1);
        assert_eq!(state.items.len(), 1);
        assert_eq!(state.item_order, vec!["one"]);
    }

    #[test]
    fn asset_migration_copies_file_and_returns_relative_path() {
        let root = unique_test_dir("asset");
        let source_dir = root.join("source");
        let destination_dir = root.join("assets").join("icons");
        fs::create_dir_all(&source_dir).unwrap();
        let source = source_dir.join("icon.png");
        fs::write(&source, b"icon-bytes").unwrap();

        let stored = migrate_asset_reference(
            source.to_str().unwrap(),
            &destination_dir,
            "icons",
        )
        .unwrap();

        assert_eq!(stored, "icons/icon.png");
        assert_eq!(
            fs::read(destination_dir.join("icon.png")).unwrap(),
            b"icon-bytes".as_slice()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn atomic_write_replaces_document_and_creates_backup() {
        let root = unique_test_dir("atomic");
        let target = root.join("settings.json");
        let backups = root.join("backups");

        write_json_atomic(&target, &backups, "settings", &TestDocument { value: 1 }).unwrap();
        write_json_atomic(&target, &backups, "settings", &TestDocument { value: 2 }).unwrap();

        let current: TestDocument = read_json_file(&target).unwrap();
        assert_eq!(current.value, 2);
        let backup_files = matching_backups(&backups, "settings").unwrap();
        assert_eq!(backup_files.len(), 1);
        let previous: TestDocument = read_json_file(&backup_files[0]).unwrap();
        assert_eq!(previous.value, 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn category_transfer_persists_once_and_save_failure_restores_the_library() {
        let root = unique_test_dir("transfer");
        let mut paths = StoragePaths::discover().unwrap();
        paths.library_file = root.join("library.json");
        paths.backups_dir = root.join("backups");
        let mut data = AppData { settings: Settings::default(), library: Library::default(), paths };
        data.library.categories.push(Category { id: "work".into(), ..Category::default() });
        data.library.items = vec![Item { id: "a".into(), ..Item::default() },
            Item { id: "b".into(), ..Item::default() }];
        data.library.normalize();
        data.save_library().unwrap();
        assert_eq!(data.transfer_items("General", "work", &["b".into(), "a".into()], 4).unwrap(), ["a", "b"]);
        let persisted: Library = read_json_file(&data.paths.library_file).unwrap();
        let before = serde_json::to_value(&data.library).unwrap();
        assert_eq!(serde_json::to_value(persisted).unwrap(), before);
        assert_eq!(matching_backups(&data.paths.backups_dir, "library").unwrap().len(), 1);
        let bytes = fs::read(&data.paths.library_file).unwrap();
        let blocked = root.join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        data.paths.backups_dir = blocked;
        assert!(data.transfer_items("work", "General", &["a".into(), "b".into()], 4).is_err());
        assert_eq!(serde_json::to_value(&data.library).unwrap(), before);
        assert_eq!(fs::read(&data.paths.library_file).unwrap(), bytes);
        fs::remove_dir_all(root).unwrap();
    }
}
