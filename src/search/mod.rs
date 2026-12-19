//! 搜索面板子模块：独立的 Ctrl+` 搜索面板，以及托盘进入的「搜索面板设置」窗口。
//!
//! 规划、存储格式、交互规格与里程碑见 `docs/SearchTask.md`。
//! 由 `AppState` 持有 `Box<SearchModule>`，窗口回调通过稳定的模块指针访问状态。

mod clipboard;
mod engine;
mod hotkey;
mod icons;
mod model;
mod panel;
mod render;
mod settings;
mod store;
mod window;

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;

use crate::storage::StoragePaths;

use self::model::SearchSettings;

pub struct SearchModule {
    pub(crate) paths: StoragePaths,
    pub(crate) settings: SearchSettings,
    pub(crate) load_error: Option<String>,
    pub(crate) dark: bool,
    pub(crate) panel_hwnd: HWND,
    pub(crate) panel_edit: HWND,
    pub(crate) settings_hwnd: HWND,
    pub(crate) hotkey_registered: bool,
    pub(crate) hotkey_id: i32,
    pub(crate) panel: window::PanelWindow,
    pub(crate) settings_state: Option<Box<settings::model::SettingsState>>,
    pub(crate) wallpaper_info: Option<(String, u32, u32)>,
}

impl SearchModule {
    pub fn new(paths: &StoragePaths, dark: bool) -> Box<Self> {
        let load = store::load_search_settings(paths);
        if load.recovered {
            crate::logging::warn("search", "搜索面板配置已从备份恢复");
        }
        let mut module = Box::new(Self {
            paths: paths.clone(),
            settings: load.settings,
            load_error: load.error,
            dark,
            panel_hwnd: null_mut(),
            panel_edit: null_mut(),
            settings_hwnd: null_mut(),
            hotkey_registered: false,
            hotkey_id: hotkey::HOTKEY_ID_A,
            panel: window::PanelWindow::default(),
            settings_state: None,
            wallpaper_info: None,
        });
        let pointer = &mut *module as *mut Self;
        if let Err(error) = window::register_panel_class() {
            crate::logging::error("search", &format!("无法注册搜索面板窗口类：{error}"));
            return module;
        }
        match window::create_panel_window(pointer) {
            Ok(hwnd) => {
                module.panel_hwnd = hwnd;
                match window::create_panel_edit(hwnd) {
                    Ok(edit) => module.panel_edit = edit,
                    Err(error) => {
                        crate::logging::error("search", &format!("无法创建搜索输入框：{error}"))
                    }
                }
                if let Some(id) = hotkey::register_initial(hwnd, &module.settings.hotkey) {
                    module.hotkey_id = id;
                    module.hotkey_registered = true;
                } else {
                    crate::logging::warn(
                        "search",
                        &format!("RegisterHotKey 注册失败：{}", module.settings.hotkey.label()),
                    );
                }
            }
            Err(error) => crate::logging::error("search", &format!("无法创建搜索面板窗口：{error}")),
        }
        module
    }

    pub fn open_settings(&mut self) {
        settings::open_settings(self);
    }

    /// Keeps the panel colours in sync with the launcher theme.
    pub fn sync_theme(&mut self, dark: bool) {
        if self.dark == dark {
            return;
        }
        self.dark = dark;
        if !self.settings_hwnd.is_null() {
            settings::close_window(self);
        }
        self.panel.icons.clear();
        self.panel.layout = None;
        self.panel.bg_pixels.clear();
        if self.panel.visible {
            window::apply_saved_settings(self);
        }
    }

    pub fn shutdown(&mut self) {
        if !self.settings_hwnd.is_null() {
            settings::close_window(self);
        }
        if self.hotkey_registered {
            hotkey::unregister(self.panel_hwnd, self.hotkey_id);
            self.hotkey_registered = false;
        }
        window::destroy_panel(self);
    }

    /// Pixel size of the configured wallpaper, cached per reference. Returns
    /// `None` when no wallpaper is set or the file cannot be decoded.
    pub(crate) fn wallpaper_dimensions(&mut self) -> Option<(u32, u32)> {
        let reference = self.settings.wallpaper.image.clone()?;
        if let Some((cached, width, height)) = &self.wallpaper_info {
            if *cached == reference {
                return (*width > 0 && *height > 0).then_some((*width, *height));
            }
        }
        let path = store::resolve_asset(&self.paths, &reference);
        let dims = store::image_dimensions(&path);
        let (width, height) = dims.unwrap_or((0, 0));
        self.wallpaper_info = Some((reference, width, height));
        dims
    }
}
