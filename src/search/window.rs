use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePatternBrush,
    CreateSolidBrush, DeleteDC, DeleteObject, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow,
    SetBkColor, SetBkMode, SetBrushOrgEx, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, AC_SRC_ALPHA, AC_SRC_OVER, DIB_RGB_COLORS, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage, GdipGetImageGraphicsContext,
    GdipSetCompositingQuality, GdipSetInterpolationMode, GdipSetPixelOffsetMode,
    GdipSetSmoothingMode, GpBitmap, GpGraphics, GpImage, CompositingQualityHighQuality,
    InterpolationModeHighQualityBicubic, PixelOffsetModeNone, SmoothingModeAntiAlias,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TrackMouseEvent, VK_A, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F, VK_RETURN,
    VK_UP, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetForegroundWindow,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, UpdateLayeredWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_ACTIVATE, WM_CHAR,
    WM_COMMAND, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_PAINT, WM_SETFONT,
    WM_TIMER, WNDCLASSW, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::search::clipboard;
use crate::search::engine;
use crate::search::icons::EngineIcons;
use crate::search::panel::{self, MoveDir, PanelLayout, PanelState, SubmitOutcome};
use crate::search::render::{self, PanelPalette, PanelPaintData};
use crate::search::SearchModule;
use crate::ui;

const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;
const PANEL_CLASS: &str = "WindDesktop.SearchPanel";
const PANEL_TITLE: &str = "Wind Desktop Search";
const PANEL_EDIT_ID: usize = 3301;
const PANEL_FILTER_TIMER: usize = 1;
const FILTER_DELAY_MS: u32 = 150;
const WM_APP: u32 = 0x8000;
const WM_APP_CHECK_FOCUS: u32 = WM_APP + 30;
const EM_LIMITTEXT: u32 = 0x00C5;
const EM_SETSEL: u32 = 0x00B1;
const EM_SETCUEBANNER: u32 = 0x1501;
const ES_AUTOHSCROLL: u32 = 0x0080;
const ES_CENTER: u32 = 0x0001;
const EN_CHANGE: u16 = 0x0300;
const MK_CONTROL: usize = 0x0008;

type SubclassProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;

#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(hwnd: HWND, subclass: SubclassProc, id: usize, data: usize) -> i32;
    fn DefSubclassProc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
}

pub struct PanelWindow {
    pub state: PanelState,
    pub visible: bool,
    pub syncing: bool,
    pub dpi: u32,
    pub scale: f32,
    pub layout: Option<PanelLayout>,
    pub content_w: i32,
    pub content_h: i32,
    pub pad: i32,
    pub bg_pixels: Vec<u8>,
    pub surface: Option<ui::bitmap::Bitmap>,
    pub edit_brush: *mut c_void,
    pub edit_pattern_brush: *mut c_void,
    pub edit_pattern_bitmap: *mut c_void,
    pub edit_brush_dirty: bool,
    pub edit_bg: u32,
    pub edit_fg: u32,
    pub edit_font: *mut c_void,
    pub edit_font_px: i32,
    pub edit_rect: RECT,
    pub icons: EngineIcons,
}

impl Default for PanelWindow {
    fn default() -> Self {
        Self {
            state: PanelState::default(),
            visible: false,
            syncing: false,
            dpi: 96,
            scale: 1.0,
            layout: None,
            content_w: 0,
            content_h: 0,
            pad: 0,
            bg_pixels: Vec::new(),
            surface: None,
            edit_brush: null_mut(),
            edit_pattern_brush: null_mut(),
            edit_pattern_bitmap: null_mut(),
            edit_brush_dirty: true,
            edit_bg: 0,
            edit_fg: 0,
            edit_font: null_mut(),
            edit_font_px: 0,
            edit_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            icons: EngineIcons::default(),
        }
    }
}

impl Drop for PanelWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.edit_brush.is_null() {
                DeleteObject(self.edit_brush);
                self.edit_brush = null_mut();
            }
            if !self.edit_pattern_brush.is_null() {
                DeleteObject(self.edit_pattern_brush);
                self.edit_pattern_brush = null_mut();
            }
            if !self.edit_pattern_bitmap.is_null() {
                DeleteObject(self.edit_pattern_bitmap);
                self.edit_pattern_bitmap = null_mut();
            }
            if !self.edit_font.is_null() {
                DeleteObject(self.edit_font);
                self.edit_font = null_mut();
            }
        }
    }
}

