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
    pub search_file: PathBuf,
    pub search_assets_dir: PathBuf,
    pub search_wallpapers_dir: PathBuf,
    pub search_icons_dir: PathBuf,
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
        let search_assets_dir = assets_dir.join("search");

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
            search_file: roaming_root.join("search.json"),
            search_wallpapers_dir: search_assets_dir.join("wallpapers"),
            search_icons_dir: search_assets_dir.join("icons"),
            search_assets_dir,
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
            &self.search_assets_dir,
            &self.search_wallpapers_dir,
            &self.search_icons_dir,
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
pub(crate) struct Loaded<T> {
    pub(crate) value: T,
    pub(crate) from_backup: bool,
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
            let message = format!(
                "设置文件版本较新（{}），当前程序仅支持版本 {}，请更新 Wind Desktop 后再试。",
                settings.schema_version, CURRENT_SCHEMA_VERSION
            );
            crate::logging::error("storage", &message);
            return Err(message);
        }
        if library.schema_version > CURRENT_SCHEMA_VERSION {
            let message = format!(
                "数据文件版本较新（{}），当前程序仅支持版本 {}，请更新 Wind Desktop 后再试。",
                library.schema_version, CURRENT_SCHEMA_VERSION
            );
            crate::logging::error("storage", &message);
            return Err(message);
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
            crate::logging::info("storage", &format!(
                "migrated legacy data.json into {}", app_data.paths.local_root.display()
            ));
        }

        Ok(app_data)
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_settings()?;
        self.save_library()
    }

    pub fn save_settings(&self) -> Result<(), String> {
        let result = write_json_atomic(
            &self.paths.settings_file,
            &self.paths.backups_dir,
            "settings",
            &self.settings,
        );
        if let Err(error) = &result {
            crate::logging::error("storage", &format!("无法保存设置：{error}"));
        }
        result
    }

    pub fn save_library(&self) -> Result<(), String> {
        let result = write_json_atomic(
            &self.paths.library_file,
            &self.paths.backups_dir,
            "library",
            &self.library,
        );
        if let Err(error) = &result {
            crate::logging::error("storage", &format!("无法保存数据：{error}"));
        }
        result
    }

    pub fn apply_settings(&mut self, mut settings: Settings) -> Result<(), String> {
        settings.normalize();
        let previous = std::mem::replace(&mut self.settings, settings);
        if let Err(error) = self.save_settings() {
            self.settings = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn transfer_items(
        &mut self, source: &str, target: &str, ids: &[String], size: desktop::PageSize,
    ) -> Result<Vec<String>, String> {
        let previous = self.library.clone();
        let selected = ids.iter().cloned().collect();
        let moving = desktop::transfer_items(&mut self.library, source, target, &selected, size)?;
        if !moving.is_empty() {
            if let Err(error) = self.save_library() {
                self.library = previous;
                return Err(error);
            }
        }
        Ok(moving)
    }
}

pub(crate) const MAX_ICON_BYTES: u64 = 4 * 1024 * 1024;
/// Formats the icon loader can draw: SVG through resvg, the rest through GDI+.
pub(crate) const ICON_EXTENSIONS: [&str; 8] = ["svg", "png", "jpg", "jpeg", "bmp", "gif", "ico", "webp"];

pub fn import_icon(source: &Path, paths: &StoragePaths) -> Result<String, String> {
    import_icon_into(source, &paths.icons_dir, "icons")
}

/// Copies a validated icon into `dest_dir` and returns a reference relative to
/// the assets directory (`{relative_prefix}/{file}`).
pub(crate) fn import_icon_into(
    source: &Path,
    dest_dir: &Path,
    relative_prefix: &str,
) -> Result<String, String> {
    if !source.is_file() {
        return Err("请选择有效的图标文件".to_string());
    }
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    if !ICON_EXTENSIONS.contains(&extension.as_str()) {
        return Err("自定义图标支持 SVG、PNG、JPG、BMP、GIF、ICO 和 WebP。".to_string());
    }
    let size = fs::metadata(source)
        .map_err(|error| format!("无法读取图标文件：{error}"))?
        .len();
    if size == 0 {
        return Err("图标文件为空".to_string());
    }
    if size > MAX_ICON_BYTES {
        return Err("图标文件超过 4 MB".to_string());
    }
    if extension == "svg" {
        // Reject broken SVG now instead of silently falling back to a system icon later.
        crate::svg_icons::validate_file(source)?;
    }
    fs::create_dir_all(dest_dir)
        .map_err(|error| format!("创建图标目录失败 {}: {error}", dest_dir.display()))?;
    let file_name = source
        .file_name()
        .ok_or_else(|| "图标文件缺少文件名".to_string())?;
    let destination = unique_destination(dest_dir, file_name);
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
    Ok(format!("{relative_prefix}/{stored_name}"))
}

pub(crate) const MAX_BACKGROUND_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SETTINGS_EXPORT_BYTES: u64 = 128 * 1024 * 1024;

pub(crate) fn background_extension(path: &Path) -> Result<String, String> {
    let extension = path.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
        return Err("背景图片支持 PNG、JPG、BMP 和 WebP。".into());
    }
    Ok(extension)
}

