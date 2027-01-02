use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::GdiPlus::{GdipDisposeImage, GpImage};

use crate::models::Settings;
use crate::search::icons::EngineIcons;
use crate::search::model::{SearchEngine, SearchSettings};
use crate::settings::layout::{CaptionButton, Route, Section, Target};
use crate::settings::FetchResult;
use crate::storage::StoragePaths;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FieldId {
    EngineName,
    EngineUrl,
    EngineFilters,
    PanelWidth,
    PanelHeight,
    EngineSearch,
}

impl FieldId {
    pub const ALL: [FieldId; 6] = [
        FieldId::EngineName,
        FieldId::EngineUrl,
        FieldId::EngineFilters,
        FieldId::PanelWidth,
        FieldId::PanelHeight,
        FieldId::EngineSearch,
    ];

    pub fn index(self) -> usize {
        match self {
            FieldId::EngineName => 0,
            FieldId::EngineUrl => 1,
            FieldId::EngineFilters => 2,
            FieldId::PanelWidth => 3,
            FieldId::PanelHeight => 4,
            FieldId::EngineSearch => 5,
        }
    }

    pub fn control_id(self) -> usize {
        3201 + self.index()
    }

    pub fn from_control_id(id: usize) -> Option<Self> {
        if (3201..=3206).contains(&id) {
            Some(Self::ALL[id - 3201])
        } else {
            None
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            FieldId::EngineName => "例如 Google",
            FieldId::EngineUrl => "https://example.com/search?q=%s",
            FieldId::EngineFilters => "例如 gg 搜索",
            FieldId::PanelWidth => "480 – 1600",
            FieldId::PanelHeight => "320 – 1200",
            FieldId::EngineSearch => "搜索引擎或别名…",
        }
    }
}

/// Which global hotkey is currently being recorded.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CaptureTarget {
    Desktop,
    Search,
}

pub struct Thumb {
    image: *mut GpImage,
    pub width: i32,
    pub height: i32,
}

pub struct WallpaperPreview {
    pub reference: String,
    pub target_width: i32,
    pub target_height: i32,
    pub left: i32,
    pub top: i32,
    pub image: Thumb,
}

/// A bounded strip of static desktop appearance content. Controls are drawn
/// separately so mouse and keyboard feedback never enters the reusable pixels.
pub struct AppearanceCache {
    pub key: String,
    pub scroll_start: i32,
    pub viewport: RECT,
    pub band_height: i32,
    pub bitmap: crate::ui::bitmap::Bitmap,
}

impl Thumb {
    pub fn new(image: *mut GpImage, width: i32, height: i32) -> Self {
        Self { image, width, height }
    }

    pub fn image(&self) -> *mut GpImage {
        self.image
    }
}

impl Drop for Thumb {
    fn drop(&mut self) {
        if !self.image.is_null() {
            unsafe { GdipDisposeImage(self.image) };
            self.image = null_mut();
        }
    }
}

/// Cached wallpaper canvas for the preview stage. Rebuilding it decodes the
/// wallpaper from disk on every paint, so keep it until an input changes.
pub struct PreviewCache {
    pub key: String,
    pub pixels: Vec<u8>,
}

/// In-progress drag reorder of the engine list.
#[derive(Clone, Copy, Debug)]
pub struct EngineDrag {
    /// Current index of the dragged engine in `draft.engines`.
    pub index: usize,
    pub start_y: i32,
    pub active: bool,
}

pub struct SettingsState {
    pub hwnd: HWND,
    /// Search panel draft settings.
    pub draft: SearchSettings,
    /// Snapshot of the search settings when the window was opened.
    pub saved: SearchSettings,
    /// Desktop launcher draft settings.
    pub desktop: Settings,
    /// Snapshot of the desktop settings when the window was opened.
    pub desktop_saved: Settings,
    /// Current Windows startup registration, applied immediately on toggle.
    pub autostart_enabled: bool,
    pub engine_search: String,
    pub section: Section,
    pub page: usize,
    pub scroll: i32,
    pub wheel_remainder: i32,
    pub hover: Option<Target>,
    /// Client-space bounds of the current hover target for local invalidation.
    pub hover_rect: Option<windows_sys::Win32::Foundation::RECT>,
    /// Mouse-down target shown until release, giving controls immediate press feedback.
    pub pressed: Option<Target>,
    pub pressed_rect: Option<windows_sys::Win32::Foundation::RECT>,
    pub focus: Option<Target>,
    pub keyboard_focus: bool,
    /// Reused geometry and widget values. Setting changes and resize clear it.
    pub page_cache: Option<crate::settings::layout::PageModel>,
    pub appearance_cache: Option<AppearanceCache>,
    pub wallpaper_previews: Vec<WallpaperPreview>,
    #[cfg(test)]
    pub appearance_cache_builds: usize,
    #[cfg(test)]
    pub wallpaper_preview_builds: usize,
    /// Active slider drag: target plus the track rectangle in client coordinates.
    pub drag: Option<(Target, windows_sys::Win32::Foundation::RECT)>,
    pub selected_engine: Option<usize>,
    pub capturing: Option<CaptureTarget>,
    pub message: String,
    pub message_error: bool,
    pub syncing: bool,
    pub edits_dirty: bool,
    pub dark: bool,
    pub scale: f32,
    pub client_w: i32,
    pub client_h: i32,
    pub edits: [HWND; 6],
    pub edit_font: *mut c_void,
    pub edit_font_px: i32,
    pub edit_brush: *mut c_void,
    pub edit_bg: u32,
    pub edit_fg: u32,
    pub thumbs: HashMap<String, Thumb>,
    pub wallpapers: Vec<String>,
    pub wallpaper_dims: Option<(u32, u32)>,
    pub desktop_wallpaper_dims: Option<(u32, u32)>,
    pub assets_dir: PathBuf,
    pub search_file_text: String,
    pub assets_dir_text: String,
    pub settings_file_text: String,
    pub data_file_text: String,
    pub fetch_generation: u64,
    pub fetch_busy: Option<String>,
    /// Icon-fetch results waiting to be drained on the UI thread. Shared with
    /// worker threads so a posted message never has to carry a raw pointer:
    /// if the window is destroyed before delivery, the remaining results are
    /// freed when both Arc owners go away instead of leaking in the queue.
    pub fetch_queue: Arc<Mutex<VecDeque<FetchResult>>>,
    pub icons: EngineIcons,
    /// Reused native memory DC and bitmap, released by Bitmap's Drop.
    pub buffer: Option<crate::ui::bitmap::Bitmap>,
    pub caption_hover: Option<CaptionButton>,
    pub caption_pressed: Option<CaptionButton>,
    pub maximized: bool,
    pub preview_cache: Option<PreviewCache>,
    pub engine_drag: Option<EngineDrag>,
    pub clock_preview_minute: i32,
}