pub fn register_panel_class() -> Result<(), String> {
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        if instance.is_null() {
            return Err("GetModuleHandleW failed".into());
        }
        let class_name = ui::wide(PANEL_CLASS);
        let mut window_class: WNDCLASSW = zeroed();
        window_class.style = 0;
        window_class.lpfnWndProc = Some(panel_proc);
        window_class.hInstance = instance;
        window_class.hIcon = crate::app_icon::small();
        window_class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        window_class.lpszClassName = class_name.as_ptr();
        if RegisterClassW(&window_class) == 0 {
            return Err("RegisterClassW failed for search panel".into());
        }
        Ok(())
    }
}

pub fn create_panel_window(module: *mut SearchModule) -> Result<HWND, String> {
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        let class_name = ui::wide(PANEL_CLASS);
        let title = ui::wide(PANEL_TITLE);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_CLIPSIBLINGS,
            0,
            0,
            200,
            120,
            null_mut(),
            null_mut(),
            instance,
            module as *const c_void,
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed for search panel".into());
        }
        Ok(hwnd)
    }
}

pub fn create_panel_edit(panel: HWND) -> Result<HWND, String> {
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        let class_name = ui::wide("EDIT");
        let empty = ui::wide("");
        // The panel is a layered window (UpdateLayeredWindow), which cannot
        // host visible child controls, so the input is an owned popup. A
        // top-level window treats hMenu as a real menu handle, so passing a
        // control id there fails with ERROR_INVALID_MENU_HANDLE; notifications
        // are matched by the control HWND instead.
        let edit = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            empty.as_ptr(),
            WS_POPUP | ES_AUTOHSCROLL | ES_CENTER | WS_CLIPSIBLINGS,
            0,
            0,
            100,
            30,
            panel,
            null_mut(),
            instance,
            null_mut(),
        );
        if edit.is_null() {
            return Err("CreateWindowExW failed for search input".into());
        }
        SendMessageW(edit, EM_LIMITTEXT, 256, 0);
        let cue = ui::wide(render::PLACEHOLDER_TEXT);
        SendMessageW(edit, EM_SETCUEBANNER, 1, cue.as_ptr() as LPARAM);
        SetWindowSubclass(edit, panel_edit_proc, 1, panel as usize);
        Ok(edit)
    }
}

pub fn destroy_panel(module: &mut SearchModule) {
    hide_panel(module);
    let hwnd = module.panel_hwnd;
    let edit = module.panel_edit;
    module.panel_hwnd = null_mut();
    module.panel_edit = null_mut();
    unsafe {
        if !edit.is_null() {
            DestroyWindow(edit);
        }
        if !hwnd.is_null() {
            DestroyWindow(hwnd);
        }
    }
    module.panel.surface = None;
    module.panel.bg_pixels.clear();
    module.panel.layout = None;
    module.panel.icons.clear();
}

