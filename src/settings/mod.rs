pub mod actions;
pub mod layout;
pub mod model;
pub mod paint;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::Local;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateFontW, CreateSolidBrush,
    DeleteObject, EndPaint, GdiFlush, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow,
    ScreenToClient,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, UpdateWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateFromHDC, GdipDeleteGraphics, GdipSetCompositingQuality, GdipSetInterpolationMode,
    GdipRestoreGraphics, GdipSaveGraphics, GdipSetClipRectI, CombineModeIntersect,
    GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdipSetTextRenderingHint, GpGraphics,
    CompositingQualityHighQuality, InterpolationModeHighQualityBicubic, PixelOffsetModeNone,
    SmoothingModeAntiAlias, TextRenderingHintClearTypeGridFit,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_A, VK_CONTROL, VK_ESCAPE, VK_F4, VK_RETURN, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos,
    GetSystemMetrics, GetWindowLongPtrW, IsIconic, IsWindowVisible, IsZoomed, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SetTimer,
    CREATESTRUCTW, CS_DBLCLKS, GWLP_USERDATA, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT,
    HTLEFT, HTNOWHERE, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, MINMAXINFO,
    SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL,
    WM_ACTIVATE, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_SYSCHAR, WM_SYSKEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_PAINT, WM_SETFONT, WM_TIMER,
    WM_KILLFOCUS, WM_SETFOCUS, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCMOUSEMOVE, WM_SIZE, WNDCLASSW,
    WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_THICKFRAME,
};

use crate::search::panel;
use crate::search::render;
use crate::settings::layout::{CaptionButton, Route, WINDOW_LOGICAL_H, WINDOW_LOGICAL_W};
use crate::settings::model::{FieldId, SettingsState};
use crate::ui;
use crate::AppState;

const SETTINGS_CLASS: &str = "WindDesktop.Settings";
const SETTINGS_TITLE: &str = "设置";
const WM_APP: u32 = 0x8000;
pub const WM_APP_ICON_FETCHED: u32 = WM_APP + 10;
const WM_APP_EDIT_DONE: u32 = WM_APP + 11;
const ES_AUTOHSCROLL: u32 = 0x0080;
const EN_CHANGE: u16 = 0x0300;
const EM_SETCUEBANNER: u32 = 0x1501;
const EM_SETSEL: u32 = 0x00B1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const CLOCK_PREVIEW_TIMER: usize = 1;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUND: i32 = 2;

type SubclassProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;

#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(hwnd: HWND, subclass: SubclassProc, id: usize, data: usize) -> i32;
    fn DefSubclassProc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
}

static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

pub struct FetchResult {
    pub generation: u64,
    pub engine_id: String,
    pub result: Result<String, String>,
    pub done: bool,
}

fn window_style() -> u32 {
    WS_OVERLAPPED | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN
}

fn set_rounded_corners(hwnd: HWND) {
    let preference = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
    }
}

fn register_class() -> Result<(), String> {
    if CLASS_REGISTERED.load(Ordering::SeqCst) {
        return Ok(());
    }
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        if instance.is_null() {
            return Err("GetModuleHandleW failed".into());
        }
        let class_name = ui::wide(SETTINGS_CLASS);
        let mut window_class: WNDCLASSW = zeroed();
        window_class.style = CS_DBLCLKS;
        window_class.lpfnWndProc = Some(settings_proc);
        window_class.hInstance = instance;
        window_class.hIcon = crate::app_icon::small();
        window_class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        window_class.lpszClassName = class_name.as_ptr();
        if RegisterClassW(&window_class) == 0 {
            return Err("RegisterClassW failed for settings".into());
        }
    }
    CLASS_REGISTERED.store(true, Ordering::SeqCst);
    Ok(())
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

fn create_edits(state: &mut SettingsState) -> bool {
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        let face = ui::wide("Microsoft YaHei UI");
        let font_px = panel::px(state.scale, 13).max(11);
        let font = CreateFontW(-font_px, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let background = render::colorref(paint::surface_color(state.dark));
        let foreground = render::colorref(paint::ink_color(state.dark));
        let brush = CreateSolidBrush(background);
        if font.is_null() || brush.is_null() {
            if !font.is_null() {
                DeleteObject(font);
            }
            if !brush.is_null() {
                DeleteObject(brush);
            }
            return false;
        }
        state.edit_font = font;
        state.edit_font_px = font_px;
        state.edit_brush = brush;
        state.edit_bg = background;
        state.edit_fg = foreground;
        let class_name = ui::wide("EDIT");
        let empty = ui::wide("");
        for field in FieldId::ALL {
            let edit_style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | ES_AUTOHSCROLL;
            let edit = CreateWindowExW(
                0,
                class_name.as_ptr(),
                empty.as_ptr(),
                edit_style,
                0,
                0,
                10,
                10,
                state.hwnd,
                field.control_id() as *mut c_void,
                instance,
                null_mut(),
            );
            if edit.is_null() {
                return false;
            }
            SendMessageW(edit, WM_SETFONT, font as usize, 1);
            let cue = ui::wide(field.placeholder());
            SendMessageW(edit, EM_SETCUEBANNER, 1, cue.as_ptr() as LPARAM);
            SetWindowSubclass(edit, settings_edit_proc, 1, state.hwnd as usize);
            state.edits[field.index()] = edit;
        }
        true
    }
}

/// Opens the unified settings window (or brings an existing one to the front)
/// and routes it to `route`.
pub fn open(app: *mut AppState, route: Route) {
    if app.is_null() {
        return;
    }
    unsafe {
        let existing = (*app).settings_hwnd;
        if !existing.is_null() {
            if IsIconic(existing) != 0 {
                ShowWindow(existing, SW_RESTORE);
            } else if IsWindowVisible(existing) == 0 {
                ShowWindow(existing, SW_SHOWNORMAL);
            }
            SetForegroundWindow(existing);
            navigate(app, route);
            return;
        }
    }
    if let Err(error) = register_class() {
        crate::logging::error("settings", &format!("无法注册设置窗口类：{error}"));
        return;
    }
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        let class_name = ui::wide(SETTINGS_CLASS);
        let title = ui::wide(SETTINGS_TITLE);
        let style = window_style();
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            0,
            0,
            640,
            480,
            null_mut(),
            null_mut(),
            instance,
            app as *const c_void,
        );
        if hwnd.is_null() {
            crate::logging::error("settings", "CreateWindowExW failed for settings");
            return;
        }
        set_rounded_corners(hwnd);
        // Move onto the cursor monitor first so GetDpiForWindow reports its DPI.
        let work = work_rect_at_cursor();
        SetWindowPos(hwnd, null_mut(), work.left + 40, work.top + 40, 640, 480, SWP_NOZORDER | SWP_NOACTIVATE);
        let dpi = GetDpiForWindow(hwnd).max(96);
        let work_w = (work.right - work.left).max(1) as f32;
        let work_h = (work.bottom - work.top).max(1) as f32;
        // The self-drawn frame uses the requested outer dimensions as its client area.
        let scale = (dpi as f32 / 96.0)
            .min(work_w / WINDOW_LOGICAL_W as f32)
            .min(work_h / WINDOW_LOGICAL_H as f32)
            .clamp(0.5, 3.0);
        let client_w = panel::px(scale, WINDOW_LOGICAL_W);
        let client_h = panel::px(scale, WINDOW_LOGICAL_H);
        let win_w = client_w;
        let win_h = client_h;
        let left = work.left + ((work.right - work.left) - win_w) / 2;
        let top = work.top + ((work.bottom - work.top) - win_h) / 2;
        SetWindowPos(hwnd, null_mut(), left, top, win_w, win_h, SWP_NOZORDER | SWP_NOACTIVATE);

        let state = {
            let app_ref = &*app;
            SettingsState::new(
                hwnd,
                app_ref.app_data.settings.clone(),
                app_ref.search.settings.clone(),
                app_ref.app_data.settings.theme.mode == "dark",
                scale,
                client_w,
                client_h,
                &app_ref.app_data.paths,
                route,
            )
        };
        (*app).settings_state = Some(Box::new(state));
        (*app).settings_hwnd = hwnd;
        let paths = (*app).app_data.paths.clone();
        let created = {
            let Some(state) = (*app).settings_state.as_mut() else {
                return;
            };
            actions::initialize_state(state, &paths);
            create_edits(state)
        };
        if !created {
            crate::logging::error("settings", "failed to create settings input controls");
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        UpdateWindow(hwnd);
        SetTimer(hwnd, CLOCK_PREVIEW_TIMER, 10_000, None);
        actions::sync_edits(app);
        crate::logging::info("settings", "settings opened");
    }
}