pub fn import_background(source: &Path, paths: &StoragePaths) -> Result<String, String> {
    background_extension(source)?;
    let size = fs::metadata(source).map_err(|e| format!("无法读取背景图片：{e}"))?.len();
    if size == 0 || size > MAX_BACKGROUND_BYTES { return Err("请选择小于 16 MB 的非空背景图片。".into()); }
    fs::create_dir_all(&paths.backgrounds_dir).map_err(|e| e.to_string())?;
    let name = source.file_name().ok_or("背景图片缺少文件名")?;
    let destination = unique_destination(&paths.backgrounds_dir, name);
    fs::copy(source, &destination).map_err(|e| format!("复制背景图片失败：{e}"))?;
    Ok(format!("backgrounds/{}", destination.file_name().unwrap().to_string_lossy()))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsExport {
    format: String,
    version: u32,
    settings: Settings,
    background: Option<ExportBackground>,
}

#[derive(Serialize, Deserialize)]
struct ExportBackground { extension: String, bytes: Vec<u8> }

pub fn export_settings(path: &Path, settings: &Settings, paths: &StoragePaths) -> Result<(), String> {
    // Embedded image bytes make the settings file independent of this computer's paths.
    let background = if let Some(reference) = settings.theme.background_image.as_ref() {
        let source = Path::new(reference);
        let source = if source.is_absolute() { source.to_path_buf() } else { paths.assets_dir.join(source) };
        let extension = background_extension(&source)?;
        let size = fs::metadata(&source).map_err(|e| format!("无法导出背景图片：{e}"))?.len();
        if size == 0 || size > MAX_BACKGROUND_BYTES { return Err("背景图片为空或超过 16 MB。".into()); }
        Some(ExportBackground { extension, bytes: fs::read(source).map_err(|e| e.to_string())? })
    } else { None };
    let mut settings = settings.clone();
    settings.theme.background_image = None;
    let export = SettingsExport { format: "wind-desktop-settings".into(), version: 1, settings, background };
    // Compact JSON keeps a 16 MB embedded image below the import size limit.
    let bytes = serde_json::to_vec(&export).map_err(|e| e.to_string())?;
    write_json_bytes_atomic(path, &paths.backups_dir, "settings-export", bytes)
}

pub fn import_settings(path: &Path, paths: &StoragePaths) -> Result<Settings, String> {
    let size = fs::metadata(path).map_err(|e| format!("无法读取配置：{e}"))?.len();
    if size > MAX_SETTINGS_EXPORT_BYTES { return Err("配置文件超过 128 MB。".into()); }
    let value: serde_json::Value = read_json_file(path).map_err(|e| format!("配置文件格式错误：{e}"))?;
    let (mut settings, background) = if value.get("format").is_some() {
        let export: SettingsExport = serde_json::from_value(value).map_err(|e| format!("配置文件格式错误：{e}"))?;
        if export.format != "wind-desktop-settings" || export.version != 1 {
            return Err("不支持此配置文件类型或版本。".into());
        }
        (export.settings, export.background)
    } else {
        if !value.get("theme").is_some_and(|v| v.is_object()) {
            return Err("配置文件缺少 theme 设置。".into());
        }
        (serde_json::from_value::<Settings>(value).map_err(|e| format!("配置文件格式错误：{e}"))?, None)
    };
    if settings.schema_version > CURRENT_SCHEMA_VERSION { return Err("配置版本较新，请更新应用后导入。".into()); }
    if !crate::models::HotkeySettings::valid(settings.hotkey.modifiers,settings.hotkey.key) {
        return Err("配置中的热键无效。".into());
    }
    if let Some(background) = background {
        let extension = background_extension(Path::new(&format!("background.{}",background.extension)))?;
        if background.bytes.is_empty() || background.bytes.len() as u64 > MAX_BACKGROUND_BYTES {
            return Err("配置中的背景图片为空或超过 16 MB。".into());
        }
        fs::create_dir_all(&paths.backgrounds_dir).map_err(|e| e.to_string())?;
        let destination = unique_destination(&paths.backgrounds_dir, std::ffi::OsStr::new(&format!("imported.{extension}")));
        fs::write(&destination,background.bytes).map_err(|e| format!("保存背景图片失败：{e}"))?;
        settings.theme.background_image = Some(format!("backgrounds/{}",destination.file_name().unwrap().to_string_lossy()));
    } else if let Some(reference) = settings.theme.background_image.as_ref() {
        let source = Path::new(reference);
        let source = if source.is_absolute() { source.to_path_buf() } else {
            // Standalone settings.json may refer to this installation's existing assets.
            paths.assets_dir.join(source)
        };
        settings.theme.background_image = Some(import_background(&source,paths)?);
    }
    settings.normalize();
    Ok(settings)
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
                        "旧版数据文件版本较新（{}），当前程序仅支持版本 {}，请更新 Wind Desktop 后再试。",
                        state.version, CURRENT_SCHEMA_VERSION
                    ));
                }
                return Ok(state);
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(match last_error {
        Some(error) => format!("旧版数据文件 data.json 已损坏或无法读取：{error}"),
        None => "未找到旧版数据文件 data.json。".to_string(),
    })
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