pub fn show_panel(module: &mut SearchModule) {
    let hwnd = module.panel_hwnd;
    let edit = module.panel_edit;
    if hwnd.is_null() || edit.is_null() {
        return;
    }
    if module.panel.visible {
        unsafe {
            crate::bring_to_foreground(hwnd);
            ShowWindow(edit, SW_SHOWNOACTIVATE);
            SetForegroundWindow(edit);
            SetFocus(edit);
        }
        return;
    }
    let grabbed = if module.settings.auto_copy_selection {
        clipboard::grab_selected_text()
    } else {
        None
    };
    let work = work_rect_at_cursor();
    let guess_w = (module.panel.content_w.max(1) + module.panel.pad * 2).max(100);
    let guess_h = (module.panel.content_h.max(1) + module.panel.pad * 2).max(80);
    let guess_left = work.left + ((work.right - work.left) - guess_w) / 2;
    let guess_top = work.top + ((work.bottom - work.top) - guess_h) / 2;
    unsafe {
        // Move onto the monitor under the cursor first so GetDpiForWindow
        // reports that monitor's DPI before the final metrics are computed.
        SetWindowPos(hwnd, HWND_TOPMOST, guess_left, guess_top, guess_w, guess_h, SWP_NOACTIVATE);
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let dims = module.wallpaper_dimensions();
    let (content_w, content_h, scale) = panel::content_size(&module.settings, dims, work, dpi);
    let pad = panel::shadow_padding(scale, &module.settings);
    let win_w = content_w + pad * 2;
    let win_h = content_h + pad * 2;
    let left = work.left + ((work.right - work.left) - win_w) / 2;
    let top = work.top + ((work.bottom - work.top) - win_h) / 2;

    {
        let panel = &mut module.panel;
        panel.dpi = dpi;
        panel.scale = scale;
        panel.content_w = content_w;
        panel.content_h = content_h;
        panel.pad = pad;
        panel.visible = true;
        panel.edit_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        panel.state.reset(&module.settings.engines);
        if let Some(text) = grabbed.as_deref() {
            if !text.is_empty() {
                panel.state.set_query(text);
            }
        }
    }
    update_edit_style(module, scale);
    rebuild_panel_background(module);
    crate::logging::info(
        "search",
        &format!(
            "show dpi={dpi} scale={scale:.2} content={content_w}x{content_h} pad={pad} win={win_w}x{win_h} at={left},{top}"
        ),
    );
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            left,
            top,
            win_w,
            win_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        module.panel.syncing = true;
        SetWindowTextW(
            edit,
            ui::wide(grabbed.as_deref().unwrap_or("")).as_ptr(),
        );
        module.panel.syncing = false;
        crate::bring_to_foreground(hwnd);
        repaint_panel(module);
        ShowWindow(edit, SW_SHOWNOACTIVATE);
        SetForegroundWindow(edit);
        SetFocus(edit);
        if let Some(text) = grabbed.as_deref() {
            if !text.is_empty() {
                let length = text.encode_utf16().count();
                SendMessageW(edit, EM_SETSEL, length, length as LPARAM);
            }
        }
    }
    if module.panel.state.filter_pending {
        unsafe {
            SetTimer(hwnd, PANEL_FILTER_TIMER, FILTER_DELAY_MS, None);
        }
    }
    crate::logging::info("search", "panel shown");
}

