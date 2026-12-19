use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use serde::Deserialize;

use crate::search::model::{unique_engine_id, SearchEngine, SearchSettings, MAX_ENGINES};
use crate::storage::{self, StoragePaths};

/// Icons shipped with the legacy PyQt search panel, keyed by engine id and
/// seeded into `assets/search/icons/{id}.ico` so the default engines look the
/// same out of the box.
const DEFAULT_ICONS: [(&str, &[u8]); 24] = [
    ("google", include_bytes!("../../assets/search/icons/google.ico")),
    ("baidu", include_bytes!("../../assets/search/icons/baidu.ico")),
    ("bilibili", include_bytes!("../../assets/search/icons/bilibili.ico")),
    ("zhihu", include_bytes!("../../assets/search/icons/zhihu.ico")),
    ("xiaohongshu", include_bytes!("../../assets/search/icons/xiaohongshu.ico")),
    ("bing", include_bytes!("../../assets/search/icons/bing.ico")),
    ("google-images", include_bytes!("../../assets/search/icons/google-images.ico")),
    ("aliyundrive", include_bytes!("../../assets/search/icons/aliyundrive.ico")),
    ("github", include_bytes!("../../assets/search/icons/github.ico")),
    ("gitee", include_bytes!("../../assets/search/icons/gitee.ico")),
    ("civitai", include_bytes!("../../assets/search/icons/civitai.ico")),
    ("liblib", include_bytes!("../../assets/search/icons/liblib.ico")),
    ("shakker", include_bytes!("../../assets/search/icons/shakker.ico")),
    ("pinterest", include_bytes!("../../assets/search/icons/pinterest.ico")),
    ("sogou", include_bytes!("../../assets/search/icons/sogou.ico")),
    ("linux-do", include_bytes!("../../assets/search/icons/linux-do.ico")),
    ("douban", include_bytes!("../../assets/search/icons/douban.ico")),
    ("douban-book", include_bytes!("../../assets/search/icons/douban-book.ico")),
    ("stackoverflow", include_bytes!("../../assets/search/icons/stackoverflow.ico")),
    ("csdn", include_bytes!("../../assets/search/icons/csdn.ico")),
    ("zlibrary", include_bytes!("../../assets/search/icons/zlibrary.ico")),
    ("wechat", include_bytes!("../../assets/search/icons/wechat.ico")),
    ("wikipedia", include_bytes!("../../assets/search/icons/wikipedia.ico")),
    ("youtube", include_bytes!("../../assets/search/icons/youtube.ico")),
];

pub struct SearchLoad {
    pub settings: SearchSettings,
    pub recovered: bool,
    pub error: Option<String>,
}

/// Loads `search.json` without ever blocking the launcher: a damaged file
/// falls back to the last backup, then to defaults, and reports the problem so
/// the settings window can show it.
pub fn load_search_settings(paths: &StoragePaths) -> SearchLoad {
    if let Err(error) = seed_default_icons(paths) {
        crate::logging::warn("search", &format!("无法释放默认图标：{error}"));
    }
    match storage::load_json_with_backups::<SearchSettings>(
        &paths.search_file,
        &paths.backups_dir,
        "search",
    ) {
        Ok(Some(loaded)) => {
            let mut settings = loaded.value;
            settings.normalize();
            repair_wallpaper_reference(&mut settings, paths);
            repair_engine_icons(&mut settings, paths);
            if loaded.from_backup {
                if let Err(error) = save_search_settings(paths, &settings) {
                    crate::logging::warn("search", &format!("恢复后的搜索配置保存失败：{error}"));
                }
            }
            SearchLoad {
                settings,
                recovered: loaded.from_backup,
                error: None,
            }
        }
        Ok(None) => {
            let mut settings = SearchSettings::default();
            settings.normalize();
            repair_wallpaper_reference(&mut settings, paths);
            repair_engine_icons(&mut settings, paths);
            if let Err(error) = save_search_settings(paths, &settings) {
                crate::logging::warn("search", &format!("无法写入默认搜索配置：{error}"));
            }
            SearchLoad {
                settings,
                recovered: false,
                error: None,
            }
        }
        Err(error) => {
            crate::logging::error("search", &error);
            let mut settings = SearchSettings::default();
            settings.normalize();
            repair_wallpaper_reference(&mut settings, paths);
            repair_engine_icons(&mut settings, paths);
            SearchLoad {
                settings,
                recovered: false,
                error: Some(error),
            }
        }
    }
}