pub(crate) fn unique_destination(directory: &Path, file_name: &std::ffi::OsStr) -> PathBuf {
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

pub(crate) fn load_json_with_backups<T: DeserializeOwned>(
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
                    crate::logging::warn("storage", &format!(
                        "{prefix} 文件 {} 无法读取（{primary_error}），已从备份 {} 恢复",
                        path.display(), backup.display()
                    ));
                    return Ok(Some(Loaded {
                        value,
                        from_backup: true,
                    }));
                }
            }
            let label = match prefix {
                "settings" => "设置文件",
                "search" => "搜索面板配置",
                _ => "数据文件",
            };
            let message = format!(
                "{label}已损坏或无法读取，且没有可用备份：{}\n{primary_error}\n请修复该文件，或将其移走后重新启动。",
                path.display()
            );
            crate::logging::error("storage", &message);
            Err(message)
        }
    }
}

fn read_json_file<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
    serde_json::from_str(&contents)
        .map_err(|error| format!("无法解析 {}：{error}", path.display()))
}

pub(crate) fn write_json_atomic<T: Serialize>(
    target: &Path,
    backups_dir: &Path,
    prefix: &str,
    value: &T,
) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("failed to serialize {}: {error}", target.display()))?;
    write_json_bytes_atomic(target,backups_dir,prefix,bytes)
}