pub fn hide_panel(module: &mut SearchModule) {
    let hwnd = module.panel_hwnd;
    let edit = module.panel_edit;
    let was_visible = module.panel.visible;
    module.panel.visible = false;
    module.panel.syncing = true;
    module.panel.state.reset(&module.settings.engines);
    module.panel.edit_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    module.panel.layout = None;
    unsafe {
        if !hwnd.is_null() {
            KillTimer(hwnd, PANEL_FILTER_TIMER);
        }
        if !edit.is_null() {
            SetWindowTextW(edit, ui::wide("").as_ptr());
            ShowWindow(edit, SW_HIDE);
        }
        if !hwnd.is_null() && was_visible {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
    module.panel.syncing = false;
    if was_visible {
        crate::logging::info("search", "panel hidden");
    }
}

fn update_edit_style(module: &mut SearchModule, scale: f32) {
    let palette = PanelPalette::new(module.dark);
    // The pattern brush mirrors the wallpaper behind the edit; this solid
    // brush is only a fallback until the pattern has been rebuilt.
    let bg = 0x00FF_FFFF;
    let fg = render::colorref(palette.fg);
    let edit = module.panel_edit;
    let panel = &mut module.panel;
    panel.edit_fg = fg;
    if panel.edit_bg != bg || panel.edit_brush.is_null() {
        unsafe {
            if !panel.edit_brush.is_null() {
                DeleteObject(panel.edit_brush);
            }
            panel.edit_brush = CreateSolidBrush(bg);
        }
        panel.edit_bg = bg;
    }
    let font_px = panel::px(scale, 27).max(12);
    if panel.edit_font_px != font_px || panel.edit_font.is_null() {
        unsafe {
            let face = ui::wide(render::PANEL_FONT_FACE);
            let font = CreateFontW(
                -font_px, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
            );
            if !font.is_null() {
                if !edit.is_null() {
                    SendMessageW(edit, WM_SETFONT, font as usize, 1);
                }
                if !panel.edit_font.is_null() {
                    DeleteObject(panel.edit_font);
                }
                panel.edit_font = font;
                panel.edit_font_px = font_px;
            }
        }
    }
}

pub fn rebuild_panel_background(module: &mut SearchModule) {
    let SearchModule { panel, settings, paths, dark, .. } = module;
    if panel.content_w <= 0 || panel.content_h <= 0 {
        return;
    }
    panel.bg_pixels = render::build_window_background(
        panel.content_w,
        panel.content_h,
        panel.pad,
        panel.scale,
        settings,
        &paths.assets_dir,
        *dark,
    );
    panel.edit_brush_dirty = true;
}

/// Builds a pattern brush from the rendered wallpaper pixels underneath the
/// input box. The native EDIT cannot be transparent, so painting its
/// background with this crop makes it blend seamlessly into the wallpaper.
fn rebuild_edit_pattern(panel: &mut PanelWindow, layout: &PanelLayout) {
    unsafe {
        if !panel.edit_pattern_brush.is_null() {
            DeleteObject(panel.edit_pattern_brush);
            panel.edit_pattern_brush = null_mut();
        }
        if !panel.edit_pattern_bitmap.is_null() {
            DeleteObject(panel.edit_pattern_bitmap);
            panel.edit_pattern_bitmap = null_mut();
        }
    }
    let width = (layout.edit.right - layout.edit.left).max(1);
    let height = (layout.edit.bottom - layout.edit.top).max(1);
    let window_w = panel.content_w + panel.pad * 2;
    let window_h = panel.content_h + panel.pad * 2;
    let expected = (window_w as usize) * (window_h as usize) * 4;
    if window_w <= 0 || window_h <= 0 || panel.bg_pixels.len() < expected {
        return;
    }
    // `layout.edit` already includes the shadow pad, so it is directly the
    // crop origin inside the window-sized `bg_pixels` buffer.
    let x0 = layout.edit.left.clamp(0, (window_w - width).max(0));
    let y0 = layout.edit.top.clamp(0, (window_h - height).max(0));
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return;
        }
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(dc);
            return;
        }
        let dst = bits as *mut u8;
        let src = panel.bg_pixels.as_ptr();
        let src_stride = window_w as usize * 4;
        let row_bytes = width as usize * 4;
        for row in 0..height as usize {
            let source = ((y0 as usize + row) * src_stride) + x0 as usize * 4;
            std::ptr::copy_nonoverlapping(
                src.add(source),
                dst.add(row * row_bytes),
                row_bytes,
            );
        }
        // A pattern brush must be built from a colour bitmap. CreateCompatibleBitmap
        // on a memory DC yields a 1-bpp monochrome bitmap (the edit turned black),
        // so hand the 32-bpp DIB section straight to CreatePatternBrush.
        let brush = CreatePatternBrush(dib);
        DeleteDC(dc);
        if brush.is_null() {
            DeleteObject(dib);
            crate::logging::error("search", "无法创建搜索框背景图案画刷");
        } else {
            panel.edit_pattern_brush = brush;
            panel.edit_pattern_bitmap = dib;
        }
    }
}