pub fn close_window(app: *mut AppState) {
    if app.is_null() {
        return;
    }
    unsafe {
        let hwnd = (*app).settings_hwnd;
        if !hwnd.is_null() {
            actions::save_settings(app);
            DestroyWindow(hwnd);
        }
    }
}

pub fn navigate(app: *mut AppState, route: Route) {
    if app.is_null() {
        return;
    }
    unsafe {
        let hwnd = (*app).settings_hwnd;
        if let Some(state) = (*app).settings_state.as_mut() {
            state.section = route.section;
            state.page = route.page;
            state.scroll = 0;
            state.wheel_remainder = 0;
            state.hover = None;
            state.hover_rect = None;
            state.pressed = None;
            state.pressed_rect = None;
            state.focus = None;
            state.keyboard_focus = false;
            state.page_cache = None;
            state.appearance_cache = None;
            state.wallpaper_previews.clear();
            state.drag = None;
            state.capturing = None;
            state.engine_drag = None;
            state.edits_dirty = true;
            state.clear_message();
            if route.section == layout::Section::System { state.refresh_autostart(); }
        }
        if !hwnd.is_null() {
            actions::sync_edits(app);
            InvalidateRect(hwnd, null_mut(), 0);
        }
    }
}

#[cfg(test)]
unsafe fn paint_buffer(state: &mut SettingsState, buffer: &ui::bitmap::Bitmap, caption_only: bool) -> bool {
    let dirty = RECT { left: 0, top: 0, right: state.client_w, bottom: state.client_h };
    if !caption_only {
        state.page_cache = None;
    }
    paint_buffer_region(state, buffer, caption_only, dirty)
}

unsafe fn paint_buffer_region(
    state: &mut SettingsState,
    buffer: &ui::bitmap::Bitmap,
    caption_only: bool,
    dirty: RECT,
) -> bool {
    let mut graphics: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(buffer.hdc, &mut graphics) != 0 || graphics.is_null() {
        return false;
    }
    GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
    GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);
    GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
    GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
    GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
    if caption_only {
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let mut saved = 0;
        GdipSaveGraphics(graphics, &mut saved);
        GdipSetClipRectI(graphics, layout.caption.left, layout.caption.top,
            layout.caption.right - layout.caption.left, layout.caption.bottom - layout.caption.top,
            CombineModeIntersect);
        let saved_text = ui::push_text_clip(layout.caption);
        paint::paint_titlebar(graphics, state, &layout);
        ui::pop_text_clip(saved_text);
        GdipRestoreGraphics(graphics, saved);
    } else {
        paint::paint_settings(graphics, state, Some(dirty));
    }
    GdipDeleteGraphics(graphics);
    GdiFlush();
    true
}

unsafe fn paint_window(hwnd: HWND, app: *mut AppState) {
    let mut paint_struct: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut paint_struct);
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let width = (client.right - client.left).max(1);
    let height = (client.bottom - client.top).max(1);
    if !app.is_null() {
        if let Some(state) = (*app).settings_state.as_mut() {
            let resized = state.buffer.as_ref().map_or(true, |buffer| buffer.width != width || buffer.height != height);
            if resized {
                state.buffer = ui::bitmap::Bitmap::new(width, height);
                state.page_cache = None;
            }
            if let Some(buffer) = state.buffer.take() {
                let caption = layout::compute(state.client_w, state.client_h, state.scale).caption;
                let rect = if resized {
                    RECT { left: 0, top: 0, right: width, bottom: height }
                } else {
                    paint_struct.rcPaint
                };
                let caption_only = !resized && rect.left >= caption.left && rect.top >= caption.top
                    && rect.right <= caption.right && rect.bottom <= caption.bottom;
                if paint_buffer_region(state, &buffer, caption_only, rect) {
                    BitBlt(hdc, rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top,
                        buffer.hdc, rect.left, rect.top, SRCCOPY);
                } else {
                    crate::logging::error("settings", "无法绘制设置窗口缓冲区");
                }
                state.buffer = Some(buffer);
            }
        }
    }
    EndPaint(hwnd, &paint_struct);
}