fn write_json_bytes_atomic(target: &Path, backups_dir: &Path, prefix: &str, mut bytes: Vec<u8>) -> Result<(), String> {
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
    fn corrupted_document_recovers_from_backup_and_reports_readable_errors() {
        let root = unique_test_dir("recovery");
        let target = root.join("settings.json");
        let backups = root.join("backups");
        write_json_atomic(&target, &backups, "settings", &TestDocument { value: 1 }).unwrap();
        write_json_atomic(&target, &backups, "settings", &TestDocument { value: 2 }).unwrap();

        fs::write(&target, b"{ not valid json").unwrap();
        let loaded = load_json_with_backups::<TestDocument>(&target, &backups, "settings")
            .unwrap().expect("backup should be used");
        assert!(loaded.from_backup);
        assert_eq!(loaded.value.value, 1);

        for backup in matching_backups(&backups, "settings").unwrap() {
            fs::write(backup, b"broken backup").unwrap();
        }
        let error = load_json_with_backups::<TestDocument>(&target, &backups, "settings").unwrap_err();
        assert!(error.contains("设置文件已损坏或无法读取，且没有可用备份"), "{error}");
        assert!(error.contains("settings.json"), "{error}");
        assert!(error.contains("请修复该文件"), "{error}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn settings_save_failure_keeps_memory_and_disk_and_preserves_unknown_fields() {
        let root = unique_test_dir("settings-rollback");
        let mut paths = StoragePaths::discover().unwrap();
        paths.settings_file = root.join("settings.json"); paths.backups_dir = root.join("backups");
        let mut data = AppData { settings: Settings::default(), library: Library::default(), paths };
        data.settings.extra.insert("future".into(),serde_json::json!(42));
        data.save_settings().unwrap();
        let mut draft = data.settings.clone(); draft.theme.mode = "dark".into();
        data.apply_settings(draft).unwrap();
        let before = fs::read(&data.paths.settings_file).unwrap();
        let blocked = root.join("blocked"); fs::write(&blocked,b"file").unwrap();
        data.paths.backups_dir = blocked;
        let mut draft = data.settings.clone(); draft.theme.mode = "light".into();
        assert!(data.apply_settings(draft).is_err());
        assert_eq!(data.settings.theme.mode,"dark");
        assert_eq!(data.settings.extra["future"],42);
        assert_eq!(fs::read(&data.paths.settings_file).unwrap(),before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn settings_export_round_trip_carries_background_and_does_not_touch_library() {
        let root = unique_test_dir("settings-roundtrip");
        let mut paths = StoragePaths::discover().unwrap();
        paths.assets_dir = root.join("assets"); paths.backgrounds_dir = paths.assets_dir.join("backgrounds");
        paths.backups_dir = root.join("backups"); paths.library_file = root.join("library.json");
        fs::write(&paths.library_file,b"library stays unchanged").unwrap();
        let source = root.join("背景.png"); fs::write(&source,b"background bytes").unwrap();
        let mut settings = Settings::default();
        settings.theme.background_image = Some(import_background(&source,&paths).unwrap());
        settings.theme.icon.size = 100; settings.theme.icon.extra.insert("future".into(),serde_json::json!(true));
        settings.theme.sidebar_width = 240; settings.theme.clock.set_size_px(73);
        settings.hotkey.modifiers = 6; settings.hotkey.key = 0x4b;
        let target = root.join("export.json"); export_settings(&target,&settings,&paths).unwrap();
        // The source installation's asset can disappear after exporting.
        fs::remove_file(paths.assets_dir.join(settings.theme.background_image.as_ref().unwrap())).unwrap();
        let imported = import_settings(&target,&paths).unwrap();
        assert_eq!(imported.hotkey.label(),"Ctrl + Shift + K");
        assert_eq!(imported.theme.icon.size,100);
        assert_eq!(imported.theme.sidebar_width,240);
        assert_eq!(imported.theme.clock.size_px(),73);
        assert_eq!(imported.theme.icon.extra["future"],true);
        assert_eq!(fs::read(paths.assets_dir.join(imported.theme.background_image.unwrap())).unwrap(),b"background bytes");
        assert_eq!(fs::read(&paths.library_file).unwrap(),b"library stays unchanged");
        fs::write(&target,b"{}").unwrap(); assert!(import_settings(&target,&paths).is_err());
        fs::write(&target,br#"{"schemaVersion":999,"theme":{}}"#).unwrap();
        assert!(import_settings(&target,&paths).is_err());
        fs::write(&target,br#"{"theme":{},"hotkey":{"key":123,"modifiers":4}}"#).unwrap();
        assert!(import_settings(&target,&paths).is_err());
        fs::remove_dir_all(root).unwrap();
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
        assert_eq!(data.transfer_items("General", "work", &["b".into(), "a".into()], crate::desktop::PageSize::new(4, 8)).unwrap(), ["a", "b"]);
        let persisted: Library = read_json_file(&data.paths.library_file).unwrap();
        let before = serde_json::to_value(&data.library).unwrap();
        assert_eq!(serde_json::to_value(persisted).unwrap(), before);
        assert_eq!(matching_backups(&data.paths.backups_dir, "library").unwrap().len(), 1);
        let bytes = fs::read(&data.paths.library_file).unwrap();
        let blocked = root.join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        data.paths.backups_dir = blocked;
        assert!(data.transfer_items("work", "General", &["a".into(), "b".into()], crate::desktop::PageSize::new(4, 8)).is_err());
        assert_eq!(serde_json::to_value(&data.library).unwrap(), before);
        assert_eq!(fs::read(&data.paths.library_file).unwrap(), bytes);
        fs::remove_dir_all(root).unwrap();
    }
}