pub fn repaint_panel(module: &mut SearchModule) {
    let hwnd = module.panel_hwnd;
    let edit = module.panel_edit;
    if hwnd.is_null() || module.panel.content_w <= 0 || module.panel.content_h <= 0 {
        return;
    }
    let SearchModule { panel, settings, paths, dark, .. } = module;
    let layout = panel::layout_at(
        panel.pad,
        panel.pad,
        panel.content_w,
        panel.content_h,
        panel.scale,
        settings,
    );
    let max_scroll = layout.max_scroll(panel.state.visible.len());
    panel.state.scroll = panel.state.scroll.clamp(0, max_scroll);
    let edit_moved = !rect_eq(panel.edit_rect, layout.edit);
    if edit_moved || panel.edit_brush_dirty {
        rebuild_edit_pattern(panel, &layout);
        panel.edit_brush_dirty = false;
    }
    let win_w = panel.content_w + panel.pad * 2;
    let win_h = panel.content_h + panel.pad * 2;
    let needs_surface = panel
        .surface
        .as_ref()
        .map(|surface| surface.width != win_w || surface.height != win_h)
        .unwrap_or(true);
    if needs_surface {
        panel.surface = ui::bitmap::Bitmap::new(win_w, win_h);
    }
    let expected = (win_w as usize) * (win_h as usize) * 4;
    if panel.bg_pixels.len() != expected {
        crate::logging::error(
            "search",
            &format!("面板背景尺寸不匹配：{} != {expected}", panel.bg_pixels.len()),
        );
        return;
    }
    let Some(surface) = panel.surface.as_ref() else {
        crate::logging::error("search", "无法创建面板绘制表面");
        return;
    };
    let surface_hdc = surface.hdc;
    let bits = surface.bits;
    unsafe {
        std::ptr::copy_nonoverlapping(panel.bg_pixels.as_ptr(), bits, expected);
    }
    let mut bitmap: *mut GpBitmap = null_mut();
    let created = unsafe {
        GdipCreateBitmapFromScan0(
            win_w,
            win_h,
            win_w * 4,
            PIXEL_FORMAT_PARGB,
            bits as *const u8,
            &mut bitmap,
        )
    } == 0
        && !bitmap.is_null();
    if !created {
        crate::logging::error("search", "无法创建面板 GDI+ 位图");
    }
    if created {
        let image = bitmap as *mut GpImage;
        let mut graphics: *mut GpGraphics = null_mut();
        if unsafe { GdipGetImageGraphicsContext(image, &mut graphics) } == 0 && !graphics.is_null() {
            set_graphics_quality(graphics);
            let state = &panel.state;
            let icons = &mut panel.icons;
            let mut data = PanelPaintData {
                dark: *dark,
                engines: settings.engines.as_slice(),
                icons,
                assets_dir: paths.assets_dir.as_path(),
                query: &state.query,
                visible: &state.visible,
                current: state.current,
                nav_active: state.nav_active,
                selected: &state.selected,
                hover: state.hover,
                scroll: state.scroll,
                draw_input_text: false,
            };
            render::paint_panel(graphics, &layout, &mut data);
            unsafe { GdipDeleteGraphics(graphics) };
        } else {
            crate::logging::error("search", "无法获取面板绘制上下文");
        }
        unsafe { GdipDisposeImage(image) };
    }
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let mut rect: RECT = unsafe { zeroed() };
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    let dst = POINT { x: rect.left, y: rect.top };
    let size = SIZE { cx: win_w, cy: win_h };
    let updated = unsafe {
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &dst,
            &size,
            surface_hdc,
            &pt_src,
            0,
            &blend,
            ULW_ALPHA,
        )
    };
    if updated == 0 {
        let error = unsafe { GetLastError() };
        crate::logging::error(
            "search",
            &format!("UpdateLayeredWindow 失败：error={error} size={win_w}x{win_h}"),
        );
    }
    if !edit.is_null() && edit_moved {
        panel.edit_rect = layout.edit;
        let mut origin = POINT { x: 0, y: 0 };
        unsafe {
            ClientToScreen(hwnd, &mut origin);
            SetWindowPos(
                edit,
                null_mut(),
                origin.x + layout.edit.left,
                origin.y + layout.edit.top,
                (layout.edit.right - layout.edit.left).max(10),
                (layout.edit.bottom - layout.edit.top).max(10),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    panel.layout = Some(layout);
}

fn rect_eq(left: RECT, right: RECT) -> bool {
    left.left == right.left && left.top == right.top && left.right == right.right && left.bottom == right.bottom
}

fn set_graphics_quality(graphics: *mut GpGraphics) {
    unsafe {
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
        GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
        GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
    }
}

fn focus_edit(module: &mut SearchModule) {
    let hwnd = module.panel_hwnd;
    let edit = module.panel_edit;
    if hwnd.is_null() || edit.is_null() {
        return;
    }
    unsafe {
        SetForegroundWindow(hwnd);
        SetFocus(edit);
        SetForegroundWindow(edit);
    }
}

fn read_control_text(hwnd: HWND) -> String {
    unsafe {
        if hwnd.is_null() {
            return String::new();
        }
        let length = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied.min(length)])
    }
}