fn repair_engine_icons(settings: &mut SearchSettings, paths: &StoragePaths) {
    for engine in &mut settings.engines {
        if engine.icon.is_some() {
            continue;
        }
        if !DEFAULT_ICONS.iter().any(|(id, _)| *id == engine.id.as_str()) {
            continue;
        }
        let reference = format!("search/icons/{}.ico", engine.id);
        if resolve_asset(paths, &reference).is_file() {
            engine.icon = Some(reference);
        }
    }
}

pub fn seed_default_icons(paths: &StoragePaths) -> Result<bool, String> {
    fs::create_dir_all(&paths.search_icons_dir)
        .map_err(|error| format!("创建图标目录失败：{error}"))?;
    let mut wrote = false;
    for (id, bytes) in DEFAULT_ICONS {
        let target = paths.search_icons_dir.join(format!("{id}.ico"));
        if target.is_file() {
            continue;
        }
        fs::write(&target, bytes)
            .map_err(|error| format!("写入默认图标失败：{error}"))?;
        wrote = true;
    }
    Ok(wrote)
}

fn repair_wallpaper_reference(settings: &mut SearchSettings, paths: &StoragePaths) {
    if let Some(reference) = settings.wallpaper.image.as_deref() {
        if !resolve_asset(paths, reference).is_file() {
            // A missing wallpaper degrades to the theme gradient.
            settings.wallpaper.image = None;
        }
    }
}

pub fn resolve_asset(paths: &StoragePaths, reference: &str) -> PathBuf {
    resolve_asset_in(&paths.assets_dir, reference)
}

/// Resolves an assets-relative reference against an explicit assets directory.
pub fn resolve_asset_in(assets_dir: &Path, reference: &str) -> PathBuf {
    let path = Path::new(reference);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        assets_dir.join(path)
    }
}

/// Wallpapers stored under `assets/search/wallpapers`, newest first, as
/// assets-relative references.
pub fn list_wallpapers(paths: &StoragePaths) -> Vec<String> {
    let mut entries: Vec<(std::time::SystemTime, String)> = Vec::new();
    if let Ok(read) = fs::read_dir(&paths.search_wallpapers_dir) {
        for entry in read.flatten() {
            let path = entry.path();
            if !path.is_file() || storage::background_extension(&path).is_err() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            entries.push((modified, format!("search/wallpapers/{name}")));
        }
    }
    entries.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.cmp(&right.1))
    });
    entries.into_iter().map(|(_, reference)| reference).collect()
}

/// Reads the pixel dimensions of an image without keeping it decoded.
pub fn image_dimensions(path: &Path) -> Option<(u32, u32)> {
    use windows_sys::Win32::Graphics::GdiPlus::{
        GdipCreateBitmapFromFile, GdipDisposeImage, GdipGetImageHeight, GdipGetImageWidth,
        GpBitmap, GpImage,
    };
    if !path.is_file() {
        return None;
    }
    let wide_path = crate::ui::wide(&path.to_string_lossy());
    let mut image: *mut GpBitmap = null_mut();
    if unsafe { GdipCreateBitmapFromFile(wide_path.as_ptr(), &mut image) } != 0 || image.is_null() {
        return None;
    }
    let mut width = 0u32;
    let mut height = 0u32;
    unsafe {
        GdipGetImageWidth(image as *mut GpImage, &mut width);
        GdipGetImageHeight(image as *mut GpImage, &mut height);
        GdipDisposeImage(image as *mut GpImage);
    }
    (width > 0 && height > 0).then_some((width, height))
}

pub fn save_search_settings(
    paths: &StoragePaths,
    settings: &SearchSettings,
) -> Result<(), String> {
    storage::write_json_atomic(
        &paths.search_file,
        &paths.backups_dir,
        "search",
        settings,
    )
}

/// Loads a settings JSON exported by this app (or a compatible one) into a
/// draft that can be applied after validation and save. Missing wallpaper /
/// icon files are dropped so the draft never points at dead resources.
pub fn import_search_settings(path: &Path, paths: &StoragePaths) -> Result<SearchSettings, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("无法读取文件：{error}"))?;
    let mut settings: SearchSettings = serde_json::from_str(&contents)
        .map_err(|error| format!("文件不是有效的搜索面板配置：{error}"))?;
    settings.normalize();
    repair_wallpaper_reference(&mut settings, paths);
    repair_engine_icons(&mut settings, paths);
    Ok(settings)
}

