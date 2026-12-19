use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::web_icons::WebIconSource;

pub type ExtraFields = Map<String, Value>;

pub const MAX_ENGINES: usize = 64;
pub const MAX_NAME_CHARS: usize = 40;
pub const MAX_ALIAS_CHARS: usize = 24;

const fn default_schema_version() -> u32 {
    2
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchSettings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub hotkey: SearchHotkey,
    pub auto_copy_selection: bool,
    pub panel: PanelSettings,
    pub wallpaper: WallpaperSettings,
    pub icon: SearchIconSettings,
    pub engines: Vec<SearchEngine>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            hotkey: SearchHotkey::default(),
            auto_copy_selection: true,
            panel: PanelSettings::default(),
            wallpaper: WallpaperSettings::default(),
            icon: SearchIconSettings::default(),
            engines: default_engines(),
            extra: ExtraFields::new(),
        }
    }
}

impl SearchSettings {
    pub fn normalize(&mut self) {
        if self.schema_version == 0 {
            self.schema_version = default_schema_version();
        }
        if self.schema_version < 2 {
            // The panel now mirrors the legacy PyQt search window: a bright
            // wallpaper with a 10 px rounded corner and no dimming. Migrate
            // the old defaults unless the user changed them.
            if self.panel.dim == 35 {
                self.panel.dim = 0;
            }
            if self.panel.corner_radius == 16 {
                self.panel.corner_radius = 10;
            }
            self.schema_version = 2;
        }
        self.hotkey.normalize();
        self.panel.normalize();
        self.wallpaper.normalize();
        self.icon.normalize();
        normalize_engines(&mut self.engines);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchHotkey {
    pub modifiers: u32,
    pub key: u32,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for SearchHotkey {
    fn default() -> Self {
        // Ctrl + ` (VK_OEM_3), same default as the legacy wind-search panel.
        Self { modifiers: 2, key: 0xC0, extra: ExtraFields::new() }
    }
}

impl SearchHotkey {
    pub fn key_allowed(key: u32) -> bool {
        (0x30..=0x39).contains(&key)
            || (0x41..=0x5A).contains(&key)
            || (0x70..=0x7A).contains(&key)
            || matches!(
                key,
                0xC0 | 0xBD | 0xBB | 0xDB | 0xDD | 0xBA | 0xDE | 0xBC | 0xBE | 0xBF
            )
    }

    pub fn valid(modifiers: u32, key: u32) -> bool {
        modifiers & !7 == 0 && modifiers & 3 != 0 && Self::key_allowed(key)
    }

    fn normalize(&mut self) {
        if !Self::valid(self.modifiers, self.key) {
            self.modifiers = 2;
            self.key = 0xC0;
        }
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.modifiers & 2 != 0 {
            parts.push("Ctrl".to_string());
        }
        if self.modifiers & 1 != 0 {
            parts.push("Alt".to_string());
        }
        if self.modifiers & 4 != 0 {
            parts.push("Shift".to_string());
        }
        parts.push(key_label(self.key));
        parts.join(" + ")
    }
}

pub fn key_label(key: u32) -> String {
    if (0x70..=0x7A).contains(&key) {
        return format!("F{}", key - 0x6F);
    }
    let oem = match key {
        0xC0 => Some("`"),
        0xBD => Some("-"),
        0xBB => Some("="),
        0xDB => Some("["),
        0xDD => Some("]"),
        0xBA => Some(";"),
        0xDE => Some("'"),
        0xBC => Some(","),
        0xBE => Some("."),
        0xBF => Some("/"),
        _ => None,
    };
    match oem {
        Some(value) => value.to_string(),
        None => char::from_u32(key).unwrap_or('?').to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PanelSettings {
    /// `wallpaper` follows the wallpaper's native aspect; `fixed` uses width/height.
    pub size_mode: String,
    pub width: i32,
    pub height: i32,
    pub corner_radius: i32,
    pub dim: i32,
    /// Soft drop shadow painted around the rounded panel.
    pub shadow: bool,
    /// Shadow strength in percent (0 keeps the panel shadowless).
    pub shadow_opacity: i32,
    /// Blur radius in logical pixels.
    pub shadow_blur: i32,
    /// Vertical drop in logical pixels.
    pub shadow_y: i32,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for PanelSettings {
    fn default() -> Self {
        Self {
            size_mode: "wallpaper".to_string(),
            width: 1096,
            height: 728,
            corner_radius: 10,
            dim: 0,
            shadow: true,
            shadow_opacity: 36,
            shadow_blur: 9,
            shadow_y: 6,
            extra: ExtraFields::new(),
        }
    }
}

impl PanelSettings {
    fn normalize(&mut self) {
        if self.size_mode != "fixed" {
            self.size_mode = "wallpaper".to_string();
        }
        self.width = self.width.clamp(480, 1600);
        self.height = self.height.clamp(320, 1200);
        self.corner_radius = self.corner_radius.clamp(0, 48);
        self.dim = self.dim.clamp(0, 80);
        self.shadow_opacity = self.shadow_opacity.clamp(0, 100);
        self.shadow_blur = self.shadow_blur.clamp(0, 32);
        self.shadow_y = self.shadow_y.clamp(0, 40);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WallpaperSettings {
    pub image: Option<String>,
    /// `cover`, `contain` or `stretch`.
    pub fit: String,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        Self {
            image: None,
            fit: "cover".to_string(),
            extra: ExtraFields::new(),
        }
    }
}

impl WallpaperSettings {
    fn normalize(&mut self) {
        self.image = self
            .image
            .take()
            .map(|value| value.trim().replace('\\', "/"))
            .filter(|value| !value.is_empty());
        if !matches!(self.fit.as_str(), "cover" | "contain" | "stretch") {
            self.fit = "cover".to_string();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchIconSettings {
    pub size: i32,
    pub radius: i32,
    /// `faviconsPage`, `twentyIcons` or `google` (see `WebIconSource::key`).
    pub source: String,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for SearchIconSettings {
    fn default() -> Self {
        Self {
            size: 40,
            radius: 8,
            source: WebIconSource::FaviconsPage.key().to_string(),
            extra: ExtraFields::new(),
        }
    }
}

impl SearchIconSettings {
    pub fn source(&self) -> WebIconSource {
        WebIconSource::from_key(&self.source).unwrap_or(WebIconSource::FaviconsPage)
    }

    fn normalize(&mut self) {
        self.size = self.size.clamp(24, 64);
        self.radius = self.radius.clamp(0, 32);
        let source = self.source();
        self.source = source.key().to_string();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchEngine {
    pub id: String,
    pub name: String,
    pub url: String,
    /// Space separated aliases and keywords, e.g. `gg 搜索`.
    pub filters: String,
    pub icon: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            url: String::new(),
            filters: String::new(),
            icon: None,
            enabled: true,
            extra: ExtraFields::new(),
        }
    }
}

impl SearchEngine {
    pub fn normalize(&mut self) {
        self.name = self.name.trim().to_string();
        self.url = self.url.trim().to_string();
        self.filters = self
            .filters
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        self.icon = self
            .icon
            .take()
            .map(|value| value.trim().replace('\\', "/"))
            .filter(|value| !value.is_empty());
    }

    /// Lowercase text used for `@alias` filtering: name plus filters.
    pub fn searchable(&self) -> String {
        format!("{} {}", self.name, self.filters).trim().to_lowercase()
    }

    pub fn matches_tail(&self, tail_lower: &str) -> bool {
        self.searchable().contains(tail_lower)
    }

    pub fn alias_tokens(&self) -> Vec<&str> {
        self.filters.split_whitespace().collect()
    }

    /// Site origin (`scheme://host`) used when fetching the engine icon.
    pub fn site_url(&self) -> Option<String> {
        let value = self.url.trim();
        let scheme_end = value.find("://")?;
        let scheme = &value[..scheme_end];
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        let rest = &value[scheme_end + 3..];
        let authority = rest.split(['/', '?', '#']).next()?.trim();
        if authority.is_empty() {
            return None;
        }
        Some(format!("{scheme}://{authority}"))
    }
}

fn normalize_engines(engines: &mut Vec<SearchEngine>) {
    let mut ids = HashSet::new();
    let mut cleaned = Vec::with_capacity(engines.len());
    for mut engine in engines.drain(..) {
        engine.normalize();
        if engine.name.is_empty() || engine.url.is_empty() {
            continue;
        }
        if engine.id.trim().is_empty() || !ids.insert(engine.id.clone()) {
            let id = unique_engine_id(&engine.name, &ids);
            ids.insert(id.clone());
            engine.id = id;
        }
        cleaned.push(engine);
        if cleaned.len() >= MAX_ENGINES {
            break;
        }
    }
    *engines = cleaned;
}

pub fn unique_engine_id(name: &str, existing: &HashSet<String>) -> String {
    let mut slug = String::new();
    for character in name.trim().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if (character == ' ' || character == '-' || character == '_') && !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-').to_string();
    let base = if slug.is_empty() { "engine".to_string() } else { slug };
    if !existing.contains(&base) {
        return base;
    }
    for index in 2..10_000 {
        let candidate = format!("{base}-{index}");
        if !existing.contains(&candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", std::process::id())
}

const DEFAULT_ENGINE_TABLE: [(&str, &str, &str, &str); 24] = [
    ("google", "Google", "https://www.google.com/search?q=%s", "gg 搜索"),
    ("baidu", "百度", "https://www.baidu.com/s?wd=%s", "bd 搜索"),
    ("bilibili", "bilibili", "https://search.bilibili.com/all?keyword=%s", "bilibili 视频"),
    ("zhihu", "知乎", "https://www.zhihu.com/search?type=content&q=%s", "zh 搜索"),
    ("xiaohongshu", "小红书", "https://www.xiaohongshu.com/search_result?keyword=%s&source=unknown", "xhs 搜索"),
    ("bing", "必应", "https://www.bing.com/search?q=%s", "by 搜索"),
    ("google-images", "谷歌图片", "https://www.google.com/search?q=%s&tbm=isch", "ggtp 图片"),
    ("aliyundrive", "阿里云盘", "https://www.aliyundrive.com/drive/search?query=%s", "alyp 网盘"),
    ("github", "Github", "https://github.com/search?q=%s", "github 编程"),
    ("gitee", "Gitee", "https://search.gitee.com/?skin=rec&type=repository&q=%s", "gitee 编程"),
    ("civitai", "Civitai", "https://civitai.com/search/models?sortBy=models_v9&query=%s", "civitai"),
    ("liblib", "liblib", "https://www.liblib.art/search?keyword=%s&type=text", "liblib"),
    ("shakker", "shakker", "https://www.shakker.ai/zh-TW/search?keyword=%s", "shakker"),
    ("pinterest", "Pinterest", "https://www.pinterest.com/search/pins/?q=%s&rs=typed", "pinterest 图片"),
    ("sogou", "搜狗", "https://www.sogou.com/web?query=%s", "sg 搜索"),
    ("linux-do", "linux do", "https://linux.do/search?q=%s", "ld 搜索"),
    ("douban", "豆瓣", "https://www.douban.com/search?q=%s", "db 搜索"),
    ("douban-book", "豆瓣读书", "https://book.douban.com/subject_search?search_text=%s", "dbds 图书"),
    ("stackoverflow", "StackOverflow", "https://stackoverflow.com/search?q=%s", "stackoverflow 编程"),
    ("csdn", "CSDN", "https://so.csdn.net/so/search/?q=%s&t=bolg", "csdn 编程"),
    ("zlibrary", "zlibrary", "https://book.starorigin.net/s/%s", "图书"),
    ("wechat", "微信", "http://weixin.sogou.com/weixin?type=2&query=%s", "wx 搜索"),
    ("wikipedia", "维基百科", "https://zh.wikipedia.org/w/index.php?search=%s", "wjbk 搜索"),
    ("youtube", "Youtube", "https://www.youtube.com/results?search_query=%s", "yt 视频"),
];

pub fn default_engines() -> Vec<SearchEngine> {
    DEFAULT_ENGINE_TABLE
        .iter()
        .map(|(id, name, url, filters)| SearchEngine {
            id: (*id).to_string(),
            name: (*name).to_string(),
            url: (*url).to_string(),
            filters: (*filters).to_string(),
            icon: Some(format!("search/icons/{id}.ico")),
            enabled: true,
            extra: ExtraFields::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_engines_cover_the_legacy_search_list() {
        let engines = default_engines();
        assert_eq!(engines.len(), 24);
        assert!(engines.iter().all(|engine| engine.url.contains("%s")));
        assert!(engines.iter().all(|engine| engine.enabled));
        let mut ids = HashSet::new();
        assert!(engines.iter().all(|engine| ids.insert(engine.id.clone())));
        let settings = SearchSettings::default();
        assert_eq!(settings.hotkey.label(), "Ctrl + `");
        assert!(settings.wallpaper.image.is_none());
        assert_eq!(settings.icon.source(), WebIconSource::FaviconsPage);
    }

    #[test]
    fn search_hotkey_validation_and_labels() {
        assert!(SearchHotkey::valid(2, 0xC0));
        assert!(SearchHotkey::valid(6, 0x7A));
        assert!(SearchHotkey::valid(1, 0xBD));
        assert!(!SearchHotkey::valid(2, 0x1B));
        assert!(!SearchHotkey::valid(4, 0x41));
        assert!(!SearchHotkey::valid(8, 0x41));
        assert!(!SearchHotkey::valid(2, 0x7B));
        let hotkey = SearchHotkey { modifiers: 7, key: 0x4B, ..SearchHotkey::default() };
        assert_eq!(hotkey.label(), "Ctrl + Alt + Shift + K");
        let mut invalid = SearchHotkey { modifiers: 0, key: 0x41, ..SearchHotkey::default() };
        invalid.normalize();
        assert_eq!(invalid, SearchHotkey::default());
    }

    #[test]
    fn normalize_clamps_values_and_preserves_unknown_fields() {
        let json = r##"{
            "futureField": 42,
            "panel": { "sizeMode": "weird", "width": 10, "height": 99999, "cornerRadius": 200, "dim": -5, "shadow": true, "shadowOpacity": 500, "shadowBlur": -9, "shadowY": 99, "future": true },
            "wallpaper": { "image": "  search\\wallpapers\\a.jpg ", "fit": "zoom" },
            "icon": { "size": 5, "radius": 99, "source": "nope" },
            "hotkey": { "modifiers": 0, "key": 0 },
            "engines": [
                { "name": "  Example  ", "url": "https://example.com/?q=%s", "filters": "  ex   示例 ", "icon": "" },
                { "name": "", "url": "https://ignored" }
            ]
        }"##;
        let mut settings: SearchSettings = serde_json::from_str(json).unwrap();
        settings.normalize();
        assert_eq!(settings.extra["futureField"].as_i64(), Some(42));
        assert_eq!(settings.panel.extra["future"], Value::Bool(true));
        assert_eq!(settings.panel.size_mode, "wallpaper");
        assert_eq!(settings.panel.width, 480);
        assert_eq!(settings.panel.height, 1200);
        assert_eq!(settings.panel.corner_radius, 48);
        assert_eq!(settings.panel.dim, 0);
        assert!(settings.panel.shadow);
        assert_eq!(settings.panel.shadow_opacity, 100);
        assert_eq!(settings.panel.shadow_blur, 0);
        assert_eq!(settings.panel.shadow_y, 40);
        assert_eq!(settings.wallpaper.image.as_deref(), Some("search/wallpapers/a.jpg"));
        assert_eq!(settings.wallpaper.fit, "cover");
        assert_eq!(settings.icon.size, 24);
        assert_eq!(settings.icon.radius, 32);
        assert_eq!(settings.icon.source, "faviconsPage");
        assert_eq!(settings.hotkey, SearchHotkey::default());
        assert_eq!(settings.engines.len(), 1);
        let engine = &settings.engines[0];
        assert_eq!(engine.name, "Example");
        assert_eq!(engine.filters, "ex 示例");
        assert_eq!(engine.icon, None);
        assert_eq!(engine.id, "example");
        assert!(engine.matches_tail("示例"));
        assert!(engine.matches_tail("ex"));
        let serialized = serde_json::to_value(&settings).unwrap();
        assert_eq!(serialized["futureField"].as_i64(), Some(42));
    }

    #[test]
    fn engine_site_url_and_alias_tokens() {
        let engine = SearchEngine {
            name: "Google".into(),
            url: "https://www.google.com/search?q=%s".into(),
            filters: "gg 搜索".into(),
            ..SearchEngine::default()
        };
        assert_eq!(engine.site_url().as_deref(), Some("https://www.google.com"));
        assert_eq!(engine.alias_tokens(), vec!["gg", "搜索"]);
        let bad = SearchEngine { url: "ftp://example.com".into(), ..SearchEngine::default() };
        assert_eq!(bad.site_url(), None);
    }
}