fn work_rect_at_cursor() -> RECT {
    unsafe {
        let mut point: POINT = zeroed();
        if GetCursorPos(&mut point) != 0 {
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) != 0 {
                return info.rcWork;
            }
        }
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        }
    }
}

fn work_rect_of_window(hwnd: HWND) -> RECT {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
            return info.rcWork;
        }
    }
    work_rect_at_cursor()
}

fn point_from_lparam(lparam: LPARAM) -> (i32, i32) {
    let value = lparam as u32;
    let x = (value & 0xFFFF) as u16 as i16 as i32;
    let y = ((value >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

fn on_edit_changed(module: &mut SearchModule) {
    if !module.panel.visible || module.panel.syncing {
        return;
    }
    let edit = module.panel_edit;
    let text = read_control_text(edit);
    module.panel.state.set_query(&text);
    let hwnd = module.panel_hwnd;
    unsafe {
        SetTimer(hwnd, PANEL_FILTER_TIMER, FILTER_DELAY_MS, None);
    }
    // The native EDIT paints its own text, so typing needs no panel paint.
    // Painting here would run before apply_filter (drawing the stale list)
    // and once per IME character, making a multi-character commit appear
    // one glyph at a time. The deferred timer repaints only on real change.
}

/// Parts of PanelState that the panel actually draws. A query change only
/// needs a repaint when one of these changes; plain text without an `@tail`
/// leaves the engine list untouched.
fn panel_visual_key(
    state: &PanelState,
) -> (Vec<usize>, usize, bool, Vec<usize>, i32, Option<usize>, bool) {
    (
        state.visible.clone(),
        state.current,
        state.nav_active,
        state.selected.clone(),
        state.scroll,
        state.hover,
        state.filtered,
    )
}

fn apply_pending_filter(module: &mut SearchModule) {
    let before = panel_visual_key(&module.panel.state);
    module.panel.state.apply_filter(&module.settings.engines);
    if panel_visual_key(&module.panel.state) != before {
        repaint_panel(module);
    }
}

fn submit_panel(module: &mut SearchModule, open_visible: Option<usize>) {
    let outcome = {
        let SearchModule { settings, panel, .. } = module;
        if panel.state.filter_pending {
            panel.state.apply_filter(&settings.engines);
        }
        match open_visible {
            Some(index) => panel.state.open_at(index, &settings.engines),
            None => panel.state.submit(&settings.engines),
        }
    };
    match outcome {
        SubmitOutcome::KeepOpen => repaint_panel(module),
        SubmitOutcome::Open(urls) => {
            for url in urls {
                if let Err(error) = engine::open_url(&url) {
                    crate::logging::warn("search", &error);
                }
            }
            hide_panel(module);
        }
    }
}

fn handle_key(module: &mut SearchModule, vk: u16) {
    if !module.panel.visible {
        return;
    }
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) < 0 };
    let Some(layout) = module.panel.layout.clone() else {
        return;
    };
    match vk {
        VK_ESCAPE => {
            if !module.panel.state.selected.is_empty() {
                module.panel.state.selected.clear();
                repaint_panel(module);
            } else {
                hide_panel(module);
            }
        }
        VK_RETURN => submit_panel(module, None),
        VK_UP => {
            if module.panel.state.move_selection(MoveDir::Prev, &layout) {
                repaint_panel(module);
            }
        }
        VK_DOWN => {
            if module.panel.state.move_selection(MoveDir::Next, &layout) {
                repaint_panel(module);
            }
        }
        VK_F if ctrl => {
            unsafe {
                KillTimer(module.panel_hwnd, PANEL_FILTER_TIMER);
            }
            module.panel.state.apply_filter(&module.settings.engines);
            repaint_panel(module);
        }
        _ => {}
    }
}

fn check_focus(module: &mut SearchModule) {
    if !module.panel.visible {
        return;
    }
    let foreground = unsafe { GetForegroundWindow() };
    if foreground != module.panel_hwnd && foreground != module.panel_edit {
        hide_panel(module);
    }
}

fn schedule_focus_check(module: &mut SearchModule) {
    let hwnd = module.panel_hwnd;
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP_CHECK_FOCUS, 0, 0);
        }
    }
}

