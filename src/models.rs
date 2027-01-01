use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub type ExtraFields = Map<String, Value>;

const fn default_schema_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub theme: Theme,
    pub hotkey: HotkeySettings,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            theme: Theme::default(),
            hotkey: HotkeySettings::default(),
            extra: ExtraFields::new(),
        }
    }
}

impl Settings {
    pub fn normalize(&mut self) {
        if self.schema_version == 0 {
            self.schema_version = default_schema_version();
        }
        self.theme.normalize();
        self.hotkey.normalize();
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HotkeySettings {
    pub modifiers: u32,
    pub key: u32,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for HotkeySettings {
    fn default() -> Self { Self { modifiers: 1, key: 0x51, extra: ExtraFields::new() } }
}

impl HotkeySettings {
    pub fn valid(modifiers: u32, key: u32) -> bool {
        modifiers & !7 == 0 && modifiers & 3 != 0
            && ((0x30..=0x39).contains(&key) || (0x41..=0x5a).contains(&key)
                || (0x70..=0x7a).contains(&key))
    }

    fn normalize(&mut self) {
        if !Self::valid(self.modifiers, self.key) { self.modifiers = 1; self.key = 0x51; }
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.modifiers & 2 != 0 { parts.push("Ctrl".to_string()); }
        if self.modifiers & 1 != 0 { parts.push("Alt".to_string()); }
        if self.modifiers & 4 != 0 { parts.push("Shift".to_string()); }
        parts.push(if (0x70..=0x7a).contains(&self.key) { format!("F{}", self.key - 0x6f) }
            else { char::from_u32(self.key).unwrap_or('?').to_string() });
        parts.join(" + ")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Theme {
    pub mode: String,
    pub sync_settings_theme: bool,
    pub background_image: Option<String>,
    pub page_dot_color: String,
    pub sidebar_width: i32,
    pub clock: ClockSettings,
    pub icon: IconSettings,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            mode: "light".to_string(),
            sync_settings_theme: true,
            background_image: None,
            page_dot_color: "#ffffff".to_string(),
            sidebar_width: 112,
            clock: ClockSettings::default(),
            icon: IconSettings::default(),
            extra: ExtraFields::new(),
        }
    }
}

impl Theme {
    pub fn normalize(&mut self) {
        if !matches!(self.mode.as_str(), "light" | "dark") {
            self.mode = "light".to_string();
        }
        self.background_image = self
            .background_image
            .take()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if self.page_dot_color.trim().is_empty() {
            self.page_dot_color = "#ffffff".to_string();
        }
        self.sidebar_width = self.sidebar_width.clamp(96, 320);
        self.clock.normalize();
        self.icon.normalize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClockSettings {
    pub show: bool,
    pub size: f64,
    pub color: String,
    pub shadow: bool,
    pub shadow_blur: i32,
    pub shadow_y: i32,
    pub shadow_color: String,
    pub shadow_opacity: i32,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for ClockSettings {
    fn default() -> Self {
        Self {
            show: true,
            size: 4.5,
            color: "#0f172a".to_string(),
            shadow: true,
            shadow_blur: 20,
            shadow_y: 5,
            shadow_color: "#000000".to_string(),
            shadow_opacity: 61,
            extra: ExtraFields::new(),
        }
    }
}

impl ClockSettings {
    pub const MIN_SIZE_PX: i32 = 16;
    pub const MAX_SIZE_PX: i32 = 120;
    const PX_PER_SCALE: f64 = 16.0;

    // Keep the stored scale compatible with existing settings and Python exports.
    // All native UI controls and layout calculations use logical pixels.
    pub fn size_px(&self) -> i32 {
        let size = if self.size.is_finite() { self.size } else { Self::default().size };
        (size * Self::PX_PER_SCALE).round()
            .clamp(Self::MIN_SIZE_PX as f64, Self::MAX_SIZE_PX as f64) as i32
    }

    pub fn set_size_px(&mut self, value: i32) {
        self.size = value.clamp(Self::MIN_SIZE_PX, Self::MAX_SIZE_PX) as f64 / Self::PX_PER_SCALE;
    }

    fn normalize(&mut self) {
        if !self.size.is_finite() {
            self.size = Self::default().size;
        }
        self.size = self.size.clamp(
            Self::MIN_SIZE_PX as f64 / Self::PX_PER_SCALE,
            Self::MAX_SIZE_PX as f64 / Self::PX_PER_SCALE,
        );
        if self.color.trim().is_empty() {
            self.color = "#0f172a".to_string();
        }
        if self.shadow_color.trim().is_empty() {
            self.shadow_color = "#000000".to_string();
        }
        self.shadow_blur = self.shadow_blur.clamp(0, 80);
        self.shadow_y = self.shadow_y.clamp(0, 40);
        self.shadow_opacity = self.shadow_opacity.clamp(0, 100);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IconSettings {
    pub size: i32,
    pub radius: i32,
    /// `all` rounds every icon, `web` only rounds website icons.
    pub radius_scope: String,
    pub opacity: f64,
    pub gap: i32,
    pub show_name: bool,
    pub name_size: i32,
    pub name_color: String,
    pub max_width: i32,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for IconSettings {
    fn default() -> Self {
        Self {
            size: 60,
            radius: 16,
            radius_scope: "all".to_string(),
            opacity: 1.0,
            gap: 50,
            show_name: true,
            name_size: 12,
            name_color: String::new(),
            max_width: 80,
            extra: ExtraFields::new(),
        }
    }
}

impl IconSettings {
    pub fn radius_for(&self, kind: &str) -> i32 {
        if self.radius_scope == "web" && kind != "url" { 0 } else { self.radius.clamp(0, 100) }
    }

    fn normalize(&mut self) {
        self.size = self.size.clamp(20, 200);
        self.radius = self.radius.clamp(0, 100);
        if self.radius_scope != "web" {
            self.radius_scope = "all".to_string();
        }
        if !self.opacity.is_finite() {
            self.opacity = 1.0;
        }
        self.opacity = self.opacity.clamp(0.0, 1.0);
        self.gap = self.gap.clamp(0, 240);
        self.name_size = self.name_size.clamp(8, 48);
        self.max_width = self.max_width.clamp(40, 100);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Library {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub categories: Vec<Category>,
    pub items: Vec<Item>,
    pub item_order: Vec<String>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            categories: vec![Category::general()],
            items: Vec::new(),
            item_order: Vec::new(),
            extra: ExtraFields::new(),
        }
    }
}

impl Library {
    pub fn normalize(&mut self) {
        if self.schema_version == 0 {
            self.schema_version = default_schema_version();
        }

        let mut category_ids = HashSet::new();
        let mut categories = Vec::with_capacity(self.categories.len() + 1);
        for mut category in self.categories.drain(..) {
            if category.id.trim().is_empty() {
                continue;
            }
            if !category_ids.insert(category.id.clone()) {
                continue;
            }
            category.normalize();
            categories.push(category);
        }
        if !categories.iter().any(|category| category.id == "General") {
            categories.insert(0, Category::general());
            category_ids.insert("General".to_string());
        }
        for category in &mut categories {
            if category.id == "General" {
                category.is_custom = false;
            }
        }
        self.categories = categories;

        let mut item_ids = HashSet::new();
        let mut items = Vec::with_capacity(self.items.len());
        for (index, mut item) in self.items.drain(..).enumerate() {
            if item.id.trim().is_empty() {
                item.id = format!("legacy-item-{}", index + 1);
            }
            if !item_ids.insert(item.id.clone()) {
                continue;
            }
            item.normalize(&category_ids);
            items.push(item);
        }
        self.items = items;

        let mut ordered_ids = HashSet::new();
        let mut order = Vec::with_capacity(self.item_order.len() + self.items.len());
        for item_id in self.item_order.drain(..) {
            if item_ids.contains(&item_id) && ordered_ids.insert(item_id.clone()) {
                order.push(item_id);
            }
        }
        for item in &self.items {
            if ordered_ids.insert(item.id.clone()) {
                order.push(item.id.clone());
            }
        }
        self.item_order = order;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Category {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub is_custom: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for Category {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: "分组".to_string(),
            icon: "layers".to_string(),
            is_custom: true,
            extra: ExtraFields::new(),
        }
    }
}

impl Category {
    pub fn general() -> Self {
        Self {
            id: "General".to_string(),
            label: "常用".to_string(),
            icon: "home".to_string(),
            is_custom: false,
            extra: ExtraFields::new(),
        }
    }

    fn normalize(&mut self) {
        self.label = self.label.trim().to_string();
        if self.label.is_empty() {
            self.label = "分组".to_string();
        }
        self.icon = self.icon.trim().to_string();
        if self.icon.is_empty() {
            self.icon = "layers".to_string();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    pub name: String,
    #[serde(alias = "homeUrl", alias = "url")]
    pub path: String,
    pub kind: String,
    pub icon_url: Option<String>,
    pub icon_text: Option<String>,
    pub icon_scale: i32,
    pub color: Option<String>,
    pub category: String,
    pub pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_position: Option<GridPosition>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "未命名".to_string(),
            path: String::new(),
            kind: "file".to_string(),
            icon_url: None,
            icon_text: None,
            icon_scale: 100,
            color: None,
            category: "General".to_string(),
            pinned: false,
            grid_position: None,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GridPosition {
    pub column: u32,
    pub row: u32,
}

impl Item {
    fn normalize(&mut self, category_ids: &HashSet<String>) {
        self.path = self.path.trim().to_string();
        self.kind = self.kind.trim().to_ascii_lowercase();
        if !matches!(self.kind.as_str(), "file" | "folder" | "url") {
            if self.path.starts_with("http://") || self.path.starts_with("https://") {
                self.kind = "url".to_string();
            } else if !self.path.is_empty() && Path::new(&self.path).is_dir() {
                self.kind = "folder".to_string();
            } else {
                self.kind = "file".to_string();
            }
        }

        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            self.name = Path::new(&self.path)
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or("未命名")
                .to_string();
        }

        self.category = self.category.trim().to_string();
        if self.category.is_empty() || !category_ids.contains(&self.category) {
            self.category = "General".to_string();
        }
        if self.icon_scale <= 0 {
            self.icon_scale = 100;
        } else {
            self.icon_scale = self.icon_scale.clamp(20, 100);
        }
        self.icon_url = self
            .icon_url
            .take()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        self.icon_text = self
            .icon_text
            .take()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        self.color = self
            .color
            .take()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_normalizes_general_category_and_order() {
        let mut library = Library::default();
        library.categories.clear();
        library.items.push(Item {
            id: "item-a".to_string(),
            category: "missing".to_string(),
            ..Item::default()
        });
        library.item_order = vec![
            "missing".to_string(),
            "item-a".to_string(),
            "item-a".to_string(),
        ];

        library.normalize();

        assert_eq!(library.categories.len(), 1);
        assert_eq!(library.categories[0].id, "General");
        assert_eq!(library.items[0].category, "General");
        assert_eq!(library.item_order, vec!["item-a"]);
    }

    #[test]
    fn settings_preserve_unknown_fields() {
        let settings: Settings = serde_json::from_str(r#"{"futureField":42}"#).unwrap();
        assert_eq!(settings.extra["futureField"].as_i64(), Some(42));

        let serialized = serde_json::to_value(&settings).unwrap();
        assert_eq!(serialized["futureField"].as_i64(), Some(42));
    }

    #[test]
    fn old_settings_keep_default_hotkey_and_invalid_combinations_are_normalized() {
        let mut settings: Settings = serde_json::from_str(r#"{"theme":{"mode":"dark"}}"#).unwrap();
        assert!(settings.theme.sync_settings_theme);
        assert_eq!(settings.hotkey.label(),"Alt + Q");
        settings.hotkey.modifiers = 4;
        settings.hotkey.key = 0x7b; // F12 belongs to the debugger.
        settings.normalize();
        assert_eq!(settings.hotkey,super::HotkeySettings::default());
        assert!(super::HotkeySettings::valid(3,0x31));
        assert!(super::HotkeySettings::valid(6,0x7a));
        assert!(!super::HotkeySettings::valid(8,0x41));
    }

    #[test]
    fn appearance_modes_and_settings_sync_survive_normalization_and_serialization() {
        for mode in ["light", "dark"] {
            let mut settings = Settings::default();
            settings.theme.mode = mode.into();
            settings.theme.sync_settings_theme = false;
            settings.normalize();
            let serialized = serde_json::to_value(&settings).unwrap();
            assert_eq!(serialized["theme"]["syncSettingsTheme"], false);
            let mut restored: Settings = serde_json::from_value(serialized).unwrap();
            restored.normalize();
            assert_eq!(restored.theme.mode, mode);
            assert!(!restored.theme.sync_settings_theme);
        }
        let mut legacy: Settings = serde_json::from_str(
            r##"{"theme":{"mode":"frosted","syncSettingsTheme":false,"backgroundImage":"backgrounds/sample.png","pageDotColor":"#123456"}}"##,
        ).unwrap();
        legacy.normalize();
        assert_eq!(legacy.theme.mode, "light");
        assert!(!legacy.theme.sync_settings_theme);
        assert_eq!(legacy.theme.background_image.as_deref(), Some("backgrounds/sample.png"));
        assert_eq!(legacy.theme.page_dot_color, "#123456");
    }

    #[test]
    fn sidebar_width_defaults_clamps_and_round_trips_with_pixel_clock_sizes() {
        let mut settings: Settings = serde_json::from_str(r#"{"theme":{"clock":{"size":4.5}}}"#).unwrap();
        assert_eq!(settings.theme.sidebar_width,112);
        assert_eq!(settings.theme.clock.size_px(),72);
        settings.theme.sidebar_width = 1; settings.normalize();
        assert_eq!(settings.theme.sidebar_width,96);
        settings.theme.sidebar_width = 999; settings.normalize();
        assert_eq!(settings.theme.sidebar_width,320);
        settings.theme.sidebar_width = 240;
        settings.theme.clock.set_size_px(73);
        let value = serde_json::to_value(&settings).unwrap();
        assert_eq!(value["theme"]["sidebarWidth"],240);
        let loaded: Settings = serde_json::from_value(value).unwrap();
        assert_eq!(loaded.theme.sidebar_width,240);
        assert_eq!(loaded.theme.clock.size_px(),73);
        for pixel_size in ClockSettings::MIN_SIZE_PX..=ClockSettings::MAX_SIZE_PX {
            settings.theme.clock.set_size_px(pixel_size);
            settings.normalize();
            assert_eq!(settings.theme.clock.size_px(),pixel_size);
        }
        settings.theme.clock.set_size_px(320);
        assert_eq!(settings.theme.clock.size_px(), 120);
        let mut legacy: Settings = serde_json::from_str(r#"{"theme":{"clock":{"size":20}}}"#).unwrap();
        assert_eq!(legacy.theme.clock.size_px(), 120);
        legacy.normalize();
        assert_eq!(legacy.theme.clock.size, 7.5);
    }
}