/// Copies a user selected wallpaper into `assets/search/wallpapers` and returns
/// its assets-relative reference.
pub fn import_search_wallpaper(
    source: &Path,
    paths: &StoragePaths,
) -> Result<String, String> {
    storage::background_extension(source)?;
    let metadata = fs::metadata(source)
        .map_err(|error| format!("无法读取背景图片：{error}"))?;
    let size = metadata.len();
    if size == 0 || size > storage::MAX_BACKGROUND_BYTES {
        return Err("请选择小于 16 MB 的非空背景图片。".into());
    }
    fs::create_dir_all(&paths.search_wallpapers_dir)
        .map_err(|error| format!("创建壁纸目录失败：{error}"))?;
    let name = source.file_name().ok_or("背景图片缺少文件名")?;
    let destination = storage::unique_destination(&paths.search_wallpapers_dir, name);
    fs::copy(source, &destination).map_err(|error| format!("复制背景图片失败：{error}"))?;
    let stored = destination
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or("背景图片文件名不是有效 Unicode")?;
    Ok(format!("search/wallpapers/{stored}"))
}

/// Copies a validated engine icon into `assets/search/icons`.
pub fn import_search_icon(source: &Path, paths: &StoragePaths) -> Result<String, String> {
    storage::import_icon_into(source, &paths.search_icons_dir, "search/icons")
}

/// Removes a wallpaper file from the search wallpaper library.
pub fn delete_wallpaper(reference: &str, paths: &StoragePaths) -> Result<(), String> {
    let path = resolve_asset(paths, reference);
    if !path.is_file() {
        return Err("壁纸文件不存在，可能已被移动或删除。".into());
    }
    fs::remove_file(&path).map_err(|error| format!("删除壁纸失败：{error}"))
}