fn point_from_lparam(lparam: LPARAM) -> (i32, i32) {
    let value = lparam as u32;
    let x = (value & 0xFFFF) as u16 as i16 as i32;
    let y = ((value >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

fn frame_hit_test(layout: &layout::Layout, x: i32, y: i32, maximized: bool) -> u32 {
    if x < 0 || y < 0 || x >= layout.client_w || y >= layout.client_h {
        return HTNOWHERE;
    }
    if !maximized {
        let border = layout.px(6);
        let horizontal = if x < border { -1 } else if x >= layout.client_w - border { 1 } else { 0 };
        let vertical = if y < border { -1 } else if y >= layout.client_h - border { 1 } else { 0 };
        let edge = match (horizontal, vertical) {
            (-1, -1) => HTTOPLEFT,
            (1, -1) => HTTOPRIGHT,
            (-1, 1) => HTBOTTOMLEFT,
            (1, 1) => HTBOTTOMRIGHT,
            (-1, 0) => HTLEFT,
            (1, 0) => HTRIGHT,
            (0, -1) => HTTOP,
            (0, 1) => HTBOTTOM,
            _ => HTCLIENT,
        };
        if edge != HTCLIENT { return edge; }
    }
    let above_navigation = y < layout.nav_sections[0].top;
    if y < layout.caption.bottom && (x >= layout.sidebar_w || above_navigation)
        && layout.caption_button_at(x, y).is_none() {
        HTCAPTION
    } else { HTCLIENT }
}

unsafe extern "system" fn settings_proc(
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
    let app = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    match message {
        WM_ACTIVATE => {
            if wparam & 0xFFFF != 0 && !app.is_null() {
                if let Some(state) = (*app).settings_state.as_mut() {
                    if state.section == layout::Section::System {
                        state.refresh_autostart();
                        state.page_cache = None;
                        InvalidateRect(hwnd, null_mut(), 0);
                    }
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_NCCALCSIZE => 0,
        WM_NCHITTEST => {
            if !app.is_null() {
                if let Some(state) = (*app).settings_state.as_ref() {
                    let (x, y) = point_from_lparam(lparam);
                    let mut point = POINT { x, y };
                    ScreenToClient(hwnd, &mut point);
                    let layout = layout::compute(state.client_w, state.client_h, state.scale);
                    return frame_hit_test(&layout, point.x, point.y, IsZoomed(hwnd) != 0) as LRESULT;
                }
            }
            HTCLIENT as LRESULT
        }
        WM_NCLBUTTONDBLCLK if wparam == HTCAPTION as usize => {
            ShowWindow(hwnd, if IsZoomed(hwnd) != 0 { SW_RESTORE } else { SW_MAXIMIZE });
            0
        }
        WM_NCMOUSEMOVE => {
            if !app.is_null() {
                actions::clear_hover(app);
                if let Some(state) = (*app).settings_state.as_mut() {
                    if state.caption_hover.take().is_some() {
                        let layout = layout::compute(state.client_w, state.client_h, state.scale);
                        InvalidateRect(hwnd, &layout.caption, 0);
                    }
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_APP_ICON_FETCHED => {
            if !app.is_null() {
                actions::on_icon_fetched(app);
            }
            0
        }
        WM_APP_EDIT_DONE => {
            if !app.is_null() {
                actions::on_edit_done(app);
            }
            0
        }
        WM_GETMINMAXINFO => {
            if !app.is_null() {
                if let Some(state) = (*app).settings_state.as_ref() {
                    let info = &mut *(lparam as *mut MINMAXINFO);
                    info.ptMinTrackSize.x = panel::px(state.scale, 960);
                    info.ptMinTrackSize.y = panel::px(state.scale, 600);
                    let mut monitor_info: MONITORINFO = zeroed();
                    monitor_info.cbSize = size_of::<MONITORINFO>() as u32;
                    if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor_info) != 0 {
                        info.ptMaxPosition.x = monitor_info.rcWork.left - monitor_info.rcMonitor.left;
                        info.ptMaxPosition.y = monitor_info.rcWork.top - monitor_info.rcMonitor.top;
                        info.ptMaxSize.x = monitor_info.rcWork.right - monitor_info.rcWork.left;
                        info.ptMaxSize.y = monitor_info.rcWork.bottom - monitor_info.rcWork.top;
                    }
                    return 0;
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_SIZE => {
            if !app.is_null() {
                if let Some(state) = (*app).settings_state.as_mut() {
                    let mut client: RECT = zeroed();
                    GetClientRect(hwnd, &mut client);
                    state.client_w = (client.right - client.left).max(1);
                    state.client_h = (client.bottom - client.top).max(1);
                    state.maximized = IsZoomed(hwnd) != 0;
                    state.caption_hover = None;
                    state.hover = None;
                    state.hover_rect = None;
                    state.pressed = None;
                    state.pressed_rect = None;
                    state.page_cache = None;
                    state.appearance_cache = None;
                    state.wallpaper_previews.clear();
                    state.wheel_remainder = 0;
                    state.drag = None;
                    state.engine_drag = None;
                }
                actions::sync_edits(app);
                InvalidateRect(hwnd, null_mut(), 0);
            }
            0
        }
        WM_PAINT => {
            paint_window(hwnd, app);
            0
        }
        WM_DPICHANGED => {
            if !app.is_null() {
                if let Some(state) = (*app).settings_state.as_mut() {
                    state.scale = ((wparam & 0xFFFF) as f32 / 96.0).clamp(0.5, 3.0);
                    state.page_cache = None;
                    state.appearance_cache = None;
                    state.wallpaper_previews.clear();
                    state.wheel_remainder = 0;
                    state.hover_rect = None;
                }
                let rect = &*(lparam as *const RECT);
                SetWindowPos(hwnd, null_mut(), rect.left, rect.top, rect.right - rect.left,
                    rect.bottom - rect.top, SWP_NOZORDER | SWP_NOACTIVATE);
                actions::sync_edits(app);
                InvalidateRect(hwnd, null_mut(), 0);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT => {
            if !app.is_null() {
                if let Some(state) = (*app).settings_state.as_ref() {
                    let hdc = wparam as *mut c_void;
                    SetBkColor(hdc, state.edit_bg);
                    SetTextColor(hdc, state.edit_fg);
                    SetBkMode(hdc, 1);
                    return state.edit_brush as LRESULT;
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_COMMAND => {
            if !app.is_null() {
                let id = (wparam & 0xFFFF) as usize;
                let notification = ((wparam >> 16) & 0xFFFF) as u16;
                if notification == EN_CHANGE {
                    if let Some(field) = FieldId::from_control_id(id) {
                        actions::on_edit_changed(app, field);
                    }
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if !app.is_null() {
                let (x, y) = point_from_lparam(lparam);
                let pointer_active = (*app).settings_state.as_ref()
                    .is_some_and(|state| state.pressed.is_some() || state.drag.is_some() || state.engine_drag.is_some());
                if pointer_active {
                    actions::on_mouse_move(app, x, y);
                    return 0;
                }
                let mut caption_active = false;
                if let Some(state) = (*app).settings_state.as_mut() {
                    let layout = layout::compute(state.client_w, state.client_h, state.scale);
                    let hover = layout.caption_button_at(x, y);
                    if hover.is_some() || state.caption_pressed.is_some() {
                        caption_active = true;
                        if state.caption_hover != hover {
                            state.caption_hover = hover;
                            InvalidateRect(hwnd, &layout.caption, 0);
                        }
                    } else if state.caption_hover.take().is_some() {
                        InvalidateRect(hwnd, &layout.caption, 0);
                    }
                }
                if caption_active { actions::clear_hover(app); } else { actions::on_mouse_move(app, x, y); }
                let mut tracking = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut tracking);
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !app.is_null() {
                let (x, y) = point_from_lparam(lparam);
                if let Some(state) = (*app).settings_state.as_mut() {
                    let layout = layout::compute(state.client_w, state.client_h, state.scale);
                    if let Some(button) = layout.caption_button_at(x, y) {
                        state.caption_pressed = Some(button);
                        state.caption_hover = Some(button);
                        SetCapture(hwnd);
                        InvalidateRect(hwnd, &layout.caption, 0);
                        return 0;
                    }
                }
                actions::on_click(app, x, y, wparam);
            }
            0
        }
        WM_LBUTTONUP => {
            if !app.is_null() {
                if let Some(state) = (*app).settings_state.as_mut() {
                    if let Some(pressed) = state.caption_pressed.take() {
                        let (x, y) = point_from_lparam(lparam);
                        let layout = layout::compute(state.client_w, state.client_h, state.scale);
                        let activated = layout.caption_button_at(x, y) == Some(pressed);
                        ReleaseCapture();
                        InvalidateRect(hwnd, &layout.caption, 0);
                        if activated {
                            match pressed {
                                CaptionButton::Minimize => { ShowWindow(hwnd, SW_MINIMIZE); }
                                CaptionButton::Maximize => { ShowWindow(hwnd, if IsZoomed(hwnd) != 0 { SW_RESTORE } else { SW_MAXIMIZE }); }
                                CaptionButton::Close => { PostMessageW(hwnd, WM_CLOSE, 0, 0); }
                            }
                        }
                        return 0;
                    }
                }
                let (x, y) = point_from_lparam(lparam);
                actions::on_mouse_up(app, x, y);
            }
            0
        }
        WM_MOUSELEAVE => {
            if !app.is_null() {
                actions::clear_hover(app);
                if let Some(state) = (*app).settings_state.as_mut() {
                    if state.caption_hover.take().is_some() {
                        let layout = layout::compute(state.client_w, state.client_h, state.scale);
                        InvalidateRect(hwnd, &layout.caption, 0);
                    }
                }
            }
            0
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if !app.is_null() {
                actions::cancel_pointer(app);
                if let Some(state) = (*app).settings_state.as_mut() {
                    if state.caption_pressed.take().is_some() {
                        let layout = layout::compute(state.client_w, state.client_h, state.scale);
                        InvalidateRect(hwnd, &layout.caption, 0);
                    }
                }
            }
            if message == WM_CANCELMODE { ReleaseCapture(); }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_MOUSEWHEEL => {
            if !app.is_null() {
                let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
                actions::on_wheel(app, delta);
            }
            0
        }
        WM_TIMER if wparam == CLOCK_PREVIEW_TIMER => {
            if !app.is_null() {
                if let Some(state) = (*app).settings_state.as_mut() {
                    if state.section == layout::Section::Desktop && state.page == 1 {
                        let minute = Local::now().format("%H%M").to_string().parse().unwrap_or(-1);
                        if state.clock_preview_minute != minute {
                            state.clock_preview_minute = minute;
                            let layout = layout::compute(state.client_w, state.client_h, state.scale);
                            let page = state.page_cache.as_ref();
                            if let Some(rect) = page.and_then(|page| page.widgets.iter().find_map(|widget| {
                                matches!(widget.kind, layout::WidgetKind::ClockPreview).then_some(widget.rect)
                            })) {
                                InvalidateRect(hwnd, &rect, 0);
                            } else {
                                InvalidateRect(hwnd, &layout.body, 0);
                            }
                        }
                    }
                }
            }
            0
        }
        WM_TIMER if wparam == actions::AUTOSAVE_TIMER_ID => {
            let interaction_active = !app.is_null()
                && (*app).settings_state.as_ref().is_some_and(|state| {
                    state.pressed.is_some() || state.drag.is_some()
                        || state.engine_drag.is_some_and(|drag| drag.active) || state.capturing.is_some()
                });
            if interaction_active {
                actions::schedule_autosave(hwnd);
            } else {
                KillTimer(hwnd, actions::AUTOSAVE_TIMER_ID);
                if !app.is_null() {
                    actions::save_settings(app);
                }
            }
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if message == WM_SYSKEYDOWN && wparam == VK_F4 as usize && !app.is_null()
                && (*app).settings_state.as_ref().map_or(true, |state| state.capturing.is_none()) {
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
            if !app.is_null() {
                actions::on_key(app, wparam as u16);
            }
            0
        }
        WM_SYSCHAR => 0,
        WM_CLOSE => {
            KillTimer(hwnd, actions::AUTOSAVE_TIMER_ID);
            if app.is_null() || actions::save_settings(app) {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, CLOCK_PREVIEW_TIMER);
            KillTimer(hwnd, actions::AUTOSAVE_TIMER_ID);
            if !app.is_null() {
                (*app).settings_hwnd = null_mut();
                (*app).settings_state = None;
            }
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe extern "system" fn settings_edit_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    owner: usize,
) -> LRESULT {
    if message == WM_KEYDOWN {
        let key = wparam as u16;
        if key == VK_A && GetKeyState(VK_CONTROL as i32) < 0 {
            // Ctrl+A selects all of the input text.
            SendMessageW(hwnd, EM_SETSEL, 0, -1);
            return 0;
        }
        if key == VK_ESCAPE {
            PostMessageW(owner as HWND, WM_KEYDOWN, VK_ESCAPE as usize, 0);
            return 0;
        }
        if key == VK_RETURN {
            PostMessageW(owner as HWND, WM_APP_EDIT_DONE, 0, 0);
            return 0;
        }
        if key == VK_TAB {
            SendMessageW(owner as HWND, WM_KEYDOWN, VK_TAB as usize, lparam);
            return 0;
        }
    }
    if message == WM_SETFOCUS || message == WM_KILLFOCUS {
        let parent = owner as HWND;
        let app = GetWindowLongPtrW(parent, GWLP_USERDATA) as *mut AppState;
        if !app.is_null() {
            actions::on_field_focus(app, hwnd, message == WM_SETFOCUS);
        }
    }
    if message == WM_CHAR && matches!(wparam as u16, 1 | 9 | 13 | 27) {
        return 0;
    }
    if message == WM_MOUSEWHEEL {
        PostMessageW(owner as HWND, WM_MOUSEWHEEL, wparam, lparam);
        return 0;
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Library, Settings};
    use crate::search::model::SearchSettings;
    use crate::settings::model::Thumb;
    use crate::storage::{AppData, StoragePaths};
    use windows_sys::Win32::Graphics::Gdi::{
        DrawTextW, FillRect, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
        DEFAULT_CHARSET, DEFAULT_PITCH, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
        FF_DONTCARE, OUT_TT_PRECIS, TRANSPARENT,
    };
    use windows_sys::Win32::Graphics::GdiPlus::{
        GdipCreateBitmapFromScan0, GdipGetImageGraphicsContext, GdipGraphicsClear, GpImage,
    };

    fn appearance_data() -> AppData {
        AppData {
            settings: Settings::default(), library: Library::default(),
            paths: StoragePaths::discover().expect("storage locations"),
        }
    }

    fn sample_wallpaper(state: &mut SettingsState, reference: &str, width: i32, height: i32) {
        let mut bitmap = null_mut();
        let mut graphics = null_mut();
        unsafe {
            assert_eq!(GdipCreateBitmapFromScan0(width, height, 0, 0x000E_200B, null_mut(), &mut bitmap), 0);
            assert_eq!(GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut graphics), 0);
            assert_eq!(GdipGraphicsClear(graphics, 0xFF40_7090), 0);
            ui::fill_rect(graphics, width / 4, height / 4, width * 3 / 4, height * 3 / 4, 0xFFB0_8040);
            GdipDeleteGraphics(graphics);
        }
        state.thumbs.insert(reference.into(), Thumb::new(bitmap as *mut GpImage, width, height));
        state.desktop.theme.background_image = Some(reference.into());
        state.desktop_wallpaper_dims = Some((width as u32, height as u32));
        state.page_cache = None;
    }

    fn appearance_state(data: &AppData, scale: f32, dark: bool) -> SettingsState {
        let mut state = SettingsState::new(null_mut(), data.settings.clone(), SearchSettings::default(),
            dark, scale, panel::px(scale, WINDOW_LOGICAL_W), panel::px(scale, WINDOW_LOGICAL_H - 160),
            &data.paths, Route::new(layout::Section::Desktop, 0));
        state.desktop.theme.mode = if dark { "dark" } else { "light" }.into();
        sample_wallpaper(&mut state, "backgrounds/scroll-regression.png", 64, 36);
        state
    }

    fn bitmap_snapshot(buffer: &ui::bitmap::Bitmap) -> Vec<u8> {
        unsafe { std::slice::from_raw_parts(buffer.bits,
            buffer.width as usize * buffer.height as usize * 4).to_vec() }
    }

    fn paint_reference_buffer(state: &mut SettingsState, buffer: &ui::bitmap::Bitmap, cache_images: bool) {
        state.page_cache = None;
        let mut graphics = null_mut();
        unsafe {
            assert_eq!(GdipCreateFromHDC(buffer.hdc, &mut graphics), 0);
            render::set_quality(graphics);
            GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);
            if cache_images {
                paint::paint_settings_without_appearance_cache(graphics, state, None);
            } else {
                paint::paint_settings_uncached(graphics, state, None);
            }
            GdipDeleteGraphics(graphics);
            GdiFlush();
        }
    }

    fn assert_rgb_equal(actual: &ui::bitmap::Bitmap, expected: &ui::bitmap::Bitmap, rect: RECT, label: &str) {
        assert_eq!((actual.width, actual.height), (expected.width, expected.height));
        for y in rect.top.max(0)..rect.bottom.min(actual.height) {
            for x in rect.left.max(0)..rect.right.min(actual.width) {
                let offset = (y as usize * actual.width as usize + x as usize) * 4;
                let actual = unsafe { *actual.bits.add(offset).cast::<u32>() } & 0x00FF_FFFF;
                let expected = unsafe { *expected.bits.add(offset).cast::<u32>() } & 0x00FF_FFFF;
                assert_eq!(actual, expected, "{label} at {x},{y}, cached {actual:#08x}, reference {expected:#08x}");
            }
        }
    }

    fn assert_outside_unchanged(before: &[u8], buffer: &ui::bitmap::Bitmap, dirty: RECT) {
        let after = unsafe { std::slice::from_raw_parts(buffer.bits, before.len()) };
        let stride = buffer.width as usize * 4;
        for y in 0..buffer.height {
            let start = y as usize * stride;
            if y < dirty.top || y >= dirty.bottom {
                assert_eq!(&after[start..start + stride], &before[start..start + stride],
                    "scroll preserves every byte above and below the viewport");
            } else {
                let left = start + dirty.left.clamp(0, buffer.width) as usize * 4;
                let right = start + dirty.right.clamp(0, buffer.width) as usize * 4;
                assert_eq!(&after[start..left], &before[start..left], "scroll preserves navigation pixels");
                assert_eq!(&after[right..start + stride], &before[right..start + stride]);
            }
        }
    }

    #[test]
    fn appearance_scroll_cache_matches_reference_and_keeps_feedback_live() {
        let data = appearance_data();
        let _launcher = ui::LauncherUi::new(&data, 96);
        for scale in [0.75f32, 1.0, 1.25, 1.5, 2.0] {
            for dark in [false, true] {
                let mut state = appearance_state(&data, scale, dark);
                let layout = layout::compute(state.client_w, state.client_h, scale);
                let buffer = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("settings buffer");
                let expected = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("reference buffer");
                assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
                assert_eq!(state.appearance_cache_builds, 1);
                let image_builds = state.wallpaper_preview_builds;
                assert!(image_builds > 0, "wallpaper scaling is cached");
                let max_scroll = layout::build_page(&state, &layout).max_scroll;
                for scroll in [0, 1, panel::px(scale, 12), panel::px(scale, 48), panel::px(scale, 96), max_scroll, 0] {
                    state.scroll = scroll.min(max_scroll);
                    state.page_cache = None;
                    let cache = state.appearance_cache.as_ref().expect("appearance cache");
                    let offset = state.scroll - cache.scroll_start;
                    let covered = offset >= 0 && offset + layout.body.bottom - layout.body.top <= cache.band_height;
                    let builds = state.appearance_cache_builds;
                    let before = bitmap_snapshot(&buffer);
                    assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, layout.body) });
                    assert_eq!(state.appearance_cache_builds, builds + usize::from(!covered),
                        "covered scrolling reuses the same native bitmap");
                    assert_eq!(state.wallpaper_preview_builds, image_builds, "scroll never rescales the wallpaper");
                    assert_outside_unchanged(&before, &buffer, layout.body);
                    paint_reference_buffer(&mut state, &expected, true);
                    assert_rgb_equal(&buffer, &expected, layout.body,
                        &format!("scroll {scroll}, scale {scale}, dark {dark}"));
                }

                state.scroll = panel::px(scale, 48).min(max_scroll);
                state.page_cache = None;
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, layout.body) });
                let index = if dark { 0 } else { 1 };
                let target = layout::Target::Segment(layout::SegmentId::ThemeMode, index);
                let page = layout::build_page(&state, &layout);
                let rect = page.focus_targets.iter().find(|(hit, _)| *hit == target).expect("theme control").1;
                let margin = panel::px(scale, 12);
                let dirty = RECT { left: rect.left - margin, top: rect.top - margin,
                    right: rect.right + margin, bottom: rect.bottom + margin };
                let baseline = bitmap_snapshot(&buffer);
                // The first cache build may be caused by a small pointer update.
                // Its static text must still cover the entire reusable strip.
                state.appearance_cache = None;
                let builds = state.appearance_cache_builds;
                for (hover, pressed, keyboard) in [(true, false, false), (true, true, false),
                    (false, false, true), (false, false, false)]
                {
                    state.hover = hover.then_some(target);
                    state.pressed = pressed.then_some(target);
                    state.focus = keyboard.then_some(target);
                    state.keyboard_focus = keyboard;
                    let before = bitmap_snapshot(&buffer);
                    assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, dirty) });
                    assert_outside_unchanged(&before, &buffer, dirty);
                    assert_eq!(state.appearance_cache_builds, builds + 1, "feedback remains outside static cache pixels");
                    paint_reference_buffer(&mut state, &expected, true);
                    assert_rgb_equal(&buffer, &expected, layout.body,
                        &format!("feedback {hover}/{pressed}/{keyboard}, scale {scale}, dark {dark}"));
                    if hover || pressed || keyboard { assert_ne!(bitmap_snapshot(&buffer), baseline); }
                }
                state.scroll = panel::px(scale, 96).min(max_scroll);
                state.page_cache = None;
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, layout.body) });
                paint_reference_buffer(&mut state, &expected, true);
                assert_rgb_equal(&buffer, &expected, layout.body, "cache built during hover contains complete static text");
            }
        }
    }

    #[test]
    fn appearance_cache_rebuilds_for_visual_changes_and_bounds_portrait_memory() {
        let data = appearance_data();
        let _launcher = ui::LauncherUi::new(&data, 96);
        let mut state = appearance_state(&data, 1.0, false);
        let buffer = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("settings buffer");
        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        for change in 0..9 {
            match change {
                0 => state.desktop.theme.page_dot_color = "#e07040".into(),
                1 => state.dark = true,
                2 => state.desktop.theme.mode = "dark".into(),
                3 => state.desktop.theme.sync_settings_theme = !state.desktop.theme.sync_settings_theme,
                4 => sample_wallpaper(&mut state, "backgrounds/changed.png", 64, 36),
                5 => state.client_w -= 100,
                6 => state.client_h -= 60,
                7 => {
                    state.scale = 1.5;
                    state.client_w = panel::px(state.scale, WINDOW_LOGICAL_W);
                    state.client_h = panel::px(state.scale, WINDOW_LOGICAL_H - 160);
                }
                _ => sample_wallpaper(&mut state, "backgrounds/portrait.png", 32, 1024),
            }
            let builds = state.appearance_cache_builds;
            let buffer = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("changed buffer");
            let expected = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("reference buffer");
            assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
            assert_eq!(state.appearance_cache_builds, builds + 1, "visual change {change} rebuilds the cache");
            paint_reference_buffer(&mut state, &expected, true);
            let layout = layout::compute(state.client_w, state.client_h, state.scale);
            assert_rgb_equal(&buffer, &expected, layout.body, &format!("visual change {change}"));
            let cache = state.appearance_cache.as_ref().expect("bounded cache");
            assert!(cache.bitmap.width as usize * cache.bitmap.height as usize * 4 <= 32 * 1024 * 1024);
            assert!(cache.band_height <= (layout.body.bottom - layout.body.top) * 2);
            let pixels: usize = state.wallpaper_previews.iter()
                .map(|preview| preview.image.width as usize * preview.image.height as usize).sum();
            assert!(pixels <= 4 * 1024 * 1024);
            assert!(state.wallpaper_previews.len() <= 4);
        }
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = layout::build_page(&state, &layout);
        let portrait = page.widgets.iter().find(|widget|
            matches!(widget.kind, layout::WidgetKind::BackgroundPreview { .. })).expect("portrait preview");
        assert!(portrait.rect.bottom - portrait.rect.top > (layout.body.bottom - layout.body.top) * 8,
            "the full portrait keeps its original aspect ratio");
        let buffer = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("portrait buffer");
        let expected = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("reference buffer");
        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        for scroll in [page.max_scroll / 2, page.max_scroll, 0] {
            let builds = state.appearance_cache_builds;
            state.scroll = scroll;
            state.page_cache = None;
            let before = bitmap_snapshot(&buffer);
            assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, layout.body) });
            assert_eq!(state.appearance_cache_builds, builds + 1, "leaving the cached strip rebuilds it once");
            assert_outside_unchanged(&before, &buffer, layout.body);
            paint_reference_buffer(&mut state, &expected, true);
            assert_rgb_equal(&buffer, &expected, layout.body, "portrait tiles keep sampling positions stable");
        }
    }

    #[test]
    fn oversized_wallpaper_tiles_keep_sampling_stable() {
        let data = appearance_data();
        let _launcher = ui::LauncherUi::new(&data, 96);
        for (width, height) in [(32, 1024), (4096, 32)] {
            let mut state = appearance_state(&data, 2.0, false);
            sample_wallpaper(&mut state, "backgrounds/oversized.png", width, height);
            let layout = layout::compute(state.client_w, state.client_h, state.scale);
            let page = layout::build_page(&state, &layout);
            let buffer = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("tiled buffer");
            let expected = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("reference buffer");
            assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
            for scroll in [0, page.max_scroll / 2, page.max_scroll] {
                state.scroll = scroll;
                state.page_cache = None;
                let before = bitmap_snapshot(&buffer);
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, layout.body) });
                assert_outside_unchanged(&before, &buffer, layout.body);
                paint_reference_buffer(&mut state, &expected, true);
                assert_rgb_equal(&buffer, &expected, layout.body,
                    &format!("wallpaper {width}x{height}, scroll {scroll}, DPI 200%"));
                assert!(state.wallpaper_previews.len() <= 4);
                let pixels: usize = state.wallpaper_previews.iter()
                    .map(|preview| preview.image.width as usize * preview.image.height as usize).sum();
                assert!(pixels <= 4 * 1024 * 1024);
            }
            assert!(state.wallpaper_previews.iter().any(|preview|
                preview.target_width as usize * preview.target_height as usize > 4 * 1024 * 1024
                    && preview.image.width <= 1024 && preview.image.height <= 1024),
                "oversized targets use bounded tiles");
        }
    }

    #[test]
    #[ignore = "release rendering measurements run separately on Windows Actions"]
    fn measure_settings_appearance_scroll() {
        use std::time::Instant;
        let data = appearance_data();
        let _launcher = ui::LauncherUi::new(&data, 96);
        for scale in [1.0f32, 1.5] {
            let mut state = appearance_state(&data, scale, false);
            sample_wallpaper(&mut state, "backgrounds/4k-benchmark.png", 3840, 2160);
            let layout = layout::compute(state.client_w, state.client_h, scale);
            let buffer = ui::bitmap::Bitmap::new(state.client_w, state.client_h).expect("measurement buffer");
            assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
            let positions = [panel::px(scale, 48), panel::px(scale, 96)];
            let mut cached = Vec::new();
            let mut original = Vec::new();
            for frame in 0..140 {
                state.scroll = positions[frame % 2];
                state.page_cache = None;
                let start = Instant::now();
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, layout.body) });
                if frame >= 12 { cached.push(start.elapsed().as_secs_f64() * 1000.0); }
            }
            assert_eq!(state.appearance_cache_builds, 1, "continuous scrolling reuses the static bitmap");
            let image_builds = state.wallpaper_preview_builds;
            for frame in 0..140 {
                state.scroll = positions[frame % 2];
                state.page_cache = None;
                let start = Instant::now();
                paint_reference_buffer(&mut state, &buffer, false);
                if frame >= 12 { original.push(start.elapsed().as_secs_f64() * 1000.0); }
            }
            assert_eq!(state.wallpaper_preview_builds, image_builds, "the reference path disables all new caches");
            let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
            let original_mean = mean(&original);
            let cached_mean = mean(&cached);
            cached.sort_by(f64::total_cmp);
            original.sort_by(f64::total_cmp);
            let p95 = cached.len() * 95 / 100;
            println!("::notice title=Settings scroll rendering::DPI {}%, 4K wallpaper, 128 frames. Original full window {:.3} ms average / {:.3} ms p95. Cached viewport {:.3} ms average / {:.3} ms p95. {:.2}x speedup. Static bitmap builds {}.",
                (scale * 100.0).round() as i32, original_mean, original[p95], cached_mean, cached[p95],
                original_mean / cached_mean, state.appearance_cache_builds);
        }
    }

    #[test]
    fn custom_frame_exposes_caption_buttons_dragging_and_resize_edges() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, WS_CAPTION};
        assert_eq!(window_style() & WS_CAPTION, 0);
        assert_ne!(window_style() & WS_THICKFRAME, 0);
        register_class().expect("settings window class");
        unsafe {
            let class_name = ui::wide(SETTINGS_CLASS);
            let title = ui::wide(SETTINGS_TITLE);
            let hwnd = CreateWindowExW(0, class_name.as_ptr(), title.as_ptr(), window_style(),
                0, 0, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H, null_mut(), null_mut(),
                GetModuleHandleW(null_mut()), null_mut());
            assert!(!hwnd.is_null(), "hidden settings window");
            let mut client: RECT = zeroed();
            let mut outer: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            GetWindowRect(hwnd, &mut outer);
            DestroyWindow(hwnd);
            assert_eq!(client.right - client.left, outer.right - outer.left, "client spans the outer window width");
            assert_eq!(client.bottom - client.top, outer.bottom - outer.top, "client spans the outer window height");
        }
        for scale in [0.75, 1.0, 1.25, 1.5, 2.0] {
            let width = panel::px(scale, WINDOW_LOGICAL_W);
            let height = panel::px(scale, WINDOW_LOGICAL_H);
            let layout = layout::compute(width, height, scale);
            assert_eq!(layout.caption.bottom, panel::px(scale, layout::TITLEBAR_LOGICAL_H));
            assert_eq!(layout.content.top, 0);
            assert_eq!(layout.nav_sections[0].top, panel::px(scale, 18));
            assert_eq!(layout.breadcrumb.top, panel::px(scale, 16));
            assert!(layout.breadcrumb.right < layout.caption.left);
            assert!(layout.reset_button.top > layout.caption.bottom);
            for (button, rect) in CaptionButton::ALL.iter().zip(layout.caption_buttons) {
                let x = (rect.left + rect.right) / 2;
                let y = (rect.top + rect.bottom) / 2;
                assert_eq!(layout.caption_button_at(x, y), Some(*button));
                assert_eq!(frame_hit_test(&layout, x, y, false), HTCLIENT);
                assert_eq!(frame_hit_test(&layout, x, y, true), HTCLIENT);
            }
            assert_eq!(frame_hit_test(&layout, width / 2, layout.caption.bottom / 2, false), HTCAPTION);
            let section = layout.nav_sections[0];
            assert_eq!(frame_hit_test(&layout, (section.left + section.right) / 2,
                (section.top + section.bottom) / 2, false), HTCLIENT);
            let reset = layout.reset_button;
            assert_eq!(frame_hit_test(&layout, (reset.left + reset.right) / 2,
                (reset.top + reset.bottom) / 2, false), HTCLIENT);
            assert_eq!(frame_hit_test(&layout, 1, 1, false), HTTOPLEFT);
            assert_eq!(frame_hit_test(&layout, width - 1, height - 1, false), HTBOTTOMRIGHT);
            assert_eq!(frame_hit_test(&layout, 1, height / 2, false), HTLEFT);
            assert_eq!(frame_hit_test(&layout, width / 2, height - 1, false), HTBOTTOM);
            assert_eq!(frame_hit_test(&layout, 1, height / 2, true), HTCLIENT);
            assert_eq!(frame_hit_test(&layout, -1, 10, false), HTNOWHERE);
        }
    }

    #[test]
    fn clock_preview_tracks_clock_color_and_visibility() {
        let data = AppData {
            settings: Settings::default(),
            library: Library::default(),
            paths: StoragePaths::discover().expect("storage locations"),
        };
        let _launcher = ui::LauncherUi::new(&data, 96);
        let width = WINDOW_LOGICAL_W;
        let height = WINDOW_LOGICAL_H;
        let mut state = SettingsState::new(
            null_mut(),
            data.settings.clone(),
            SearchSettings::default(),
            false,
            1.0,
            width,
            height,
            &data.paths,
            Route::new(layout::Section::Desktop, 1),
        );
        state.desktop.theme.clock.color = "#ff0000".into();
        state.desktop.theme.clock.shadow = false;
        state.desktop.theme.clock.set_size_px(32);
        let page = layout::build_page(&state, &layout::compute(width, height, 1.0));
        let preview = page.widgets.iter().find_map(|widget| {
            matches!(widget.kind, layout::WidgetKind::ClockPreview).then_some(widget.rect)
        }).expect("clock preview");
        let buffer = ui::bitmap::Bitmap::new(width, height).expect("settings buffer");
        let count_color = |red: bool, blue: bool| {
            let mut count = 0usize;
            for y in preview.top..preview.bottom {
                for x in preview.left..preview.right {
                    let color = unsafe {
                        *buffer.bits.add((y as usize * width as usize + x as usize) * 4)
                            .cast::<u32>() & 0x00FF_FFFF
                    };
                    let r = (color >> 16) & 0xFF;
                    let g = (color >> 8) & 0xFF;
                    let b = color & 0xFF;
                    if (red && r > 150 && g < 110 && b < 110)
                        || (blue && b > 150 && r < 110 && g < 110)
                    {
                        count += 1;
                    }
                }
            }
            count
        };

        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        let small_red_count = count_color(true, false);
        assert!(small_red_count > 0, "visible clock uses the selected red color");

        state.desktop.theme.clock.set_size_px(80);
        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        let medium_red_count = count_color(true, false);
        assert!(medium_red_count > small_red_count, "larger size grows the preview clock");

        state.desktop.theme.clock.set_size_px(120);
        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        assert!(count_color(true, false) > medium_red_count, "maximum clock size remains visible and larger");

        state.desktop.theme.clock.color = "#0000ff".into();
        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        assert_eq!(count_color(true, false), 0);
        assert!(count_color(false, true) > 0, "preview updates to the selected blue color");

        state.desktop.theme.clock.shadow = true;
        state.desktop.theme.clock.shadow_color = "#ff0000".into();
        state.desktop.theme.clock.shadow_blur = 0;
        state.desktop.theme.clock.shadow_y = 6;
        state.desktop.theme.clock.shadow_opacity = 100;
        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        assert!(count_color(true, false) > 0, "preview reflects the configured text shadow");

        state.desktop.theme.clock.show = false;
        assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
        assert_eq!(count_color(true, false), 0);
        assert_eq!(count_color(false, true), 0, "hidden clocks leave only the status pill");
    }

    #[test]
    fn appearance_hdc_preserves_hinted_text_previews_and_partial_caption_paints() {
        let data = AppData {
            settings: Settings::default(), library: Library::default(),
            paths: StoragePaths::discover().expect("storage locations"),
        };
        let _launcher = ui::LauncherUi::new(&data, 96);
        for scale in [1.0, 1.5] {
            let width = panel::px(scale, WINDOW_LOGICAL_W);
            let height = panel::px(scale, WINDOW_LOGICAL_H);
            let layout = layout::compute(width, height, scale);
            for dark in [false, true] {
                let mut state = SettingsState::new(null_mut(), data.settings.clone(), SearchSettings::default(),
                    dark, scale, width, height, &data.paths, Route::new(layout::Section::Desktop, 0));
                let reference = "backgrounds/preview-regression.png";
                state.desktop.theme.background_image = Some(reference.into());
                state.desktop_wallpaper_dims = Some((64, 36));
                state.desktop.theme.mode = if dark { "dark" } else { "light" }.into();
                let mut sample = null_mut();
                let mut graphics = null_mut();
                unsafe {
                    assert_eq!(GdipCreateBitmapFromScan0(64, 36, 0, 0x000E_200B, null_mut(), &mut sample), 0);
                    assert_eq!(GdipGetImageGraphicsContext(sample as *mut GpImage, &mut graphics), 0);
                    assert_eq!(GdipGraphicsClear(graphics, 0xFF40_7090), 0);
                    GdipDeleteGraphics(graphics);
                }
                state.thumbs.insert(reference.into(), Thumb::new(sample as *mut GpImage, 64, 36));
                let page = layout::build_page(&state, &layout);
                let theme_rect = page.widgets.iter().find_map(|widget|
                    matches!(widget.kind, layout::WidgetKind::ThemeCard { index: 0, .. }).then_some(widget.rect))
                    .expect("light preview");
                let wallpaper_rect = page.widgets.iter().find_map(|widget|
                    matches!(widget.kind, layout::WidgetKind::BackgroundPreview { .. }).then_some(widget.rect))
                    .expect("wallpaper preview");
                let buffer = ui::bitmap::Bitmap::new(width, height).expect("settings buffer");
                assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
                let pixel = |x: i32, y: i32| unsafe {
                    *buffer.bits.add((y as usize * width as usize + x as usize) * 4).cast::<u32>() & 0x00FF_FFFF
                };
                assert_eq!(pixel(layout.sidebar_w / 2, height - panel::px(scale, 100)),
                    if dark { 0x0027_2729 } else { 0x00EB_ECEE });
                assert_eq!(pixel(layout.sidebar_w / 2, panel::px(scale, 8)),
                    if dark { 0x0027_2729 } else { 0x00EB_ECEE }, "sidebar reaches the window top");
                assert_eq!(pixel(layout.sidebar_w + panel::px(scale, 8), panel::px(scale, 8)),
                    if dark { 0x001C_1C1E } else { 0x00F9_F9FA }, "header uses the workspace background");
                assert_eq!(pixel(theme_rect.left + panel::px(scale, 40), theme_rect.top + panel::px(scale, 15)),
                    0x0040_7090, "wallpaper reaches the top of the theme preview");
                let wallpaper_sample_y = (wallpaper_rect.bottom - panel::px(scale, 16))
                    .min(layout.body.bottom - panel::px(scale, 16));
                assert_eq!(pixel(wallpaper_rect.left + panel::px(scale, 30), wallpaper_sample_y),
                    0x0040_7090, "wallpaper remains visible where the filename label used to be");

                // Compare the settings heading with direct ClearType DrawTextW output.
                let title_w = layout.title.right - layout.title.left;
                let title_h = layout.title.bottom - layout.title.top;
                let expected = ui::bitmap::Bitmap::new(title_w, title_h).expect("text reference bitmap");
                let mut rect = RECT { left: 0, top: 0, right: title_w, bottom: title_h };
                let face = paint::face_ui();
                let value: Vec<u16> = "外观".encode_utf16().collect();
                unsafe {
                    let brush = CreateSolidBrush(render::colorref(if dark { 0xFF1C_1C1E } else { 0xFFF9_F9FA }));
                    FillRect(expected.hdc, &rect, brush);
                    DeleteObject(brush);
                    let font = CreateFontW(-panel::px(scale, 24), 0, 0, 0, 700, 0, 0, 0,
                        DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                        CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, face.as_ptr());
                    let previous = SelectObject(expected.hdc, font);
                    SetBkMode(expected.hdc, TRANSPARENT as i32);
                    SetTextColor(expected.hdc, render::colorref(if dark { 0xFFF5_F5F7 } else { 0xFF1D_1D1F }));
                    DrawTextW(expected.hdc, value.as_ptr(), value.len() as i32, &mut rect,
                        DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | DT_END_ELLIPSIS);
                    SelectObject(expected.hdc, previous);
                    DeleteObject(font);
                    GdiFlush();
                }
                for y in 0..title_h {
                    for x in 0..title_w {
                        let reference = unsafe { *expected.bits.add(((y * title_w + x) * 4) as usize).cast::<u32>() } & 0x00FF_FFFF;
                        assert_eq!(pixel(layout.title.left + x, layout.title.top + y), reference,
                            "heading pixels match native text at {x},{y}");
                    }
                }
                let byte_len = width as usize * height as usize * 4;
                let before = unsafe { std::slice::from_raw_parts(buffer.bits, byte_len) }.to_vec();
                state.caption_hover = Some(CaptionButton::Close);
                state.maximized = true;
                assert!(unsafe { paint_buffer(&mut state, &buffer, true) });
                let close = layout.caption_buttons[2];
                assert_eq!(pixel(close.left + panel::px(scale, 8), (close.top + close.bottom) / 2), 0x00E8_1123);
                let after = unsafe { std::slice::from_raw_parts(buffer.bits, byte_len) };
                let stride = width as usize * 4;
                for y in 0..height {
                    let start = y as usize * stride;
                    if y >= layout.caption.top && y < layout.caption.bottom {
                        let left_end = start + layout.caption.left as usize * 4;
                        let right_start = start + layout.caption.right as usize * 4;
                        assert_eq!(&after[start..left_end], &before[start..left_end], "navigation and breadcrumb stay cached");
                        assert_eq!(&after[right_start..start + stride], &before[right_start..start + stride]);
                    } else {
                        assert_eq!(&after[start..start + stride], &before[start..start + stride], "page stays cached outside caption buttons");
                    }
                }
                state.caption_hover = None;
                state.maximized = false;
                assert!(unsafe { paint_buffer(&mut state, &buffer, true) });
                for y in layout.caption.top..layout.caption.bottom {
                    for x in layout.caption.left..layout.caption.right {
                        let offset = ((y * width + x) * 4) as usize;
                        let expected = u32::from_le_bytes(before[offset..offset + 4].try_into().unwrap()) & 0x00FF_FFFF;
                        assert_eq!(pixel(x, y), expected,
                            "clearing caption hover restores RGB at {x},{y}, scale {scale}, dark {dark}");
                    }
                }
            }
        }
    }

    #[test]
    fn body_partial_paints_preserve_cached_pixels_and_restore_control_states() {
        let data = AppData {
            settings: Settings::default(), library: Library::default(),
            paths: StoragePaths::discover().expect("storage locations"),
        };
        let _launcher = ui::LauncherUi::new(&data, 96);
        for dark in [false, true] {
            for scale in [0.75f32, 1.0, 1.5, 2.0] {
                let width = panel::px(scale, WINDOW_LOGICAL_W);
                let height = panel::px(scale, WINDOW_LOGICAL_H);
                let mut state = SettingsState::new(
                    null_mut(), data.settings.clone(), SearchSettings::default(), dark, scale,
                    width, height, &data.paths, Route::new(layout::Section::Desktop, 1),
                );
                state.desktop.theme.mode = if dark { "dark" } else { "light" }.into();
                state.desktop.theme.clock.show = false;
                let layout = layout::compute(width, height, scale);
                let page = layout::build_page(&state, &layout);
                let target = layout::Target::Button(layout::ButtonId::PickClockColor);
                let rect = page.hits.iter().find(|(hit, _)| *hit == target).expect("clock colour action").1;
                let margin = panel::px(scale, 12);
                let dirty = RECT { left: rect.left - margin, top: rect.top - margin,
                    right: rect.right + margin, bottom: rect.bottom + margin };
                let buffer = ui::bitmap::Bitmap::new(width, height).expect("settings buffer");
                let snapshot = || unsafe {
                    std::slice::from_raw_parts(buffer.bits, width as usize * height as usize * 4).to_vec()
                };
                assert!(unsafe { paint_buffer(&mut state, &buffer, false) });
                let baseline = snapshot();
                state.hover = Some(target);
                state.pressed = Some(target);
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, dirty) });
                let pressed = snapshot();
                assert_ne!(baseline, pressed, "press feedback changes the control");
                for y in 0..height {
                    for x in 0..width {
                        if x < dirty.left || x >= dirty.right || y < dirty.top || y >= dirty.bottom {
                            let offset = (y as usize * width as usize + x as usize) * 4;
                            assert_eq!(&pressed[offset..offset + 4], &baseline[offset..offset + 4],
                                "partial body painting stays inside the dirty region");
                        }
                    }
                }
                state.hover = None;
                state.pressed = None;
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, dirty) });
                let restored = snapshot();
                for offset in (0..restored.len()).step_by(4) {
                    assert_eq!(&restored[offset..offset + 3], &baseline[offset..offset + 3],
                        "clearing press and hover restores RGB pixels");
                }
                state.focus = Some(target);
                state.keyboard_focus = true;
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, dirty) });
                assert_ne!(snapshot(), baseline, "keyboard navigation displays a focus ring");
                state.focus = None;
                state.keyboard_focus = false;
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, dirty) });
                let restored = snapshot();
                for offset in (0..restored.len()).step_by(4) {
                    assert_eq!(&restored[offset..offset + 3], &baseline[offset..offset + 3],
                        "clearing keyboard focus restores RGB pixels");
                }
                let nav_target = layout::Target::Page(Route::new(layout::Section::Desktop, 2));
                let nav_rect = layout.nav[2];
                let nav_dirty = RECT { left: nav_rect.left - margin, top: nav_rect.top - margin,
                    right: nav_rect.right + margin, bottom: nav_rect.bottom + margin };
                state.hover = Some(nav_target);
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, nav_dirty) });
                state.hover = None;
                assert!(unsafe { paint_buffer_region(&mut state, &buffer, false, nav_dirty) });
                let restored = snapshot();
                for offset in (0..restored.len()).step_by(4) {
                    assert_eq!(&restored[offset..offset + 3], &baseline[offset..offset + 3],
                        "navigation hover restores RGB pixels");
                }
            }
        }
    }
}