impl SettingsState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hwnd: HWND,
        desktop: Settings,
        draft: SearchSettings,
        dark: bool,
        scale: f32,
        client_w: i32,
        client_h: i32,
        paths: &StoragePaths,
        route: Route,
    ) -> Self {
        let selected_engine = (!draft.engines.is_empty()).then_some(0);
        let saved = draft.clone();
        let desktop_saved = desktop.clone();
        let dark = dark && desktop.theme.sync_settings_theme;
        Self {
            hwnd,
            draft,
            saved,
            desktop,
            desktop_saved,
            autostart_enabled: false,
            engine_search: String::new(),
            section: route.section,
            page: route.page,
            scroll: 0,
            wheel_remainder: 0,
            hover: None,
            hover_rect: None,
            pressed: None,
            pressed_rect: None,
            focus: None,
            keyboard_focus: false,
            page_cache: None,
            appearance_cache: None,
            wallpaper_previews: Vec::new(),
            #[cfg(test)]
            appearance_cache_builds: 0,
            #[cfg(test)]
            wallpaper_preview_builds: 0,
            drag: None,
            selected_engine,
            capturing: None,
            message: String::new(),
            message_error: false,
            syncing: false,
            edits_dirty: true,
            dark,
            scale,
            client_w,
            client_h,
            edits: [null_mut(); 6],
            edit_font: null_mut(),
            edit_font_px: 0,
            edit_brush: null_mut(),
            edit_bg: 0,
            edit_fg: 0,
            thumbs: HashMap::new(),
            wallpapers: Vec::new(),
            wallpaper_dims: None,
            desktop_wallpaper_dims: None,
            assets_dir: paths.assets_dir.clone(),
            search_file_text: paths.search_file.to_string_lossy().into_owned(),
            assets_dir_text: paths.search_assets_dir.to_string_lossy().into_owned(),
            settings_file_text: paths.settings_file.to_string_lossy().into_owned(),
            data_file_text: paths.library_file.to_string_lossy().into_owned(),
            fetch_generation: 0,
            fetch_busy: None,
            fetch_queue: Arc::new(Mutex::new(VecDeque::new())),
            icons: EngineIcons::default(),
            buffer: None,
            caption_hover: None,
            caption_pressed: None,
            maximized: false,
            preview_cache: None,
            engine_drag: None,
            clock_preview_minute: -1,
        }
    }

    pub fn set_message(&mut self, text: impl Into<String>, error: bool) {
        self.message = text.into();
        self.message_error = error;
    }

    pub fn clear_message(&mut self) {
        self.message.clear();
        self.message_error = false;
    }

    pub fn refresh_autostart(&mut self) {
        match crate::autostart::is_enabled() {
            Ok(enabled) => self.autostart_enabled = enabled,
            Err(error) => self.set_message(format!("无法读取开机自动启动设置：{error}"), true),
        }
    }

    pub fn is_dirty(&self) -> bool {
        serde_json::to_value(&self.draft).ok() != serde_json::to_value(&self.saved).ok()
            || serde_json::to_value(&self.desktop).ok()
                != serde_json::to_value(&self.desktop_saved).ok()
    }

    pub fn route(&self) -> Route {
        Route::new(self.section, self.page)
    }

    pub fn selected_engine(&self) -> Option<&SearchEngine> {
        self.selected_engine
            .and_then(|index| self.draft.engines.get(index))
    }

    pub fn selected_engine_mut(&mut self) -> Option<&mut SearchEngine> {
        self.selected_engine
            .and_then(|index| self.draft.engines.get_mut(index))
    }
}

impl Drop for SettingsState {
    fn drop(&mut self) {
        unsafe {
            if !self.edit_brush.is_null() {
                windows_sys::Win32::Graphics::Gdi::DeleteObject(self.edit_brush);
                self.edit_brush = null_mut();
            }
            if !self.edit_font.is_null() {
                windows_sys::Win32::Graphics::Gdi::DeleteObject(self.edit_font);
                self.edit_font = null_mut();
            }
        }
    }
}