pub struct LegacyImport {
    pub engines: Vec<SearchEngine>,
    pub imported_icons: usize,
    pub skipped: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LegacyEngine {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    filters: String,
}

/// One-time, explicit import of a legacy `search-engine.json`. Icons are looked
/// up next to the JSON file in `image/search-engine-icon/{name}.ico|png`.
pub fn import_legacy_engines(
    source_json: &Path,
    paths: &StoragePaths,
) -> Result<LegacyImport, String> {
    let bytes = fs::read(source_json).map_err(|error| format!("无法读取配置文件：{error}"))?;
    if bytes.len() > 1024 * 1024 {
        return Err("配置文件过大，无法识别为旧版搜索引擎列表。".into());
    }
    let entries: Vec<LegacyEngine> = serde_json::from_slice(&bytes)
        .map_err(|error| format!("配置文件格式错误：{error}"))?;
    let icon_dir = source_json
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("image")
        .join("search-engine-icon");
    let mut engines = Vec::new();
    let mut ids = HashSet::new();
    let mut skipped = Vec::new();
    let mut imported_icons = 0;
    for entry in entries {
        if engines.len() >= MAX_ENGINES {
            skipped.push("超过 64 个引擎上限的条目已忽略".to_string());
            break;
        }
        let mut engine = SearchEngine {
            name: entry.name,
            url: entry.url,
            filters: entry.filters,
            ..SearchEngine::default()
        };
        engine.normalize();
        if engine.name.is_empty() || engine.url.is_empty() {
            skipped.push("缺少名称或 URL 的条目".to_string());
            continue;
        }
        if !(engine.url.starts_with("http://") || engine.url.starts_with("https://"))
            || !engine.url.contains("%s")
        {
            skipped.push(format!("{}：URL 必须以 http(s) 开头并包含 %s", engine.name));
            continue;
        }
        let id = unique_engine_id(&engine.name, &ids);
        ids.insert(id.clone());
        engine.id = id;
        if let Some(icon) = legacy_icon_file(&icon_dir, &engine.name) {
            if let Ok(reference) = import_search_icon(&icon, paths) {
                engine.icon = Some(reference);
                imported_icons += 1;
            }
        }
        engines.push(engine);
    }
    Ok(LegacyImport {
        engines,
        imported_icons,
        skipped,
    })
}

fn legacy_icon_file(icon_dir: &Path, name: &str) -> Option<PathBuf> {
    // Names may contain characters that are invalid in file names; those simply
    // have no matching icon.
    for extension in ["ico", "png"] {
        let candidate = icon_dir.join(format!("{name}.{extension}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_paths(label: &str) -> (StoragePaths, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "wind-search-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        let mut paths = StoragePaths::discover().unwrap();
        paths.roaming_root = root.join("roaming");
        paths.local_root = root.join("local");
        paths.assets_dir = paths.local_root.join("assets");
        paths.search_assets_dir = paths.assets_dir.join("search");
        paths.search_wallpapers_dir = paths.search_assets_dir.join("wallpapers");
        paths.search_icons_dir = paths.search_assets_dir.join("icons");
        paths.search_file = paths.roaming_root.join("search.json");
        paths.backups_dir = paths.local_root.join("backups");
        paths.ensure_directories().unwrap();
        (paths, root)
    }

    #[test]
    fn search_settings_round_trip_creates_backups_and_recovers_from_corruption() {
        let (paths, root) = test_paths("roundtrip");
        let loaded = load_search_settings(&paths);
        assert!(loaded.error.is_none());
        assert_eq!(loaded.settings.engines.len(), 24);
        assert!(paths.search_file.is_file());
        assert!(loaded.settings.wallpaper.image.is_none());

        let mut first = loaded.settings.clone();
        first.panel.corner_radius = 20;
        save_search_settings(&paths, &first).unwrap();
        let mut second = first.clone();
        second.panel.corner_radius = 24;
        save_search_settings(&paths, &second).unwrap();

        let loaded = load_search_settings(&paths);
        assert_eq!(loaded.settings.panel.corner_radius, 24);
        assert!(!loaded.recovered);

        // Break the primary file: the loader must use the newest backup.
        fs::write(&paths.search_file, b"{ broken json").unwrap();
        let loaded = load_search_settings(&paths);
        assert!(loaded.recovered);
        assert!(loaded.error.is_none());
        assert_eq!(loaded.settings.panel.corner_radius, 20);

        // Break every backup as well: defaults plus a readable error, never a panic.
        if let Ok(entries) = fs::read_dir(&paths.backups_dir) {
            for entry in entries.flatten() {
                fs::write(entry.path(), b"broken").unwrap();
            }
        }
        fs::write(&paths.search_file, b"{ broken json").unwrap();
        let loaded = load_search_settings(&paths);
        assert!(loaded.error.is_some());
        assert_eq!(loaded.settings.panel.corner_radius, 10);
        assert_eq!(loaded.settings.engines.len(), 24);
        assert_eq!(
            loaded.settings.engines[0].icon.as_deref(),
            Some("search/icons/google.ico")
        );
        assert!(paths.search_icons_dir.join("google.ico").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn wallpaper_and_icon_imports_validate_and_store_relative_references() {
        let (paths, root) = test_paths("import");
        let wallpaper = root.join("my bg.png");
        fs::write(&wallpaper, b"wallpaper-bytes").unwrap();
        let reference = import_search_wallpaper(&wallpaper, &paths).unwrap();
        assert_eq!(reference, "search/wallpapers/my bg.png");
        assert_eq!(
            fs::read(paths.assets_dir.join(&reference)).unwrap(),
            b"wallpaper-bytes"
        );
        let bad = root.join("bad.txt");
        fs::write(&bad, b"x").unwrap();
        assert!(import_search_wallpaper(&bad, &paths).is_err());
        let empty = root.join("empty.jpg");
        fs::write(&empty, b"").unwrap();
        assert!(import_search_wallpaper(&empty, &paths).is_err());

        let svg = root.join("icon.svg");
        fs::write(&svg, br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#f00"/></svg>"##).unwrap();
        let icon = import_search_icon(&svg, &paths).unwrap();
        assert_eq!(icon, "search/icons/icon.svg");
        assert!(paths.assets_dir.join(&icon).is_file());
        let broken = root.join("broken.svg");
        fs::write(&broken, b"<svg").unwrap();
        assert!(import_search_icon(&broken, &paths).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_import_reads_engines_and_sibling_icons() {
        let (paths, root) = test_paths("legacy");
        let legacy_dir = root.join("wind-search");
        let icon_dir = legacy_dir.join("image").join("search-engine-icon");
        fs::create_dir_all(&icon_dir).unwrap();
        fs::write(icon_dir.join("Google.ico"), b"ico-bytes").unwrap();
        let json = legacy_dir.join("search-engine.json");
        fs::write(
            &json,
            r#"[
                { "name": "Google", "url": "https://www.google.com/search?q=%s", "filters": "gg 搜索" },
                { "name": "Broken", "url": "https://example.com/no-placeholder", "filters": "bad" },
                { "name": "", "url": "https://example.com/?q=%s" }
            ]"#,
        )
        .unwrap();
        let result = import_legacy_engines(&json, &paths).unwrap();
        assert_eq!(result.engines.len(), 1);
        assert_eq!(result.engines[0].name, "Google");
        assert_eq!(result.engines[0].icon.as_deref(), Some("search/icons/Google.ico"));
        assert_eq!(result.imported_icons, 1);
        assert_eq!(result.skipped.len(), 2);
        assert!(paths.assets_dir.join("search/icons/Google.ico").is_file());
        let _ = fs::remove_dir_all(root);
    }
}
