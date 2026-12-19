pub mod actions;
pub mod layout;
pub mod model;
pub mod paint;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, UpdateWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateFromHDC, GdipDeleteGraphics, GdipSetCompositingQuality, GdipSetInterpolationMode,
    GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdipSetTextRenderingHint, GpGraphics,
    CompositingQualityHighQuality, InterpolationModeHighQualityBicubic, PixelOffsetModeNone,
    SmoothingModeAntiAlias, TextRenderingHintClearTypeGridFit,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos,
    GetSystemMetrics, GetWindowLongPtrW, IsWindowVisible, LoadCursorW, PostMessageW, RegisterClassW,
    SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW,
    GWLP_USERDATA, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_SHOWNORMAL, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WM_PAINT, WM_SETFONT, WM_SIZE, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
};

use crate::search::panel;
use crate::search::render;
use crate::search::settings::layout::{WINDOW_LOGICAL_H, WINDOW_LOGICAL_W};
use crate::search::settings::model::{FieldId, SettingsState};
use crate::search::SearchModule;
use crate::ui;

const SETTINGS_CLASS: &str = "WindDesktop.SearchSettings";
const SETTINGS_TITLE: &str = "搜索面板设置";
const WM_APP: u32 = 0x8000;
pub const WM_APP_ICON_FETCHED: u32 = WM_APP + 10;
const WM_APP_EDIT_DONE: u32 = WM_APP + 11;
const ES_AUTOHSCROLL: u32 = 0x0080;
const EN_CHANGE: u16 = 0x0300;
const EM_SETCUEBANNER: u32 = 0x1501;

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
        window_class.style = 0;
        window_class.lpfnWndProc = Some(settings_proc);
        window_class.hInstance = instance;
        window_class.hIcon = crate::app_icon::small();
        window_class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        window_class.lpszClassName = class_name.as_ptr();
        if RegisterClassW(&window_class) == 0 {
            return Err("RegisterClassW failed for search settings".into());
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
        let font_px = panel::px(state.scale, 14).max(11);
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
            let edit = CreateWindowExW(
                0,
                class_name.as_ptr(),
                empty.as_ptr(),
                WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | ES_AUTOHSCROLL,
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

pub fn open_settings(module: &mut SearchModule) {
    if !module.settings_hwnd.is_null() {
        unsafe {
            if IsWindowVisible(module.settings_hwnd) == 0 {
                ShowWindow(module.settings_hwnd, SW_SHOWNORMAL);
            }
            SetForegroundWindow(module.settings_hwnd);
        }
        return;
    }
    if let Err(error) = register_class() {
        crate::logging::error("search", &format!("无法注册搜索设置窗口类：{error}"));
        return;
    }
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        let class_name = ui::wide(SETTINGS_CLASS);
        let title = ui::wide(SETTINGS_TITLE);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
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
            module as *const SearchModule as *const c_void,
        );
        if hwnd.is_null() {
            crate::logging::error("search", "CreateWindowExW failed for search settings");
            return;
        }
        // Move onto the cursor monitor first so GetDpiForWindow reports its DPI.
        let work = work_rect_at_cursor();
        SetWindowPos(hwnd, null_mut(), work.left + 40, work.top + 40, 640, 480, SWP_NOZORDER | SWP_NOACTIVATE);
        let dpi = GetDpiForWindow(hwnd).max(96);
        let work_w = (work.right - work.left).max(1) as f32;
        let work_h = (work.bottom - work.top).max(1) as f32;
        // Leave room for the native caption and borders so the whole window
        // fits inside the work area.
        let scale = (dpi as f32 / 96.0)
            .min(work_w / WINDOW_LOGICAL_W as f32)
            .min(((work_h - 48.0).max(360.0)) / WINDOW_LOGICAL_H as f32)
            .clamp(0.5, 3.0);
        let client_w = panel::px(scale, WINDOW_LOGICAL_W);
        let client_h = panel::px(scale, WINDOW_LOGICAL_H);
        let mut rect = RECT { left: 0, top: 0, right: client_w, bottom: client_h };
        AdjustWindowRectEx(&mut rect, style, 0, 0);
        let win_w = rect.right - rect.left;
        let win_h = rect.bottom - rect.top;
        let left = work.left + ((work.right - work.left) - win_w) / 2;
        let top = work.top + ((work.bottom - work.top) - win_h) / 2;
        SetWindowPos(hwnd, null_mut(), left, top, win_w, win_h, SWP_NOZORDER | SWP_NOACTIVATE);

        let state = SettingsState::new(
            hwnd,
            module.settings.clone(),
            module.dark,
            scale,
            client_w,
            client_h,
            module.paths.assets_dir.clone(),
            module.paths.search_file.to_string_lossy().into_owned(),
            module.paths.search_assets_dir.to_string_lossy().into_owned(),
        );
        module.settings_state = Some(Box::new(state));
        module.settings_hwnd = hwnd;
        let created = {
            let Some(state) = module.settings_state.as_mut() else {
                return;
            };
            actions::initialize_state(state, &module.paths);
            create_edits(state)
        };
        if !created {
            crate::logging::error("search", "failed to create search settings input controls");
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        UpdateWindow(hwnd);
        actions::sync_edits(module);
        crate::logging::info("search", "search settings opened");
    }
}

pub fn close_window(module: &mut SearchModule) {
    let hwnd = module.settings_hwnd;
    if !hwnd.is_null() {
        unsafe { DestroyWindow(hwnd) };
    }
}

unsafe fn paint_window(hwnd: HWND, module: *mut SearchModule) {
    let mut paint_struct: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut paint_struct);
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let width = (client.right - client.left).max(1);
    let height = (client.bottom - client.top).max(1);
    if !module.is_null() {
        if let Some(state) = (*module).settings_state.as_mut() {
            // The DC is cheap to create; the full-size bitmap is not. Keep one
            // bitmap across paints and only recreate it when the client size
            // actually changes (WM_SIZE / DPI change).
            if state.buffer_bitmap.is_null()
                || state.buffer_w != width
                || state.buffer_h != height
            {
                if !state.buffer_bitmap.is_null() {
                    DeleteObject(state.buffer_bitmap);
                    state.buffer_bitmap = null_mut();
                }
                state.buffer_bitmap = CreateCompatibleBitmap(hdc, width, height);
                state.buffer_w = width;
                state.buffer_h = height;
            }
            let memory_dc = CreateCompatibleDC(hdc);
            if !memory_dc.is_null() && !state.buffer_bitmap.is_null() {
                // Select our bitmap in, then restore the DC's default bitmap
                // before deleting the DC so the cached one stays deselected.
                let previous = SelectObject(memory_dc, state.buffer_bitmap);
                let mut graphics: *mut GpGraphics = null_mut();
                if GdipCreateFromHDC(memory_dc, &mut graphics) == 0 && !graphics.is_null() {
                    GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
                    GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);
                    GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
                    GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
                    GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
                    paint::paint_settings(graphics, state);
                    GdipDeleteGraphics(graphics);
                }
                BitBlt(hdc, 0, 0, width, height, memory_dc, 0, 0, SRCCOPY);
                SelectObject(memory_dc, previous);
            }
            if !memory_dc.is_null() {
                DeleteDC(memory_dc);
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
    let module = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SearchModule;
    match message {
        WM_APP_ICON_FETCHED => {
            if !module.is_null() {
                actions::on_icon_fetched(&mut *module);
            }
            0
        }
        WM_APP_EDIT_DONE => {
            if !module.is_null() {
                actions::on_edit_done(&mut *module);
            }
            0
        }
        WM_SIZE => {
            if !module.is_null() {
                if let Some(state) = (*module).settings_state.as_mut() {
                    let mut client: RECT = zeroed();
                    GetClientRect(hwnd, &mut client);
                    state.client_w = (client.right - client.left).max(1);
                    state.client_h = (client.bottom - client.top).max(1);
                }
                actions::sync_edits(&mut *module);
                InvalidateRect(hwnd, null_mut(), 0);
            }
            0
        }
        WM_PAINT => {
            paint_window(hwnd, module);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT => {
            if !module.is_null() {
                if let Some(state) = (*module).settings_state.as_ref() {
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
            if !module.is_null() {
                let id = (wparam & 0xFFFF) as usize;
                let notification = ((wparam >> 16) & 0xFFFF) as u16;
                if notification == EN_CHANGE {
                    if let Some(field) = FieldId::from_control_id(id) {
                        actions::on_edit_changed(&mut *module, field);
                    }
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if !module.is_null() {
                let (x, y) = point_from_lparam(lparam);
                actions::on_mouse_move(&mut *module, x, y);
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !module.is_null() {
                let (x, y) = point_from_lparam(lparam);
                actions::on_click(&mut *module, x, y, wparam);
            }
            0
        }
        WM_LBUTTONUP => {
            if !module.is_null() {
                actions::on_mouse_up(&mut *module);
            }
            0
        }
        WM_MOUSEWHEEL => {
            if !module.is_null() {
                let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
                actions::on_wheel(&mut *module, delta);
            }
            0
        }
        WM_KEYDOWN => {
            if !module.is_null() {
                actions::on_key(&mut *module, wparam as u16);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            if !module.is_null() {
                (*module).settings_hwnd = null_mut();
                (*module).settings_state = None;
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
        if key == VK_ESCAPE {
            PostMessageW(owner as HWND, WM_KEYDOWN, VK_ESCAPE as usize, 0);
            return 0;
        }
        if key == VK_RETURN {
            PostMessageW(owner as HWND, WM_APP_EDIT_DONE, 0, 0);
            return 0;
        }
    }
    if message == WM_CHAR && matches!(wparam as u16, 13 | 27) {
        return 0;
    }
    if message == WM_MOUSEWHEEL {
        PostMessageW(owner as HWND, WM_MOUSEWHEEL, wparam, lparam);
        return 0;
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}