fn on_mouse_move(module: &mut SearchModule, lparam: LPARAM) {
    let hwnd = module.panel_hwnd;
    unsafe {
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        TrackMouseEvent(&mut tracking);
    }
    let (x, y) = point_from_lparam(lparam);
    let hover = module
        .panel
        .layout
        .as_ref()
        .and_then(|layout| module.panel.state.hit_test(x, y, layout));
    if module.panel.state.hover != hover {
        module.panel.state.hover = hover;
        repaint_panel(module);
    }
}

fn on_mouse_leave(module: &mut SearchModule) {
    if module.panel.state.hover.take().is_some() {
        repaint_panel(module);
    }
}

fn on_click(module: &mut SearchModule, wparam: WPARAM, lparam: LPARAM) {
    if !module.panel.visible {
        return;
    }
    let (x, y) = point_from_lparam(lparam);
    let Some(layout) = module.panel.layout.clone() else {
        return;
    };
    let ctrl = (wparam & MK_CONTROL) != 0;
    if let Some(visible_index) = module.panel.state.hit_test(x, y, &layout) {
        if ctrl {
            module.panel.state.toggle_multi(visible_index);
            repaint_panel(module);
        } else {
            submit_panel(module, Some(visible_index));
            return;
        }
    }
    focus_edit(module);
}

fn on_wheel(module: &mut SearchModule, wparam: WPARAM) {
    let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
    let steps = delta / 120;
    if steps == 0 {
        return;
    }
    let Some(layout) = module.panel.layout.clone() else {
        return;
    };
    let step = ((layout.tile_h + layout.gap).max(1)) * 3;
    if module.panel.state.scroll_by(-steps * step, &layout) {
        repaint_panel(module);
    }
}

fn on_dpi_changed(module: &mut SearchModule) {
    let hwnd = module.panel_hwnd;
    if hwnd.is_null() {
        return;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    module.panel.dpi = dpi;
    if !module.panel.visible {
        return;
    }
    let work = work_rect_of_window(hwnd);
    let dims = module.wallpaper_dimensions();
    let (content_w, content_h, scale) = panel::content_size(&module.settings, dims, work, dpi);
    let pad = panel::shadow_padding(scale, &module.settings);
    module.panel.content_w = content_w;
    module.panel.content_h = content_h;
    module.panel.scale = scale;
    module.panel.pad = pad;
    module.panel.edit_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let win_w = content_w + pad * 2;
    let win_h = content_h + pad * 2;
    let mut rect: RECT = unsafe { zeroed() };
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    let left = rect.left + ((rect.right - rect.left) - win_w) / 2;
    let top = rect.top + ((rect.bottom - rect.top) - win_h) / 2;
    update_edit_style(module, scale);
    rebuild_panel_background(module);
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, left, top, win_w, win_h, SWP_NOACTIVATE);
    }
    repaint_panel(module);
}

unsafe extern "system" fn panel_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return 1;
    }
    let module = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SearchModule;
    match message {
        WM_HOTKEY if !module.is_null() && wparam == (*module).hotkey_id as usize => {
            show_panel(&mut *module);
            0
        }
        WM_APP_CHECK_FOCUS => {
            if !module.is_null() {
                check_focus(&mut *module);
            }
            0
        }
        WM_TIMER if wparam == PANEL_FILTER_TIMER => {
            KillTimer(hwnd, PANEL_FILTER_TIMER);
            if !module.is_null() && (*module).panel.visible {
                apply_pending_filter(&mut *module);
            }
            0
        }
        WM_COMMAND => {
            if !module.is_null() {
                let id = (wparam & 0xFFFF) as usize;
                let notification = ((wparam >> 16) & 0xFFFF) as u16;
                let from_edit = lparam as HWND == (*module).panel_edit || id == PANEL_EDIT_ID;
                if notification == EN_CHANGE && from_edit {
                    on_edit_changed(&mut *module);
                }
            }
            0
        }
        WM_CTLCOLOREDIT => {
            if !module.is_null() {
                let panel = &(*module).panel;
                let hdc = wparam as *mut c_void;
                SetBkColor(hdc, panel.edit_bg);
                SetTextColor(hdc, panel.edit_fg);
                SetBkMode(hdc, 1);
                if !panel.edit_pattern_brush.is_null() {
                    SetBrushOrgEx(hdc, 0, 0, null_mut());
                    return panel.edit_pattern_brush as LRESULT;
                }
                return panel.edit_brush as LRESULT;
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_KEYDOWN => {
            if !module.is_null() {
                handle_key(&mut *module, wparam as u16);
            }
            0
        }
        WM_ACTIVATE => {
            if !module.is_null() && (wparam & 0xFFFF) == 0 {
                schedule_focus_check(&mut *module);
            }
            0
        }
        WM_MOUSEMOVE => {
            if !module.is_null() {
                on_mouse_move(&mut *module, lparam);
            }
            0
        }
        WM_MOUSELEAVE => {
            if !module.is_null() {
                on_mouse_leave(&mut *module);
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !module.is_null() {
                on_click(&mut *module, wparam, lparam);
            }
            0
        }
        WM_MOUSEWHEEL => {
            if !module.is_null() {
                on_wheel(&mut *module, wparam);
            }
            0
        }
        WM_DPICHANGED => {
            if !module.is_null() {
                on_dpi_changed(&mut *module);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => 0,
        WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe extern "system" fn panel_edit_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    panel: usize,
) -> LRESULT {
    if message == WM_KEYDOWN {
        let key = wparam as u16;
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        if ctrl && key == VK_A {
            // Ctrl+A in the search box selects all of the input text.
            SendMessageW(hwnd, EM_SETSEL, 0, -1);
            return 0;
        }
        if key == VK_ESCAPE
            || key == VK_RETURN
            || key == VK_UP
            || key == VK_DOWN
            || (ctrl && key == VK_F)
        {
            PostMessageW(panel as HWND, WM_KEYDOWN, wparam, 0);
            return 0;
        }
    }
    if message == WM_CHAR && matches!(wparam as u16, 1 | 13 | 27) {
        return 0;
    }
    if message == WM_MOUSEWHEEL {
        PostMessageW(panel as HWND, WM_MOUSEWHEEL, wparam, lparam);
        return 0;
    }
    if message == WM_KILLFOCUS {
        PostMessageW(panel as HWND, WM_APP_CHECK_FOCUS, 0, 0);
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

/// Re-applies the saved settings to a visible panel (new wallpaper, radius,
/// engines or theme colours). Hidden panels rebuild on the next show.
pub fn apply_saved_settings(module: &mut SearchModule) {
    module.panel.icons.clear();
    module.panel.layout = None;
    if !module.panel.visible {
        return;
    }
    // Size and shadow may have changed in the settings window: recompute the
    // layered window's geometry before rebuilding its background.
    let hwnd = module.panel_hwnd;
    let dpi = module.panel.dpi.max(96);
    let work = work_rect_of_window(hwnd);
    let dims = module.wallpaper_dimensions();
    let (content_w, content_h, scale) = panel::content_size(&module.settings, dims, work, dpi);
    let pad = panel::shadow_padding(scale, &module.settings);
    {
        let SearchModule { settings, panel, .. } = module;
        panel.content_w = content_w;
        panel.content_h = content_h;
        panel.scale = scale;
        panel.pad = pad;
        panel.edit_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        panel.state.reset(&settings.engines);
    }
    update_edit_style(module, scale);
    rebuild_panel_background(module);
    let win_w = content_w + pad * 2;
    let win_h = content_h + pad * 2;
    let mut rect: RECT = unsafe { zeroed() };
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    let left = rect.left + ((rect.right - rect.left) - win_w) / 2;
    let top = rect.top + ((rect.bottom - rect.top) - win_h) / 2;
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, left, top, win_w, win_h, SWP_NOACTIVATE);
    }
    repaint_panel(module);
}
