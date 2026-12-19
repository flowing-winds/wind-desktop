#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_icon;
mod desktop;
mod diagnostics;
mod categories;
mod logging;
mod models;
mod motion;
mod search;
mod shell_icons;
mod storage;
mod svg_icons;
mod ui;
mod web_icons;

use std::ffi::c_void;
use std::collections::HashSet;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE, HWND,
    LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, GetMonitorInfoW, InvalidateRect,
    MonitorFromPoint, MonitorFromWindow, ScreenToClient, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, UpdateWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
    PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentThreadId, OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, RegisterHotKey, ReleaseCapture, SetActiveWindow, SetCapture, SetFocus,
    TrackMouseEvent, UnregisterHotKey, TRACKMOUSEEVENT, TME_LEAVE,
    MOD_NOREPEAT, VK_A, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F, VK_F11, VK_LEFT,
    VK_RETURN, VK_RIGHT, VK_UP,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
    OFN_OVERWRITEPROMPT,
};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, HDROP,
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BringWindowToTop, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos,
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    IsIconic, IsWindowVisible,
    LoadCursorW, MessageBoxW, MoveWindow, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, SendMessageW, ShowWindow, TrackPopupMenu, TranslateMessage,
    CS_DBLCLKS,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCAPTION, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICON_BIG, ICON_SMALL, IDC_ARROW,
    MB_ICONERROR,
    MB_OK, MF_SEPARATOR, MF_STRING, MINMAXINFO, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
    SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    TPM_NONOTIFY,
    TPM_RIGHTBUTTON, TPM_RETURNCMD,
    HWND_TOP,
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_DESTROY,
    WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_HOTKEY,
    WM_KEYDOWN,
    WM_NCCALCSIZE, WM_NCHITTEST, WM_SYSKEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NULL, WM_PAINT, WM_RBUTTONUP, WM_SETFONT, WM_SETICON,
    WM_SIZE, WM_TIMER,
    WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
    WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE,
};

type SubclassProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;
type BrowseCallback = unsafe extern "system" fn(HWND, u32, LPARAM, LPARAM) -> i32;

#[repr(C)]
struct BrowseInfoW {
    hwnd_owner: HWND,
    pidl_root: *const c_void,
    display_name: *mut u16,
    title: *const u16,
    flags: u32,
    callback: Option<BrowseCallback>,
    callback_data: LPARAM,
    image: i32,
}

#[repr(C)]
struct ChooseColorW {
    struct_size: u32,
    owner: HWND,
    instance: HWND,
    result: u32,
    custom_colors: *mut u32,
    flags: u32,
    custom_data: LPARAM,
    hook: *mut c_void,
    template_name: *const u16,
}

#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(hwnd: HWND, subclass: SubclassProc, id: usize, data: usize) -> i32;
    fn DefSubclassProc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
}

#[link(name = "shell32")]
extern "system" {
    fn SHBrowseForFolderW(info: *mut BrowseInfoW) -> *mut c_void;
    fn SHGetPathFromIDListW(pidl: *const c_void, path: *mut u16) -> i32;
}

#[link(name = "comdlg32")]
extern "system" {
    fn ChooseColorW(dialog: *mut ChooseColorW) -> i32;
}

// windows-sys 0.59 does not expose AttachThreadInput in either of the obvious
// modules, so bind it from user32 like ChooseColorW above.
#[link(name = "user32")]
extern "system" {
    fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
}

const TIMER_ID: usize = 1;
const PREVIEW_TIMER_ID: usize = 2;
const HOVER_TIMER_ID: usize = 3;
const POINTER_TIMER_ID: usize = 4;
const POINTER_SCROLL_MS: u32 = 30;
const PREVIEW_REDRAW_DELAY_MS: u32 = 32;
// WM_TIMER rounds to the system tick. A 16 ms request can take two
// 15.6 ms ticks (about 32 FPS); the minimum request allows one tick per frame.
// This timer only runs while an interaction is animating.
const HOVER_FRAME_MS: u32 = 10;
const HOTKEY_ID: i32 = 1;
const TRAY_ICON_ID: u32 = 1;
const WINDOW_CLASS: &str = "WindDesktop.Rust.Window";
const WINDOW_TITLE: &str = "Wind Desktop";
// DWMWA_WINDOW_CORNER_PREFERENCE / DWMWCP_DONOTROUND and
// DWMWA_BORDER_COLOR / DWMWA_COLOR_NONE. Declared locally so the launcher does
// not depend on Win11-only constant names exposed by windows-sys.
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_DONOTROUND: i32 = 1;
const DWMWCP_ROUND: i32 = 2;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
// F11 toggles between a monitor-sized surface and a floating window. Both
// modes stay borderless; the windowed size is 96 DPI logical pixels.
const WINDOWED_WIDTH: i32 = 1280;
const WINDOWED_HEIGHT: i32 = 720;
const WINDOWED_MIN_WIDTH: i32 = 720;
const WINDOWED_MIN_HEIGHT: i32 = 480;
// Strip at the top of the windowed surface that behaves like a caption.
const WINDOW_DRAG_BAR: i32 = 28;
// Grip width used for hit-testing the resize edges.
const WINDOW_RESIZE_BORDER: i32 = 6;
const MUTEX_NAME: &str = "Local\\WindDesktop.Rust.SingleInstance";
const TASKBAR_CREATED_MESSAGE: &str = "TaskbarCreated";
const WM_APP: u32 = 0x8000;
const WM_TRAYICON: u32 = WM_APP + 1;
const WM_SHOW_INSTANCE: u32 = WM_APP + 2;
const WM_ACTIVATE_MESSAGE: u32 = 0x0006;
const WM_SYSCOMMAND_MESSAGE: u32 = 0x0112;
const SC_KEYMENU_COMMAND: usize = 0xF100;
const VK_MENU_KEY: u16 = 0x12;
const ID_TRAY_TOGGLE: usize = 1001;
const ID_TRAY_EXIT: usize = 1002;
const ID_SETTINGS: usize = 1003;
const ID_TRAY_RESTART: usize = 1004;
const ID_TRAY_SEARCH_SETTINGS: usize = 1005;
// Passed to the replacement process started from the tray menu. The new
// instance waits for this process to exit before claiming the single-instance
// mutex, so the hand-off never falls back to waking the dying instance.
const RESTART_WAIT_ARG_PREFIX: &str = "--restart-wait-pid=";
const RESTART_WAIT_TIMEOUT_MS: u32 = 10_000;
const ID_MENU_ADD_FILE: usize = 2001;
const ID_MENU_ADD_FOLDER: usize = 2002;
const ID_MENU_ADD_URL: usize = 2003;
const ID_MENU_SEARCH: usize = 2004;
const ID_ITEM_OPEN: usize = 2101;
const ID_ITEM_REVEAL: usize = 2102;
const ID_ITEM_EDIT: usize = 2103;
const ID_ITEM_DELETE: usize = 2104;
const ID_CATEGORY_EDIT: usize = 2202;
const ID_CATEGORY_DESTINATION_BASE: usize = 5001;
const EDIT_CATEGORY_NAME_ID: usize = 3010;
const ID_ICON_SOURCE_BASE: usize = 4001;
const EDIT_PATH_ID: usize = 3001;
const EDIT_NAME_ID: usize = 3002;
const EDIT_ICON_TEXT_ID: usize = 3003;
const SEARCH_EDIT_ID: usize = 3101;
const EN_CHANGE: u16 = 0x0300;
const EM_SETCUEBANNER: u32 = 0x1501;
const EN_KILLFOCUS: u16 = 0x0200;
const ES_AUTOHSCROLL: u32 = 0x0080;
const BIF_RETURNONLYFSDIRS: u32 = 0x0000_0001;
const BIF_NEWDIALOGSTYLE: u32 = 0x0000_0040;
const MB_YES_NO_WARNING_DEFAULT_NO: u32 = 0x0000_0134;
const IDYES: i32 = 6;
const CC_RGBINIT: u32 = 0x0000_0001;
const CC_FULLOPEN: u32 = 0x0000_0002;
const CC_ANYCOLOR: u32 = 0x0000_0100;

struct ComApartment(bool);

impl ComApartment {
    fn init() -> Self {
        let result = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        Self(result >= 0)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowMode {
    Fullscreen,
    Windowed,
}

impl WindowMode {
    fn is_fullscreen(self) -> bool {
        matches!(self, Self::Fullscreen)
    }
}

struct AppState {
    hwnd: HWND,
    monitor_rect: RECT,
    window_mode: WindowMode,
    tray_added: bool,
    hotkey_registered: bool,
    hotkey_id: i32,
    taskbar_created_message: u32,
    app_data: storage::AppData,
    ui: ui::LauncherUi,
    back_buffer: Option<BackBuffer>,
    scene_buffer: Option<BackBuffer>,
    scene_dirty: bool,
    hover_timer_running: bool,
    dialog_controls: Option<AddDialogControls>,
    category_controls: Option<CategoryDialogControls>,
    search_controls: Option<SearchControls>,
    search: Box<search::SearchModule>,
}

struct BackBuffer {
    hdc: *mut std::ffi::c_void,
    bitmap: *mut std::ffi::c_void,
    previous: *mut std::ffi::c_void,
    width: i32,
    height: i32,
}

impl BackBuffer {
    unsafe fn ensure(target: *mut std::ffi::c_void, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let hdc = CreateCompatibleDC(target);
        if hdc.is_null() {
            return None;
        }
        let bitmap = CreateCompatibleBitmap(target, width, height);
        if bitmap.is_null() {
            DeleteDC(hdc);
            return None;
        }
        let previous = SelectObject(hdc, bitmap);
        Some(Self { hdc, bitmap, previous, width, height })
    }

    fn matches(&self, width: i32, height: i32) -> bool {
        self.width == width && self.height == height
    }
}

impl Drop for BackBuffer {
    fn drop(&mut self) {
        unsafe {
            if !self.hdc.is_null() {
                if !self.previous.is_null() {
                    SelectObject(self.hdc, self.previous);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap);
                }
                DeleteDC(self.hdc);
            }
        }
    }
}

struct AddDialogControls {
    path: HWND,
    name: HWND,
    icon_text: HWND,
    font: *mut c_void,
    brush: *mut c_void,
}

impl AddDialogControls {
    unsafe fn create(parent: HWND, dpi: u32) -> Option<Self> {
        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            return None;
        }
        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(
            -scale_px(15, dpi),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            face.as_ptr(),
        );
        let brush = CreateSolidBrush(0x00FC_FAF8);
        if font.is_null() || brush.is_null() {
            if !font.is_null() {
                DeleteObject(font);
            }
            if !brush.is_null() {
                DeleteObject(brush);
            }
            return None;
        }

        let path = create_dialog_edit(parent, instance, EDIT_PATH_ID, font, false);
        let name = create_dialog_edit(parent, instance, EDIT_NAME_ID, font, false);
        let icon_text = create_dialog_edit(parent, instance, EDIT_ICON_TEXT_ID, font, true);
        if path.is_null() || name.is_null() || icon_text.is_null() {
            if !path.is_null() { DestroyWindow(path); }
            if !name.is_null() { DestroyWindow(name); }
            if !icon_text.is_null() { DestroyWindow(icon_text); }
            DeleteObject(font);
            DeleteObject(brush);
            return None;
        }

        for (index, edit) in [path, name, icon_text].iter().enumerate() {
            SetWindowSubclass(*edit, edit_subclass_proc, index + 1, parent as usize);
        }
        Some(Self { path, name, icon_text, font, brush })
    }

    unsafe fn position(&self, rects: ui::AddDialogEditRects) {
        let inset_x = (12.0 * rects.scale).round() as i32;
        let inset_y = (10.0 * rects.scale).round() as i32;
        position_edit(self.path, rects.path, inset_x, inset_y);
        position_edit(self.name, rects.name, inset_x, inset_y);
        position_edit(self.icon_text, rects.icon_text, inset_x, inset_y);
    }
}

impl Drop for AddDialogControls {
    fn drop(&mut self) {
        unsafe {
            if !self.path.is_null() { DestroyWindow(self.path); }
            if !self.name.is_null() { DestroyWindow(self.name); }
            if !self.icon_text.is_null() { DestroyWindow(self.icon_text); }
            if !self.font.is_null() { DeleteObject(self.font); }
            if !self.brush.is_null() { DeleteObject(self.brush); }
        }
    }
}

struct CategoryDialogControls {
    name: HWND,
    font: *mut c_void,
    brush: *mut c_void,
    font_dpi: u32,
}

impl CategoryDialogControls {
    unsafe fn create(parent: HWND, dpi: u32) -> Option<Self> {
        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(-scale_px(15, dpi), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let brush = CreateSolidBrush(0x00FC_FAF8);
        let name = if font.is_null() || brush.is_null() { null_mut() } else {
            create_dialog_edit(parent, GetModuleHandleW(null()), EDIT_CATEGORY_NAME_ID, font, false)
        };
        if name.is_null() {
            if !font.is_null() { DeleteObject(font); }
            if !brush.is_null() { DeleteObject(brush); }
            return None;
        }
        // A Unicode scalar may occupy two UTF-16 code units; validate scalars on save.
        SendMessageW(name, 0x00C5, categories::MAX_LABEL_LENGTH * 2, 0); // EM_SETLIMITTEXT
        SetWindowSubclass(name, edit_subclass_proc, 1, parent as usize);
        Some(Self { name, font, brush, font_dpi: dpi })
    }

    unsafe fn position(&mut self, layout: &ui::CategoryDialogLayout) {
        let dpi = (layout.scale * 96.0).round().max(1.0) as u32;
        if dpi != self.font_dpi {
            let face = wide("Microsoft YaHei UI");
            let font = CreateFontW(-scale_px(15, dpi), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
            if !font.is_null() {
                SendMessageW(self.name, WM_SETFONT, font as usize, 1);
                DeleteObject(self.font);
                self.font = font;
                self.font_dpi = dpi;
            }
        }
        position_edit(self.name, layout.name, (12.0 * layout.scale).round() as i32,
            (10.0 * layout.scale).round() as i32);
    }
}

impl Drop for CategoryDialogControls {
    fn drop(&mut self) {
        unsafe {
            let name = self.name;
            self.name = null_mut();
            DestroyWindow(name);
            DeleteObject(self.font);
            DeleteObject(self.brush);
        }
    }
}

unsafe fn create_dialog_edit(
    parent: HWND,
    instance: *mut c_void,
    id: usize,
    font: *mut c_void,
    centered: bool,
) -> HWND {
    let class = wide("EDIT");
    let empty = wide("");
    let mut style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | ES_AUTOHSCROLL;
    if centered {
        style |= 0x0001;
    }
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        empty.as_ptr(),
        style,
        0,
        0,
        10,
        10,
        parent,
        id as *mut c_void,
        instance,
        null_mut(),
    );
    if !hwnd.is_null() {
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
    }
    hwnd
}

unsafe fn position_edit(hwnd: HWND, rect: RECT, inset_x: i32, inset_y: i32) {
    let left = rect.left + inset_x;
    let top = rect.top + inset_y;
    let width = (rect.right - rect.left - inset_x * 2).max(1);
    let height = (rect.bottom - rect.top - inset_y * 2).max(1);
    MoveWindow(hwnd, left, top, width, height, 1);
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    if message == WM_KEYDOWN {
        let key = wparam as u16;
        if key == VK_ESCAPE || key == VK_RETURN {
            PostMessageW(parent as HWND, WM_KEYDOWN, wparam, 0);
            return 0;
        }
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}


struct SearchControls {
    edit: HWND,
    font: *mut c_void,
    brush: *mut c_void,
    font_px: i32,
    bg: u32,
    fg: u32,
}

impl SearchControls {
    unsafe fn create(parent: HWND, scale: f32, dark: bool) -> Option<Self> {
        let font_px = (17.0 * scale).round().max(1.0) as i32;
        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(-font_px, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let (bg, fg) = if dark {
            (0x0040_2E25, 0x00FF_F2EE)
        } else {
            (0x00F9_F5F1, 0x002A_170F)
        };
        let brush = CreateSolidBrush(bg);
        if font.is_null() || brush.is_null() {
            if !font.is_null() { DeleteObject(font); }
            if !brush.is_null() { DeleteObject(brush); }
            return None;
        }
        let edit = create_dialog_edit(parent, GetModuleHandleW(null()), SEARCH_EDIT_ID, font, false);
        if edit.is_null() {
            DeleteObject(font);
            DeleteObject(brush);
            return None;
        }
        SendMessageW(edit, 0x00C5, 256, 0); // EM_SETLIMITTEXT
        let cue = wide("搜索名称、路径或分组…");
        SendMessageW(edit, EM_SETCUEBANNER, 1, cue.as_ptr() as LPARAM);
        SetWindowSubclass(edit, search_edit_subclass_proc, 1, parent as usize);
        Some(Self { edit, font, brush, font_px, bg, fg })
    }

    unsafe fn position(&mut self, layout: &ui::SearchLayout) {
        let font_px = (17.0 * layout.scale).round().max(1.0) as i32;
        if font_px != self.font_px {
            let face = wide("Microsoft YaHei UI");
            let font = CreateFontW(-font_px, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
            if !font.is_null() {
                SendMessageW(self.edit, WM_SETFONT, font as usize, 1);
                DeleteObject(self.font);
                self.font = font;
                self.font_px = font_px;
            }
        }
        let rect = layout.edit;
        MoveWindow(self.edit, rect.left, rect.top, (rect.right - rect.left).max(1),
            (rect.bottom - rect.top).max(1), 1);
    }
}

impl Drop for SearchControls {
    fn drop(&mut self) {
        unsafe {
            let edit = self.edit;
            self.edit = null_mut();
            if !edit.is_null() { DestroyWindow(edit); }
            if !self.font.is_null() { DeleteObject(self.font); }
            if !self.brush.is_null() { DeleteObject(self.brush); }
        }
    }
}

unsafe extern "system" fn search_edit_subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    if message == WM_KEYDOWN {
        let key = wparam as u16;
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        if key == VK_ESCAPE || key == VK_RETURN || key == VK_UP || key == VK_DOWN || (ctrl && key == VK_F) {
            PostMessageW(parent as HWND, WM_KEYDOWN, wparam, 0);
            return 0;
        }
    }
    if message == WM_CHAR && matches!(wparam as u16, 13 | 27) {
        return 0;
    }
    if message == WM_MOUSEWHEEL {
        PostMessageW(parent as HWND, WM_MOUSEWHEEL, wparam, lparam);
        return 0;
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

fn scale_px(value: i32, dpi: u32) -> i32 {
    (value as f64 * dpi as f64 / 96.0).round() as i32
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Screen rectangle of the monitor under the pointer. The launcher is a
/// borderless surface covering a whole monitor, so it follows the active
/// monitor instead of staying on the one it was created on.
fn monitor_rect_at_cursor() -> RECT {
    unsafe {
        let mut point: POINT = zeroed();
        if GetCursorPos(&mut point) != 0 {
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) != 0 {
                return info.rcMonitor;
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

unsafe fn apply_monitor_rect(hwnd: HWND, rect: RECT) {
    let width = (rect.right - rect.left).max(1);
    let height = (rect.bottom - rect.top).max(1);
    SetWindowPos(
        hwnd,
        null_mut(),
        rect.left,
        rect.top,
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

fn monitor_info_at(hwnd: HWND) -> Option<MONITORINFO> {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            Some(info)
        } else {
            None
        }
    }
}

fn monitor_rect_of_window(hwnd: HWND) -> RECT {
    monitor_info_at(hwnd)
        .map(|info| info.rcMonitor)
        .unwrap_or_else(|| monitor_rect_at_cursor())
}

fn work_rect_of_window(hwnd: HWND) -> RECT {
    monitor_info_at(hwnd)
        .map(|info| info.rcWork)
        .unwrap_or_else(|| monitor_rect_at_cursor())
}

/// Centre the floating window inside the monitor work area. `WINDOWED_*` are
/// 96 DPI logical pixels, so the window keeps the same visual size on scaled
/// displays instead of shrinking.
fn windowed_rect(work: RECT, dpi: u32) -> RECT {
    let work_width = (work.right - work.left).max(1);
    let work_height = (work.bottom - work.top).max(1);
    let width = scale_px(WINDOWED_WIDTH, dpi).min(work_width);
    let height = scale_px(WINDOWED_HEIGHT, dpi).min(work_height);
    let left = work.left + (work_width - width) / 2;
    let top = work.top + (work_height - height) / 2;
    RECT { left, top, right: left + width, bottom: top + height }
}

/// A monitor-sized surface must stay square; the floating window looks better
/// with the Windows 11 system corners.
fn set_window_corners(hwnd: HWND, mode: WindowMode) {
    let preference = if mode.is_fullscreen() { DWMWCP_DONOTROUND } else { DWMWCP_ROUND };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
    }
}

unsafe fn toggle_window_mode(hwnd: HWND) {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if state.is_null() {
        return;
    }

    cancel_pointer_window(state);
    (*state).ui.settings_pointer_up();
    if GetCapture() == hwnd {
        ReleaseCapture();
    }

    let next = if (*state).window_mode.is_fullscreen() {
        WindowMode::Windowed
    } else {
        WindowMode::Fullscreen
    };

    let monitor = monitor_rect_of_window(hwnd);
    (*state).monitor_rect = monitor;
    let rect = if next.is_fullscreen() {
        monitor
    } else {
        windowed_rect(work_rect_of_window(hwnd), (*state).ui.dpi())
    };

    (*state).window_mode = next;
    set_window_corners(hwnd, next);
    apply_monitor_rect(hwnd, rect);
    (*state).ui.reset_hover();
    (*state).ui.hide_sidebar();
    (*state).scene_dirty = true;
    invalidate_window(hwnd);
}

/// Push the current pointer position through the hit tables right after the
/// window appears. Windows only sends WM_MOUSEMOVE when the pointer actually
/// moves, so a freshly shown window would otherwise keep stale hover state and
/// ignore the sidebar hot zone until the user jiggles the mouse.
unsafe fn sync_pointer_hover(hwnd: HWND) {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if state.is_null() {
        return;
    }
    if (*state).ui.settings_active()
        || (*state).ui.category_dialog_active()
        || (*state).ui.modal_active()
        || (*state).ui.pointer_active()
    {
        return;
    }
    let mut point: POINT = zeroed();
    if GetCursorPos(&mut point) == 0 || ScreenToClient(hwnd, &mut point) == 0 {
        return;
    }
    (*state).ui.mouse_move(point.x, point.y);
    schedule_hover_frame(state);
}

/// Activate the window before doing synchronous painting. A global hotkey is
/// delivered to this window, so try the documented foreground API first; only
/// attach input queues as a fallback if Windows rejects that request.
pub(crate) unsafe fn bring_to_foreground(hwnd: HWND) {
    // Do this on every show. Immediately after SW_HIDE, Windows can briefly
    // report the hidden launcher as the foreground window; a conditional call
    // would then skip activation on every other wake-up.
    SetWindowPos(
        hwnd, HWND_TOP, 0, 0, 0, 0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
    );

    let foreground = GetForegroundWindow();
    let foreground_thread = if foreground.is_null() {
        0
    } else {
        GetWindowThreadProcessId(foreground, null_mut())
    };
    let current_thread = GetCurrentThreadId();
    let attached = foreground_thread != 0
        && foreground_thread != current_thread
        && AttachThreadInput(current_thread, foreground_thread, 1) != 0;

    BringWindowToTop(hwnd);
    SetForegroundWindow(hwnd);
    // With the queues attached this also works when the foreground lock would
    // otherwise reject the activation.
    SetActiveWindow(hwnd);
    SetFocus(hwnd);

    if attached {
        AttachThreadInput(current_thread, foreground_thread, 0);
    }

    // Retry after detaching so the launcher keeps focus on its own queue.
    SetForegroundWindow(hwnd);
    if GetForegroundWindow() == hwnd {
        SetActiveWindow(hwnd);
        SetFocus(hwnd);
    }
}

unsafe fn show_window(hwnd: HWND) {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if !state.is_null() {
        (*state).ui.prepare_add_dialog_icon(&(*state).app_data);
        if (*state).window_mode.is_fullscreen() {
            let rect = monitor_rect_at_cursor();
            (*state).monitor_rect = rect;
            apply_monitor_rect(hwnd, rect);
        } else if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_null() {
            // The floating window lost its monitor; bring it back on the one
            // under the pointer instead of leaving it off-screen.
            let rect = monitor_rect_at_cursor();
            (*state).monitor_rect = rect;
            apply_monitor_rect(hwnd, windowed_rect(rect, (*state).ui.dpi()));
        }
    }
    // Mark the whole client area dirty and paint synchronously: the card hit
    // table and grid bounds are rebuilt inside paint, and a mouse message that
    // arrives before the first paint would be matched against stale data.
    InvalidateRect(hwnd, null(), 0);
    // Activate immediately after showing, before UpdateWindow can spend time
    // rebuilding the scene and consume the foreground opportunity from Alt+Q.
    ShowWindow(hwnd, SW_SHOWNORMAL);
    bring_to_foreground(hwnd);
    UpdateWindow(hwnd);
    sync_pointer_hover(hwnd);
}

unsafe fn hide_window(hwnd: HWND) {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if !state.is_null() {
        if (*state).ui.search_active() {
            close_search_window(state);
        }
        cancel_pointer_window(state);
        (*state).ui.settings_pointer_up();
        if GetCapture() == hwnd { ReleaseCapture(); }
        (*state).back_buffer = None;
        (*state).scene_buffer = None;
        (*state).scene_dirty = true;
        KillTimer(hwnd, HOVER_TIMER_ID);
        KillTimer(hwnd, PREVIEW_TIMER_ID);
        (*state).hover_timer_running = false;
        // Keep the icon and background caches; only the frame buffers and the
        // interaction state are dropped while the window is hidden.
        (*state).ui.reset_interaction();
    }
    ShowWindow(hwnd, SW_HIDE);
}

/// True when the window already lives on the monitor under the pointer. A
/// launcher left visible on another monitor still reports `IsWindowVisible`,
/// which made the hotkey look dead: the first press hid it and the second one
/// finally showed it on the current screen.
unsafe fn window_on_cursor_monitor(hwnd: HWND) -> bool {
    let mut point: POINT = zeroed();
    if GetCursorPos(&mut point) == 0 {
        return false;
    }
    let cursor_monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    let window_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    !cursor_monitor.is_null() && cursor_monitor == window_monitor
}

unsafe fn toggle_window(hwnd: HWND) {
    if IsWindowVisible(hwnd) != 0 {
        hide_window(hwnd);
    } else {
        show_window(hwnd);
    }
}

/// Hotkey variant of the toggle. A launcher that is still flagged visible but
/// minimised (Win+D), covered by another app, or parked on a monitor the user
/// already left used to swallow the press: it only hid, so a second press was
/// needed to bring it back. Such a press now surfaces it instead.
unsafe fn toggle_window_from_hotkey(hwnd: HWND) {
    if IsWindowVisible(hwnd) == 0 {
        show_window(hwnd);
        return;
    }
    let in_front = GetForegroundWindow() == hwnd && IsIconic(hwnd) == 0;
    if in_front && window_on_cursor_monitor(hwnd) {
        hide_window(hwnd);
    } else {
        show_window(hwnd);
    }
}

unsafe fn add_tray_icon(hwnd: HWND) -> bool {
    let icon = app_icon::small();
    if icon.is_null() {
        return false;
    }

    let mut data: NOTIFYICONDATAW = zeroed();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ICON_ID;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAYICON;
    data.hIcon = icon;

    let title = wide(WINDOW_TITLE);
    let tip_len = title.len().min(data.szTip.len());
    data.szTip[..tip_len].copy_from_slice(&title[..tip_len]);

    Shell_NotifyIconW(NIM_ADD, &mut data) != 0
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut data: NOTIFYICONDATAW = zeroed();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ICON_ID;
    Shell_NotifyIconW(NIM_DELETE, &mut data);
}

unsafe fn show_tray_menu(state: *mut AppState) {
    let hwnd = (*state).hwnd;
    let mut cursor: POINT = zeroed();
    if GetCursorPos(&mut cursor) == 0 {
        return;
    }

    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    let toggle_label = wide(if IsWindowVisible(hwnd) != 0 {
        "隐藏 Wind Desktop"
    } else {
        "显示 Wind Desktop"
    });
    let exit_label = wide("退出");

    AppendMenuW(menu, MF_STRING, ID_TRAY_TOGGLE, toggle_label.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_SETTINGS, wide("设置").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_TRAY_SEARCH_SETTINGS, wide("搜索面板设置…").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, ID_TRAY_RESTART, wide("重启").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_TRAY_EXIT, exit_label.as_ptr());

    SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        cursor.x,
        cursor.y,
        0,
        hwnd,
        null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match command as usize {
        ID_TRAY_TOGGLE => toggle_window(hwnd),
        ID_SETTINGS => open_settings_window(state),
        ID_TRAY_SEARCH_SETTINGS => (*state).search.open_settings(),
        ID_TRAY_RESTART => request_restart(state),
        ID_TRAY_EXIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

/// Starts a fresh instance of the current executable, telling it to wait for
/// this process to exit before taking over the single-instance mutex. Only
/// once the replacement is running do we tear down the current window.
unsafe fn request_restart(state: *mut AppState) {
    let hwnd = (*state).hwnd;
    match spawn_restart_instance() {
        Ok(()) => {
            logging::info("app", "restarting from tray menu");
            DestroyWindow(hwnd);
        }
        Err(error) => {
            logging::error("restart", &format!("重启失败：{error}"));
            show_error(hwnd, "重启失败", &format!("无法启动新的 Wind Desktop 实例。\n\n{error}"));
        }
    }
}

fn spawn_restart_instance() -> Result<(), String> {
    let executable =
        std::env::current_exe().map_err(|error| format!("无法获取程序路径：{error}"))?;
    let wait_arg = format!("{RESTART_WAIT_ARG_PREFIX}{}", std::process::id());
    std::process::Command::new(executable)
        .arg(wait_arg)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法启动新进程：{error}"))
}

fn parse_restart_wait_pid<I: IntoIterator<Item = String>>(args: I) -> Option<u32> {
    args.into_iter().find_map(|arg| {
        arg.strip_prefix(RESTART_WAIT_ARG_PREFIX)?
            .parse::<u32>()
            .ok()
    })
}

/// Blocks until the given process exits. Returns `false` when the wait timed
/// out; a process that is already gone counts as exited.
fn wait_for_process_exit(pid: u32, timeout_ms: u32) -> bool {
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return true;
        }
        let result = WaitForSingleObject(process, timeout_ms);
        CloseHandle(process);
        result == WAIT_OBJECT_0
    }
}

unsafe fn activate_existing_instance(class_name: &[u16]) {
    for _ in 0..20 {
        let hwnd = FindWindowW(class_name.as_ptr(), null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, WM_SHOW_INSTANCE, 0, 0);
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

unsafe fn dialog_client_rect(hwnd: HWND) -> RECT {
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    client
}

unsafe fn invalidate_window(hwnd: HWND) {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if !state.is_null() && !(*state).ui.modal_active() {
        (*state).scene_dirty = true;
    }
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn invalidate_dialog_preview(state: *mut AppState) {
    let hwnd = (*state).hwnd;
    if let Some(rect) = (*state).ui.add_dialog_preview_rect(dialog_client_rect(hwnd)) {
        InvalidateRect(hwnd, &rect, 0);
    }
}

unsafe fn invalidate_sidebar(state: *mut AppState) {
    let rect = (*state).ui.sidebar_paint_rect(dialog_client_rect((*state).hwnd));
    InvalidateRect((*state).hwnd, &rect, 0);
}

unsafe fn invalidate_canvas(state: *mut AppState) {
    if let Some(rect) = (*state).ui.canvas_rect() {
        InvalidateRect((*state).hwnd, &rect, 0);
    }
}

unsafe fn invalidate_group_switch(state: *mut AppState) {
    // Group changes do not alter wallpaper or clock. Keep the scene cache and
    // refresh only the moving content and the selected rail button.
    if let Some(rect) = (*state).ui.canvas_rect() { InvalidateRect((*state).hwnd, &rect, 0); }
    else { InvalidateRect((*state).hwnd, null(), 0); }
    invalidate_sidebar(state);
    schedule_hover_frame(state);
}

unsafe fn cancel_pointer_window(state: *mut AppState) {
    KillTimer((*state).hwnd, POINTER_TIMER_ID);
    if (*state).ui.cancel_pointer() {
        if GetCapture() == (*state).hwnd { ReleaseCapture(); }
        invalidate_window((*state).hwnd);
        schedule_hover_frame(state);
    }
}

unsafe fn save_desktop_placement(state: *mut AppState, placements: &[desktop::Placement]) {
    let previous = (*state).app_data.library.clone();
    desktop::save_positions(&mut (*state).app_data.library, placements);
    if let Err(error) = (*state).app_data.save_library() {
        (*state).app_data.library = previous;
        (*state).ui.restore_positions(&(*state).app_data.library);
        show_error((*state).hwnd, "移动失败", &format!("无法保存图标位置：{error}"));
    }
}

unsafe fn save_category_transfer(state: *mut AppState, source: &str, target: &str, ids: &[String]) {
    let columns = (*state).ui.columns();
    match (*state).app_data.transfer_items(source, target, ids, columns) {
        Ok(moved) => {
            for id in &moved { (*state).ui.remove_item(id); }
            (*state).ui.restore_positions(&(*state).app_data.library);
        }
        Err(error) => show_error((*state).hwnd, "移动失败", &format!("无法移动项目到分组：{error}")),
    }
}

struct DroppedFiles(HDROP);

impl Drop for DroppedFiles {
    fn drop(&mut self) { unsafe { DragFinish(self.0); } }
}

unsafe fn import_dropped_files(state: *mut AppState, drop: HDROP) {
    let files = DroppedFiles(drop);
    if state.is_null() || (*state).ui.modal_active() { return; }
    cancel_pointer_window(state);
    let mut point: POINT = zeroed();
    if DragQueryPoint(files.0, &mut point) == 0 { return; }
    let target = (*state).ui.drop_position(point.x, point.y);
    let category = (*state).ui.current_category().to_string();
    let columns = (*state).ui.columns();
    let mut existing: HashSet<String> = (*state).app_data.library.items.iter()
        .filter(|item| item.category == category)
        .map(|item| item.path.to_lowercase()).collect();
    let count = DragQueryFileW(files.0, u32::MAX, null_mut(), 0);
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for index in 0..count {
        let length = DragQueryFileW(files.0, index, null_mut(), 0);
        if length == 0 { continue; }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = DragQueryFileW(files.0, index, buffer.as_mut_ptr(), buffer.len() as u32);
        if copied == 0 { continue; }
        let path = String::from_utf16_lossy(&buffer[..copied as usize]);
        let Ok(metadata) = Path::new(&path).metadata() else { skipped.push(path); continue; };
        if !metadata.is_dir() && !metadata.is_file() { skipped.push(path); continue; }
        if !existing.insert(path.to_lowercase()) { continue; }
        let kind = if metadata.is_dir() { ui::AddItemKind::Folder } else { ui::AddItemKind::File };
        let name = inferred_name(&path, kind);
        items.push(models::Item {
            id: new_item_id(), name: if name.is_empty() { path.clone() } else { name },
            path, kind: kind.kind_str().to_string(), category: category.clone(),
            ..models::Item::default()
        });
    }
    if !items.is_empty() {
        let previous = (*state).app_data.library.clone();
        let ids = desktop::insert_items(&mut (*state).app_data.library, &category, items, target, columns);
        if let Err(error) = (*state).app_data.save_library() {
            (*state).app_data.library = previous;
            show_error((*state).hwnd, "添加失败", &format!("无法保存拖入的项目：{error}"));
        } else { (*state).ui.select_ids(&ids); }
        invalidate_window((*state).hwnd);
    }
    if !skipped.is_empty() {
        show_error((*state).hwnd, "部分项目未添加", &format!(
            "以下文件或文件夹无法访问：\n{}", skipped.join("\n")));
    }
}

unsafe fn schedule_hover_frame(state: *mut AppState) {
    for rect in (*state).ui.hover_dirty_rects() {
        InvalidateRect((*state).hwnd, &rect, 0);
    }
    if let Some(rect) = (*state).ui.sidebar_dirty_rect(dialog_client_rect((*state).hwnd)) {
        InvalidateRect((*state).hwnd, &rect, 0);
    }
    sync_interaction_timer(state);
}

unsafe fn sync_interaction_timer(state: *mut AppState) {
    if IsWindowVisible((*state).hwnd) != 0 && !(*state).ui.modal_active()
        && (*state).ui.interaction_animation_active() {
        if !(*state).hover_timer_running {
            (*state).hover_timer_running = SetTimer((*state).hwnd, HOVER_TIMER_ID, HOVER_FRAME_MS, None) != 0;
        }
    } else if (*state).hover_timer_running {
        KillTimer((*state).hwnd, HOVER_TIMER_ID);
        (*state).hover_timer_running = false;
    }
}

unsafe fn sync_dialog_control_positions(state: *mut AppState) {
    if state.is_null() {
        return;
    }
    let client = dialog_client_rect((*state).hwnd);
    if let (Some(controls), Some(layout)) = ((*state).category_controls.as_mut(),
        (*state).ui.category_dialog_layout(client)) { controls.position(&layout); }
    if let (Some(controls), Some(rects)) = (
        (*state).dialog_controls.as_ref(),
        (*state).ui.add_dialog_edit_rects(client),
    ) {
        controls.position(rects);
    }
}

unsafe fn sync_search_control_position(state: *mut AppState) {
    if state.is_null() || !(*state).ui.search_active() {
        return;
    }
    if let Some(controls) = (*state).search_controls.as_mut() {
        let layout = (*state).ui.search_layout(dialog_client_rect((*state).hwnd));
        controls.position(&layout);
    }
}

unsafe fn open_search_window(state: *mut AppState) {
    if state.is_null() || ((*state).ui.modal_active() && !(*state).ui.search_active()) {
        return;
    }
    if (*state).ui.search_active() {
        close_search_window(state);
        return;
    }
    let hwnd = (*state).hwnd;
    cancel_pointer_window(state);
    KillTimer(hwnd, PREVIEW_TIMER_ID);
    KillTimer(hwnd, HOVER_TIMER_ID);
    (*state).hover_timer_running = false;
    (*state).scene_dirty = true;
    let client = dialog_client_rect(hwnd);
    let dark = (*state).app_data.settings.theme.mode == "dark";
    (*state).ui.open_search();
    let layout = (*state).ui.search_layout(client);
    let Some(controls) = SearchControls::create(hwnd, layout.scale, dark) else {
        (*state).ui.close_search();
        show_error(hwnd, "无法打开搜索", "创建输入控件失败。");
        invalidate_window(hwnd);
        return;
    };
    (*state).search_controls = Some(controls);
    sync_search_control_position(state);
    if let Some(controls) = (*state).search_controls.as_ref() {
        SetFocus(controls.edit);
    }
    invalidate_window(hwnd);
}

unsafe fn close_search_window(state: *mut AppState) {
    if state.is_null() {
        return;
    }
    let hwnd = (*state).hwnd;
    let controls = (*state).search_controls.take();
    (*state).ui.close_search();
    drop(controls);
    (*state).scene_dirty = true;
    SetFocus(hwnd);
    invalidate_window(hwnd);
}

unsafe fn open_item_dialog_window(
    state: *mut AppState,
    kind: ui::AddItemKind,
    editing_item: Option<models::Item>,
) {
    if state.is_null() {
        return;
    }
    cancel_pointer_window(state);
    KillTimer((*state).hwnd, PREVIEW_TIMER_ID);
    KillTimer((*state).hwnd, HOVER_TIMER_ID);
    (*state).hover_timer_running = false;
    (*state).scene_dirty = true;
    drop((*state).dialog_controls.take());
    let dpi = (*state).ui.dpi();
    let Some(controls) = AddDialogControls::create((*state).hwnd, dpi) else {
        show_error(
            (*state).hwnd,
            if editing_item.is_some() { "无法打开编辑窗口" } else { "无法打开添加窗口" },
            "创建输入控件失败。",
        );
        return;
    };
    if let Some(item) = editing_item.as_ref() {
        (*state).ui.open_edit_dialog(item);
    } else {
        (*state).ui.open_add_dialog(kind);
    }
    SetWindowTextW(controls.path, wide(editing_item.as_ref().map(|item| item.path.as_str()).unwrap_or("")).as_ptr());
    SetWindowTextW(controls.name, wide(editing_item.as_ref().map(|item| item.name.as_str()).unwrap_or("")).as_ptr());
    SetWindowTextW(
        controls.icon_text,
        wide(editing_item.as_ref().and_then(|item| item.icon_text.as_deref()).unwrap_or("")).as_ptr(),
    );
    (*state).dialog_controls = Some(controls);
    sync_dialog_texts(state);
    sync_dialog_control_positions(state);
    (*state).ui.prepare_add_dialog_icon(&(*state).app_data);
    if let Some(controls) = (*state).dialog_controls.as_ref() {
        SetFocus(controls.path);
    }
    invalidate_window((*state).hwnd);
}

unsafe fn open_add_dialog_window(state: *mut AppState, kind: ui::AddItemKind) {
    open_item_dialog_window(state, kind, None);
}

unsafe fn open_edit_dialog_window(state: *mut AppState, item: &models::Item) {
    open_item_dialog_window(state, ui::AddItemKind::from_item(item), Some(item.clone()));
}

unsafe fn close_add_dialog_window(state: *mut AppState) {
    if state.is_null() {
        return;
    }
    let controls = (*state).dialog_controls.take();
    KillTimer((*state).hwnd, PREVIEW_TIMER_ID);
    (*state).ui.close_add_dialog();
    drop(controls);
    SetFocus((*state).hwnd);
    invalidate_window((*state).hwnd);
}

unsafe fn open_category_dialog_window(state: *mut AppState, mode: ui::CategoryDialogMode) {
    if state.is_null() || (*state).ui.modal_active() { return; }
    if matches!(&mode, ui::CategoryDialogMode::Delete(id) if id == "General") { return; }
    cancel_pointer_window(state);
    KillTimer((*state).hwnd, HOVER_TIMER_ID);
    (*state).hover_timer_running = false;
    (*state).scene_dirty = true;
    let deleting = matches!(&mode, ui::CategoryDialogMode::Delete(_));
    let controls = if deleting { None } else {
        let Some(controls) = CategoryDialogControls::create((*state).hwnd, (*state).ui.dpi()) else {
            show_error((*state).hwnd, "无法打开分组窗口", "创建输入控件失败。");
            return;
        };
        Some(controls)
    };
    (*state).ui.open_category_dialog(mode, &(*state).app_data.library);
    if let Some(controls) = controls.as_ref() {
        if let Some(data) = (*state).ui.category_dialog_data() {
            SetWindowTextW(controls.name, wide(&data.label).as_ptr());
        }
    }
    (*state).category_controls = controls;
    sync_dialog_control_positions(state);
    if let Some(controls) = (*state).category_controls.as_ref() {
        SetFocus(controls.name);
        SendMessageW(controls.name, 0x00B1, 0, -1); // EM_SETSEL
    } else { SetFocus((*state).hwnd); }
    invalidate_window((*state).hwnd);
}

unsafe fn close_category_dialog_window(state: *mut AppState) {
    (*state).ui.close_category_dialog();
    drop((*state).category_controls.take());
    SetFocus((*state).hwnd);
    invalidate_window((*state).hwnd);
}

unsafe fn save_category_dialog(state: *mut AppState) {
    if let Some(controls) = (*state).category_controls.as_ref() {
        (*state).ui.update_category_name(control_text(controls.name));
    }
    let Some(data) = (*state).ui.category_dialog_data() else { return; };
    let previous = (*state).app_data.library.clone();
    let columns = (*state).ui.columns();
    let mut next_category = (*state).ui.current_category().to_string();
    let result = match &data.mode {
        ui::CategoryDialogMode::Create => {
            next_category = new_item_id().replacen("item-", "category-", 1);
            categories::save_category(&mut (*state).app_data.library, &next_category, &data.label, &data.icon, false)
        }
        ui::CategoryDialogMode::Edit(id) =>
            categories::save_category(&mut (*state).app_data.library, id, &data.label, &data.icon, true),
        ui::CategoryDialogMode::Delete(id) => {
            if next_category == *id { next_category = data.target_id.clone(); }
            categories::delete_category(&mut (*state).app_data.library, id, &data.target_id, columns).map(|_| ())
        }
    };
    let result = result.and_then(|_| (*state).app_data.save_library());
    if let Err(error) = result {
        (*state).app_data.library = previous;
        (*state).ui.set_category_dialog_error(error);
        invalidate_window((*state).hwnd);
        return;
    }
    (*state).ui.select_category(&next_category);
    (*state).ui.reveal_category(&next_category, &(*state).app_data.library);
    (*state).ui.restore_positions(&(*state).app_data.library);
    close_category_dialog_window(state);
}

unsafe fn choose_category_destination(state: *mut AppState, anchor: RECT) {
    let Some(data) = (*state).ui.category_dialog_data() else { return; };
    let ui::CategoryDialogMode::Delete(source) = data.mode else { return; };
    let destinations: Vec<_> = (*state).app_data.library.categories.iter()
        .filter(|category| category.id != source).cloned().collect();
    let menu = CreatePopupMenu();
    if menu.is_null() { return; }
    for (index, category) in destinations.iter().enumerate() {
        let flags = MF_STRING | if category.id == data.target_id { 0x0008 } else { 0 }; // MF_CHECKED
        AppendMenuW(menu, flags, ID_CATEGORY_DESTINATION_BASE + index,
            wide(&category.label.replace('&', "&&")).as_ptr());
    }
    let mut point = POINT { x: anchor.left, y: anchor.bottom };
    ClientToScreen((*state).hwnd, &mut point);
    let command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, point.x, point.y,
        0, (*state).hwnd, null());
    DestroyMenu(menu);
    if let Some(category) = (command as usize).checked_sub(ID_CATEGORY_DESTINATION_BASE)
        .and_then(|index| destinations.get(index)) { (*state).ui.set_category_destination(category); }
    invalidate_window((*state).hwnd);
}

unsafe fn show_category_menu(state: *mut AppState, category_id: &str) {
    let menu = CreatePopupMenu();
    if menu.is_null() { return; }
    AppendMenuW(menu, MF_STRING, ID_CATEGORY_EDIT, wide("编辑分组").as_ptr());
    let mut cursor: POINT = zeroed();
    if GetCursorPos(&mut cursor) == 0 { DestroyMenu(menu); return; }
    SetForegroundWindow((*state).hwnd);
    let command = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        cursor.x, cursor.y, 0, (*state).hwnd, null());
    DestroyMenu(menu);
    PostMessageW((*state).hwnd, WM_NULL, 0, 0);
    if command as usize == ID_CATEGORY_EDIT {
        open_category_dialog_window(state, ui::CategoryDialogMode::Edit(category_id.into()));
    }
}

unsafe fn show_launcher_menu(state: *mut AppState) {
    if state.is_null() || (*state).ui.modal_active() {
        return;
    }
    let hwnd = (*state).hwnd;
    let mut cursor: POINT = zeroed();
    if GetCursorPos(&mut cursor) == 0 {
        return;
    }
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let add_file = wide("添加文件");
    let add_folder = wide("添加文件夹");
    let add_url = wide("添加网址");
    AppendMenuW(menu, MF_STRING, ID_MENU_ADD_FILE, add_file.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_MENU_ADD_FOLDER, add_folder.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_MENU_ADD_URL, add_url.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, ID_MENU_SEARCH, wide("搜索\tCtrl+F").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_SETTINGS, wide("设置").as_ptr());
    SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        cursor.x,
        cursor.y,
        0,
        hwnd,
        null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    match command as usize {
        ID_MENU_ADD_FILE => open_add_dialog_window(state, ui::AddItemKind::File),
        ID_MENU_ADD_FOLDER => open_add_dialog_window(state, ui::AddItemKind::Folder),
        ID_MENU_ADD_URL => open_add_dialog_window(state, ui::AddItemKind::Url),
        ID_MENU_SEARCH => open_search_window(state),
        ID_SETTINGS => open_settings_window(state),
        _ => {}
    }
}

unsafe fn show_item_menu(state: *mut AppState, item_id: &str) {
    if state.is_null() || (*state).ui.modal_active() {
        return;
    }
    let Some(item) = (*state)
        .app_data
        .library
        .items
        .iter()
        .find(|item| item.id == item_id)
        .cloned()
    else {
        return;
    };
    let hwnd = (*state).hwnd;
    let mut cursor: POINT = zeroed();
    if GetCursorPos(&mut cursor) == 0 {
        return;
    }
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    let selected = (*state).ui.selected_ids();
    let multiple = selected.len() > 1;
    let open = wide(if multiple { "打开选中项目" } else { "打开" });
    let reveal = wide("打开所在位置");
    let edit = wide("编辑");
    let delete = wide(if multiple { "删除选中项目" } else { "删除" });
    AppendMenuW(menu, MF_STRING, ID_ITEM_OPEN, open.as_ptr());
    if !multiple && item.kind != "url" {
        AppendMenuW(menu, MF_STRING, ID_ITEM_REVEAL, reveal.as_ptr());
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    if !multiple { AppendMenuW(menu, MF_STRING, ID_ITEM_EDIT, edit.as_ptr()); }
    AppendMenuW(menu, MF_STRING, ID_ITEM_DELETE, delete.as_ptr());

    SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        cursor.x,
        cursor.y,
        0,
        hwnd,
        null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match command as usize {
        ID_ITEM_OPEN => {
            for id in &selected { open_item(hwnd, &(*state).app_data, id); }
        }
        ID_ITEM_REVEAL => reveal_item(hwnd, &item),
        ID_ITEM_EDIT => open_edit_dialog_window(state, &item),
        ID_ITEM_DELETE => {
            let _ = delete_items(state, &selected, true);
        }
        _ => {}
    }
}

unsafe fn reveal_item(hwnd: HWND, item: &models::Item) {
    if item.kind == "url" {
        return;
    }
    if !Path::new(&item.path).exists() {
        show_error(hwnd, "无法打开所在位置", "文件或文件夹不存在，可能已被移动或删除。");
        return;
    }
    let operation = wide("open");
    let explorer = wide("explorer.exe");
    let parameters = wide(&format!("/select,\"{}\"", item.path));
    let result = ShellExecuteW(
        hwnd,
        operation.as_ptr(),
        explorer.as_ptr(),
        parameters.as_ptr(),
        null(),
        SW_SHOWNORMAL,
    );
    if result as isize <= 32 {
        show_error(hwnd, "无法打开所在位置", "Windows Explorer 启动失败。");
    }
}

unsafe fn delete_items(state: *mut AppState, item_ids: &[String], confirm: bool) -> bool {
    let ids: HashSet<_> = item_ids.iter().map(String::as_str).collect();
    let items: Vec<_> = (*state).app_data.library.items.iter()
        .filter(|item| ids.contains(item.id.as_str())).collect();
    if items.is_empty() { return false; }
    if confirm {
        let label = if items.len() == 1 { format!("“{}”", items[0].name) }
            else { format!("选中的 {} 个项目", items.len()) };
        let message = wide(&format!(
            "确定要删除{}吗？\n\n只会从 Wind Desktop 移除，不会删除原始文件。", label
        ));
        let title = wide("删除项目");
        let answer = MessageBoxW(
            (*state).hwnd,
            message.as_ptr(),
            title.as_ptr(),
            MB_YES_NO_WARNING_DEFAULT_NO,
        );
        if answer != IDYES {
            return false;
        }
    }

    let previous_library = (*state).app_data.library.clone();
    desktop::save_positions(&mut (*state).app_data.library, (*state).ui.placements());
    (*state).app_data.library.items.retain(|item| !ids.contains(item.id.as_str()));
    (*state).app_data.library.item_order.retain(|id| !ids.contains(id.as_str()));
    if let Err(error) = (*state).app_data.save_library() {
        (*state).app_data.library = previous_library;
        show_error((*state).hwnd, "删除失败", &format!("无法保存项目数据：{error}"));
        return false;
    }
    for id in item_ids { (*state).ui.remove_item(id); }
    invalidate_window((*state).hwnd);
    true
}

unsafe fn control_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let length = GetWindowTextLengthW(hwnd).max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&buffer[..copied.min(length)])
}

unsafe fn dialog_texts(state: *mut AppState) -> (String, String, String) {
    let Some(controls) = (*state).dialog_controls.as_ref() else {
        return (String::new(), String::new(), String::new());
    };
    (
        control_text(controls.path),
        control_text(controls.name),
        control_text(controls.icon_text),
    )
}

fn colorref_from_hex(value: &str) -> Option<u32> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(value, 16).ok()?;
    Some(((rgb & 0x0000_00FF) << 16) | (rgb & 0x0000_FF00) | ((rgb & 0x00FF_0000) >> 16))
}

fn hex_from_colorref(value: u32) -> String {
    format!("#{:02x}{:02x}{:02x}", value & 0xFF, (value >> 8) & 0xFF, (value >> 16) & 0xFF)
}

unsafe fn pick_icon_color(hwnd: HWND, current: Option<&str>) -> Option<String> {
    let palette = [
        "#ef4444", "#f97316", "#f59e0b", "#84cc16", "#10b981", "#06b6d4",
        "#3b82f6", "#6366f1", "#8b5cf6", "#d946ef", "#ec4899", "#64748b",
    ];
    let mut custom_colors = [0u32; 16];
    for (index, color) in palette.iter().enumerate() {
        custom_colors[index] = colorref_from_hex(color).unwrap_or(0);
    }
    let mut dialog: ChooseColorW = zeroed();
    dialog.struct_size = size_of::<ChooseColorW>() as u32;
    dialog.owner = hwnd;
    dialog.result = current.and_then(colorref_from_hex).unwrap_or(0x00FF_0000);
    dialog.custom_colors = custom_colors.as_mut_ptr();
    dialog.flags = CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR;
    if ChooseColorW(&mut dialog) == 0 {
        None
    } else {
        Some(hex_from_colorref(dialog.result))
    }
}

unsafe fn sync_dialog_texts(state: *mut AppState) {
    if state.is_null() {
        return;
    }
    let (path, name, icon_text) = dialog_texts(state);
    (*state).ui.update_add_dialog_text(path, name, icon_text);
}

fn inferred_name(path: &str, kind: ui::AddItemKind) -> String {
    let value = path.trim().trim_matches('"').trim();
    if value.is_empty() {
        return String::new();
    }
    if kind == ui::AddItemKind::Url {
        let without_scheme = value.split_once("://").map(|(_, rest)| rest).unwrap_or(value);
        return without_scheme
            .split('/')
            .next()
            .unwrap_or(without_scheme)
            .trim()
            .to_string();
    }
    let path = Path::new(value);
    let candidate = if kind == ui::AddItemKind::Folder {
        path.file_name()
    } else {
        path.file_stem().or_else(|| path.file_name())
    };
    candidate.and_then(|name| name.to_str()).unwrap_or_default().to_string()
}

unsafe fn apply_dialog_path(state: *mut AppState, path: &str) {
    let Some(data) = (*state).ui.add_dialog_data() else {
        return;
    };
    let (_, current_name, icon_text) = dialog_texts(state);
    let name = if current_name.trim().is_empty() {
        inferred_name(path, data.kind)
    } else {
        current_name
    };
    if let Some(controls) = (*state).dialog_controls.as_ref() {
        SetWindowTextW(controls.path, wide(path).as_ptr());
        SetWindowTextW(controls.name, wide(&name).as_ptr());
    }
    (*state).ui.update_add_dialog_text(path.to_string(), name, icon_text);
    (*state).ui.set_add_dialog_hint(match data.kind {
        ui::AddItemKind::File => "已选择文件，可以继续调整图标样式",
        ui::AddItemKind::Folder => "已选择文件夹，可以继续调整图标样式",
        ui::AddItemKind::Url => "网址已填写，点击获取图标",
    });
    (*state).ui.prepare_add_dialog_icon(&(*state).app_data);
    invalidate_window((*state).hwnd);
}

pub(crate) unsafe fn pick_file(hwnd: HWND, title: &str, filter: &str) -> Option<String> {
    let mut file_buffer = vec![0u16; 32768];
    let mut filter_buffer: Vec<u16> = filter.encode_utf16().collect();
    filter_buffer.push(0);
    filter_buffer.push(0);
    let title = wide(title);
    let mut dialog: OPENFILENAMEW = zeroed();
    dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = hwnd;
    dialog.lpstrFilter = filter_buffer.as_ptr();
    dialog.lpstrFile = file_buffer.as_mut_ptr();
    dialog.nMaxFile = file_buffer.len() as u32;
    dialog.lpstrTitle = title.as_ptr();
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if GetOpenFileNameW(&mut dialog) == 0 {
        return None;
    }
    let length = file_buffer.iter().position(|value| *value == 0).unwrap_or(file_buffer.len());
    Some(String::from_utf16_lossy(&file_buffer[..length]))
}

unsafe fn pick_folder(hwnd: HWND) -> Option<String> {
    let title = wide("选择文件夹");
    let mut browse: BrowseInfoW = zeroed();
    browse.hwnd_owner = hwnd;
    browse.title = title.as_ptr();
    browse.flags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    let item = SHBrowseForFolderW(&mut browse);
    if item.is_null() {
        return None;
    }
    let mut buffer = vec![0u16; 32768];
    let success = SHGetPathFromIDListW(item, buffer.as_mut_ptr()) != 0;
    CoTaskMemFree(item as *const c_void);
    if !success {
        return None;
    }
    let length = buffer.iter().position(|value| *value == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..length]))
}

unsafe fn fetch_dialog_icon(state: *mut AppState) {
    let Some(data) = (*state).ui.add_dialog_data() else {
        return;
    };
    if data.kind != ui::AddItemKind::Url {
        return;
    }
    let (path, name, icon_text) = dialog_texts(state);
    let path = match web_icons::normalize_site_url(&path) {
        Ok(path) => path,
        Err(error) => {
            (*state).ui.set_add_dialog_error(&error);
            invalidate_window((*state).hwnd);
            return;
        }
    };
    if let Some(controls) = (*state).dialog_controls.as_ref() {
        SetWindowTextW(controls.path, wide(&path).as_ptr());
    }
    (*state).ui.update_add_dialog_text(path.clone(), name.clone(), icon_text.clone());
    let source_label = data.source.label();
    (*state).ui.set_add_dialog_hint(&format!("正在通过 {} 获取图标…", source_label));
    invalidate_window((*state).hwnd);

    match web_icons::fetch_website_icon(&(*state).app_data.paths, &path, data.source) {
        Ok(icon) => {
            let final_name = if name.trim().is_empty() { icon.name.clone() } else { name };
            if let Some(controls) = (*state).dialog_controls.as_ref() {
                SetWindowTextW(controls.name, wide(&final_name).as_ptr());
            }
            (*state).ui.update_add_dialog_text(path, final_name.clone(), icon_text);
            (*state).ui.set_add_dialog_fetched_icon(
                icon.relative_path,
                &final_name,
                icon.color.as_deref(),
            );
        }
        Err(error) => {
            (*state).ui.set_add_dialog_error(&format!("获取失败：{error}"));
        }
    }
    (*state).ui.prepare_add_dialog_icon(&(*state).app_data);
    invalidate_window((*state).hwnd);
}

unsafe fn pick_custom_dialog_icon(state: *mut AppState) {
    let filter = "图片与矢量图标\0*.svg;*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.ico;*.webp\0SVG 矢量图标\0*.svg\0所有文件\0*.*\0";
    let Some(path) = pick_file((*state).hwnd, "选择自定义图标", filter) else {
        return;
    };
    match storage::import_icon(Path::new(&path), &(*state).app_data.paths) {
        Ok(relative) => (*state).ui.set_add_dialog_custom_icon(relative),
        Err(error) => (*state).ui.set_add_dialog_error(&error),
    }
    (*state).ui.prepare_add_dialog_icon(&(*state).app_data);
    invalidate_window((*state).hwnd);
}

unsafe fn show_icon_source_menu(state: *mut AppState, anchor: RECT) {
    let hwnd = (*state).hwnd;
    let mut point = POINT { x: anchor.left, y: anchor.bottom + 2 };
    if ClientToScreen(hwnd, &mut point) == 0 {
        return;
    }
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    for (index, source) in web_icons::WebIconSource::ALL.iter().enumerate() {
        let label = wide(source.label());
        AppendMenuW(menu, MF_STRING, ID_ICON_SOURCE_BASE + index, label.as_ptr());
    }
    SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
        point.x,
        point.y,
        0,
        hwnd,
        null(),
    ) as usize;
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    if let Some(source) = command
        .checked_sub(ID_ICON_SOURCE_BASE)
        .and_then(|index| web_icons::WebIconSource::ALL.get(index).copied())
    {
        (*state).ui.set_add_dialog_source(source);
        invalidate_window(hwnd);
    }
}

fn new_item_id() -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("item-{nanos:x}-{}-{:x}", std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed))
}

unsafe fn save_dialog_item(state: *mut AppState) -> bool {
    let Some(data) = (*state).ui.add_dialog_data() else {
        return false;
    };
    let (mut path, mut name, icon_text) = dialog_texts(state);
    path = path.trim().trim_matches('"').trim().to_string();
    name = name.trim().to_string();
    if path.is_empty() {
        (*state).ui.set_add_dialog_error(if data.kind == ui::AddItemKind::Url {
            "请填写网址"
        } else {
            "请选择文件或文件夹"
        });
        invalidate_window((*state).hwnd);
        return false;
    }

    if data.kind == ui::AddItemKind::Url {
        match web_icons::normalize_site_url(&path) {
            Ok(normalized) => path = normalized,
            Err(error) => {
                (*state).ui.set_add_dialog_error(&error);
                invalidate_window((*state).hwnd);
                return false;
            }
        }
    } else {
        let path_ref = Path::new(&path);
        let valid = if data.kind == ui::AddItemKind::Folder { path_ref.is_dir() } else { path_ref.is_file() };
        if !valid {
            (*state).ui.set_add_dialog_error(if data.kind == ui::AddItemKind::Folder {
                "文件夹不存在，请重新选择"
            } else {
                "文件不存在，请重新选择"
            });
            invalidate_window((*state).hwnd);
            return false;
        }
    }
    if name.is_empty() {
        name = inferred_name(&path, data.kind);
    }
    if name.is_empty() {
        (*state).ui.set_add_dialog_error("请填写名称");
        invalidate_window((*state).hwnd);
        return false;
    }
    if let Some(controls) = (*state).dialog_controls.as_ref() {
        SetWindowTextW(controls.path, wide(&path).as_ptr());
        SetWindowTextW(controls.name, wide(&name).as_ptr());
    }

    let icon_url = match data.icon_choice {
        ui::AddIconChoice::Custom => data.custom_icon,
        ui::AddIconChoice::Auto => data.icon_url,
        ui::AddIconChoice::Text => None,
    };
    let editing = data.editing_item.is_some();
    let mut item = data.editing_item.unwrap_or_else(|| models::Item {
        id: new_item_id(),
        category: (*state).ui.current_category().to_string(),
        ..models::Item::default()
    });
    let item_id = item.id.clone();
    item.name = name.clone();
    item.path = path.clone();
    item.kind = data.kind.kind_str().to_string();
    item.icon_url = icon_url;
    item.icon_text = if data.icon_choice == ui::AddIconChoice::Text {
        Some(icon_text.trim().trim_matches('"').chars().take(4).collect())
            .filter(|value: &String| !value.is_empty())
    } else {
        None
    };
    item.icon_scale = data.icon_scale;
    item.color = data.color;

    let previous_library = (*state).app_data.library.clone();
    if editing {
        let Some(existing) = (*state)
            .app_data
            .library
            .items
            .iter_mut()
            .find(|existing| existing.id == item_id)
        else {
            (*state).ui.set_add_dialog_error("要编辑的项目已不存在");
            invalidate_window((*state).hwnd);
            return false;
        };
        *existing = item;
        if !(*state).app_data.library.item_order.iter().any(|id| id == &item_id) {
            (*state).app_data.library.item_order.push(item_id);
        }
    } else {
        let category = item.category.clone();
        let columns = (*state).ui.columns();
        desktop::insert_items(&mut (*state).app_data.library, &category, vec![item], None, columns);
    }
    if let Err(error) = (*state).app_data.save_library() {
        (*state).app_data.library = previous_library;
        (*state).ui.set_add_dialog_error(&format!("保存失败：{error}"));
        invalidate_window((*state).hwnd);
        return false;
    }
    close_add_dialog_window(state);
    let _ = name;
    true
}

unsafe fn handle_add_dialog_event(state: *mut AppState, event: ui::AddDialogEvent) {
    match event {
        ui::AddDialogEvent::Close => close_add_dialog_window(state),
        ui::AddDialogEvent::BrowsePath => {
            let Some(data) = (*state).ui.add_dialog_data() else { return; };
            let picked = match data.kind {
                ui::AddItemKind::File => pick_file(
                    (*state).hwnd,
                    "选择文件",
                    "所有文件\0*.*\0",
                ),
                ui::AddItemKind::Folder => pick_folder((*state).hwnd),
                ui::AddItemKind::Url => None,
            };
            if let Some(path) = picked {
                apply_dialog_path(state, &path);
            }
        }
        ui::AddDialogEvent::FetchIcon => fetch_dialog_icon(state),
        ui::AddDialogEvent::OpenSourceMenu(anchor) => show_icon_source_menu(state, anchor),
        ui::AddDialogEvent::PickCustomIcon => pick_custom_dialog_icon(state),
        ui::AddDialogEvent::PickCustomColor => {
            let current = (*state).ui.add_dialog_data().and_then(|data| data.color);
            if let Some(color) = pick_icon_color((*state).hwnd, current.as_deref()) {
                (*state).ui.set_add_dialog_color(color);
            }
            invalidate_window((*state).hwnd);
        }
        ui::AddDialogEvent::Save => {
            let _ = save_dialog_item(state);
        }
    }
}

unsafe fn open_settings_window(state: *mut AppState) {
    if state.is_null() || ((*state).ui.modal_active() && !(*state).ui.settings_active()) { return; }
    if (*state).ui.settings_active() { show_window((*state).hwnd); return; }
    cancel_pointer_window(state);
    (*state).ui.open_settings(&(*state).app_data.settings);
    (*state).scene_dirty = true;
    SetFocus((*state).hwnd);
    show_window((*state).hwnd);
    invalidate_window((*state).hwnd);
}

unsafe fn close_settings_window(state: *mut AppState) {
    (*state).ui.settings_pointer_up();
    if GetCapture() == (*state).hwnd { ReleaseCapture(); }
    (*state).ui.close_settings();
    SetFocus((*state).hwnd);
    invalidate_window((*state).hwnd);
}

unsafe fn save_settings_window(state: *mut AppState) {
    let Some(mut draft) = (*state).ui.settings_draft() else { return; };
    draft.normalize();
    if let Some(reference) = draft.theme.background_image.as_ref() {
        let path = Path::new(reference);
        let path = if path.is_absolute() { path.to_path_buf() } else { (*state).app_data.paths.assets_dir.join(path) };
        if !(*state).ui.valid_background(&path) {
            (*state).ui.settings_message("背景图片无法读取，请重新选择图片或清除背景。".into());
            return;
        }
    }
    let hwnd = (*state).hwnd;
    let changed = draft.hotkey.modifiers != (*state).app_data.settings.hotkey.modifiers
        || draft.hotkey.key != (*state).app_data.settings.hotkey.key;
    let need_registration = changed || !(*state).hotkey_registered;
    // Reserve the replacement before releasing the active shortcut. Alternating
    // IDs keeps both save failures and conflicts from losing the existing key.
    let next_id = if (*state).hotkey_id == HOTKEY_ID { HOTKEY_ID+1 } else { HOTKEY_ID };
    if need_registration && RegisterHotKey(hwnd,next_id,draft.hotkey.modifiers|MOD_NOREPEAT,draft.hotkey.key) == 0 {
        (*state).ui.settings_message(format!("热键 {} 已被占用，请换一个组合。",draft.hotkey.label()));
        return;
    }
    if let Err(error) = (*state).app_data.apply_settings(draft) {
        if need_registration { UnregisterHotKey(hwnd,next_id); }
        (*state).ui.settings_message(format!("保存失败：{error}"));
        return;
    }
    if need_registration {
        if (*state).hotkey_registered { UnregisterHotKey(hwnd,(*state).hotkey_id); }
        (*state).hotkey_id = next_id;
        (*state).hotkey_registered = true;
    }
    (*state).ui.apply_theme(&(*state).app_data.settings.theme);
    (*state).search.sync_theme((*state).app_data.settings.theme.mode == "dark");
    logging::info("settings", "settings saved");
    close_settings_window(state);
}

pub(crate) unsafe fn pick_save_file(hwnd: HWND, default_name: &str, filter: &str, title: &str, extension: &str) -> Option<String> {
    let mut buffer = vec![0u16;32768];
    let name = wide(default_name);
    buffer[..name.len()].copy_from_slice(&name);
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title = wide(title); let extension = wide(extension);
    let mut dialog: OPENFILENAMEW = zeroed();
    dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = hwnd; dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = buffer.as_mut_ptr(); dialog.nMaxFile = buffer.len() as u32;
    dialog.lpstrTitle = title.as_ptr(); dialog.lpstrDefExt = extension.as_ptr();
    dialog.Flags = OFN_PATHMUSTEXIST|OFN_NOCHANGEDIR|OFN_OVERWRITEPROMPT;
    if GetSaveFileNameW(&mut dialog) == 0 { return None; }
    let length = buffer.iter().position(|v| *v == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..length]))
}

unsafe fn pick_settings_export(hwnd: HWND) -> Option<String> {
    pick_save_file(hwnd, "WindDesktop-settings.json", "JSON 文件 (*.json)\0*.json\0\0", "导出设置", "json")
}

unsafe fn pick_diagnostics_export(hwnd: HWND) -> Option<String> {
    pick_save_file(hwnd, "WindDesktop-diagnostics.txt", "文本文件 (*.txt)\0*.txt\0\0", "导出诊断信息", "txt")
}

unsafe fn handle_settings_action(state: *mut AppState, action: ui::SettingsAction) {
    let hwnd = (*state).hwnd;
    match action {
        ui::SettingsAction::Close => close_settings_window(state),
        ui::SettingsAction::Save => save_settings_window(state),
        ui::SettingsAction::PickBackground => {
            if let Some(path) = pick_file(hwnd,"选择背景图片","图片 (*.png;*.jpg;*.jpeg;*.bmp;*.webp)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp") {
                if !(*state).ui.valid_background(Path::new(&path)) {
                    (*state).ui.settings_message("无法解码这张图片，请选择有效的图片文件。".into());
                } else {
                    match storage::import_background(Path::new(&path),&(*state).app_data.paths) {
                        Ok(path) => (*state).ui.set_settings_background(path),
                        Err(error) => (*state).ui.settings_message(error),
                    }
                }
            }
        }
        ui::SettingsAction::PickColor(color) => {
            let current = (*state).ui.settings_color(color);
            if let Some(value) = pick_icon_color(hwnd,Some(&current)) { (*state).ui.set_settings_color(color,value); }
        }
        ui::SettingsAction::Reset => {
            if MessageBoxW(hwnd,wide("恢复默认外观、时钟、图标和热键设置？保存后生效。").as_ptr(),
                wide("恢复默认设置").as_ptr(),MB_YES_NO_WARNING_DEFAULT_NO) == IDYES {
                if let Some(mut draft) = (*state).ui.settings_draft() {
                    let defaults = models::Settings::default();
                    draft.theme.mode = defaults.theme.mode;
                    draft.theme.background_image = None;
                    draft.theme.clock = models::ClockSettings { extra: draft.theme.clock.extra.clone(), ..defaults.theme.clock };
                    draft.theme.icon = models::IconSettings { extra: draft.theme.icon.extra.clone(), ..defaults.theme.icon };
                    draft.hotkey = models::HotkeySettings { extra: draft.hotkey.extra.clone(), ..defaults.hotkey };
                    (*state).ui.replace_settings_draft(draft);
                }
            }
        }
        ui::SettingsAction::Import => {
            if let Some(path) = pick_file(hwnd,"导入设置","JSON 文件 (*.json)\0*.json") {
                match storage::import_settings(Path::new(&path),&(*state).app_data.paths) {
                    Ok(draft) => {
                        (*state).ui.replace_settings_draft(draft);
                        (*state).ui.settings_message("已载入设置，点击保存设置后生效。".into());
                    }
                    Err(error) => (*state).ui.settings_message(error),
                }
            }
        }
        ui::SettingsAction::Export => {
            if let (Some(path),Some(draft)) = (pick_settings_export(hwnd),(*state).ui.settings_draft()) {
                let result = storage::export_settings(Path::new(&path),&draft,&(*state).app_data.paths);
                (*state).ui.settings_message(match result { Ok(()) => "已导出设置和背景图片。".into(), Err(error) => error });
            }
        }
        ui::SettingsAction::ExportDiagnostics => {
            if let Some(path) = pick_diagnostics_export(hwnd) {
                let report = diagnostics::build_report(&(*state).app_data, (*state).ui.dpi());
                let result = diagnostics::write_report(Path::new(&path), &report);
                (*state).ui.settings_message(match result {
                    Ok(()) => {
                        logging::info("settings", &format!("diagnostics exported to {path}"));
                        "已导出诊断信息。".into()
                    }
                    Err(error) => error,
                });
            }
        }
    }
    invalidate_window(hwnd);
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;

    if !state.is_null()
        && (*state).taskbar_created_message != 0
        && message == (*state).taskbar_created_message
    {
        (*state).tray_added = add_tray_icon(hwnd);
        return 0;
    }

    match message {
        WM_ACTIVATE_MESSAGE => {
            let result = DefWindowProcW(hwnd, message, wparam, lparam);
            // A hidden tool window can be shown while Windows is still
            // completing the previous activation change. Reapply focus after
            // DefWindowProc has accepted the activation so keyboard shortcuts
            // do not depend on a later mouse click.
            if !state.is_null()
                && (wparam & 0xFFFF) != 0
                && IsWindowVisible(hwnd) != 0
            {
                SetActiveWindow(hwnd);
                if (*state).ui.search_active() {
                    if let Some(controls) = (*state).search_controls.as_ref() {
                        SetFocus(controls.edit);
                    } else {
                        SetFocus(hwnd);
                    }
                } else {
                    SetFocus(hwnd);
                }
            }
            result
        }
        WM_SYSCOMMAND_MESSAGE if (wparam & 0xFFF0) == SC_KEYMENU_COMMAND => {
            // DefWindowProc turns releasing Alt into SC_KEYMENU. A global
            // Alt+key hotkey can activate this window before Alt is released,
            // so the release arrives here and starts a menu loop even though
            // this borderless launcher has no menu. Consume the no-op command.
            0
        }
        WM_PAINT => {
            let mut paint: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut paint);
            if !state.is_null() {
                let mut client: RECT = zeroed();
                GetClientRect(hwnd, &mut client);
                let width = client.right - client.left;
                let height = client.bottom - client.top;
                let recreate = (*state)
                    .back_buffer
                    .as_ref()
                    .map(|buffer| !buffer.matches(width, height))
                    .unwrap_or(true)
                    || (*state).scene_buffer.as_ref().map(|buffer| !buffer.matches(width, height)).unwrap_or(true);
                if recreate {
                    (*state).back_buffer = BackBuffer::ensure(hdc, width, height);
                    (*state).scene_buffer = BackBuffer::ensure(hdc, width, height);
                    (*state).scene_dirty = true;
                }
                let scene_redrawn = (*state).scene_dirty;
                if scene_redrawn {
                    if let Some(scene) = (*state).scene_buffer.as_ref() {
                        (*state).ui.paint(scene.hdc, client, &(*state).app_data);
                        (*state).scene_dirty = false;
                    }
                }
                if let (Some(buffer), Some(scene)) = ((*state).back_buffer.as_ref(), (*state).scene_buffer.as_ref()) {
                    let dirty_width = paint.rcPaint.right - paint.rcPaint.left;
                    let dirty_height = paint.rcPaint.bottom - paint.rcPaint.top;
                    if dirty_width > 0 && dirty_height > 0 {
                        BitBlt(buffer.hdc, paint.rcPaint.left, paint.rcPaint.top, dirty_width, dirty_height,
                            scene.hdc, paint.rcPaint.left, paint.rcPaint.top, SRCCOPY);
                        let preview_only = !scene_redrawn && (*state).ui.add_dialog_preview_rect(client)
                            .is_some_and(|rect| paint.rcPaint.left >= rect.left && paint.rcPaint.top >= rect.top
                                && paint.rcPaint.right <= rect.right && paint.rcPaint.bottom <= rect.bottom);
                        (*state).ui.paint_interaction(buffer.hdc, client, &(*state).app_data,
                            paint.rcPaint, preview_only, scene_redrawn);
                        BitBlt(
                            hdc,
                            paint.rcPaint.left,
                            paint.rcPaint.top,
                            dirty_width,
                            dirty_height,
                            buffer.hdc,
                            paint.rcPaint.left,
                            paint.rcPaint.top,
                            SRCCOPY,
                        );
                    }
                } else {
                    (*state).ui.paint(hdc, client, &(*state).app_data);
                    (*state).ui.paint_interaction(hdc, client, &(*state).app_data, client, false, true);
                }
            }
            EndPaint(hwnd, &paint);
            if !state.is_null() { sync_interaction_timer(state); }
            0
        }
        WM_CTLCOLOREDIT => {
            if !state.is_null() {
                if let Some(controls) = (*state).search_controls.as_ref() {
                    let hdc = wparam as *mut c_void;
                    SetBkColor(hdc, controls.bg);
                    SetTextColor(hdc, controls.fg);
                    SetBkMode(hdc, 1);
                    return controls.brush as LRESULT;
                }
                if let Some(controls) = (*state).category_controls.as_ref() {
                    let hdc = wparam as *mut c_void;
                    SetBkColor(hdc, 0x00FC_FAF8);
                    SetTextColor(hdc, 0x002A_170F);
                    SetBkMode(hdc, 1);
                    return controls.brush as LRESULT;
                }
                if let Some(controls) = (*state).dialog_controls.as_ref() {
                    let hdc = wparam as *mut c_void;
                    SetBkColor(hdc, 0x00FC_FAF8);
                    SetTextColor(hdc, 0x002A_170F);
                    SetBkMode(hdc, 1);
                    return controls.brush as LRESULT;
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_COMMAND => {
            if !state.is_null() {
                let id = (wparam & 0xFFFF) as usize;
                let notification = ((wparam >> 16) & 0xFFFF) as u16;
                if notification == EN_CHANGE && id == SEARCH_EDIT_ID && (*state).ui.search_active() {
                    if let Some(controls) = (*state).search_controls.as_ref() {
                        let query = control_text(controls.edit);
                        if (*state).ui.set_search_query(&query, &(*state).app_data.library) {
                            invalidate_window(hwnd);
                        }
                    }
                    return 0;
                }
                if notification == EN_CHANGE && id == EDIT_CATEGORY_NAME_ID {
                    if let Some(controls) = (*state).category_controls.as_ref() {
                        (*state).ui.update_category_name(control_text(controls.name));
                        invalidate_window(hwnd);
                    }
                    return 0;
                }
                if notification == EN_CHANGE
                    && (*state).dialog_controls.is_some()
                    && (*state).ui.modal_active()
                    && matches!(id, EDIT_PATH_ID | EDIT_NAME_ID | EDIT_ICON_TEXT_ID)
                {
                    if SetTimer(hwnd, PREVIEW_TIMER_ID, PREVIEW_REDRAW_DELAY_MS, None) == 0 {
                        sync_dialog_texts(state);
                        invalidate_dialog_preview(state);
                    }
                } else if notification == EN_KILLFOCUS && id == EDIT_PATH_ID
                    && (*state).dialog_controls.is_some() && (*state).ui.modal_active() {
                    // Resolve Shell icons only after leaving the path field.
                    sync_dialog_texts(state);
                    (*state).ui.prepare_add_dialog_icon(&(*state).app_data);
                    invalidate_window(hwnd);
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_ID => {
            if !state.is_null()
                && IsWindowVisible(hwnd) != 0
                && !(*state).ui.modal_active()
                && (*state).ui.clock_minute_changed()
            {
                invalidate_window(hwnd);
            }
            0
        }
        WM_TIMER if wparam == PREVIEW_TIMER_ID => {
            KillTimer(hwnd, PREVIEW_TIMER_ID);
            if !state.is_null() && IsWindowVisible(hwnd) != 0 && (*state).ui.modal_active() {
                sync_dialog_texts(state);
                invalidate_dialog_preview(state);
            }
            0
        }
        WM_TIMER if wparam == HOVER_TIMER_ID => {
            if !state.is_null() {
                if IsWindowVisible(hwnd) == 0 || (*state).ui.modal_active() {
                    KillTimer(hwnd, HOVER_TIMER_ID);
                    (*state).hover_timer_running = false;
                } else {
                    schedule_hover_frame(state);
                }
            }
            0
        }
        WM_TIMER if wparam == POINTER_TIMER_ID => {
            if !state.is_null() && (*state).ui.pointer_scroll_tick() {
                invalidate_window(hwnd);
            }
            0
        }
        // Borderless launcher: the client area covers the whole window.
        // Both cases must return 0 without touching lParam. With wParam ==
        // FALSE, falling through to DefWindowProc shrinks the client area by
        // the caption height and the system then caches it, so the title bar
        // never disappears.
        WM_NCCALCSIZE => 0,
        // Fullscreen: every point stays in the client area, because sizing and
        // dragging are locked. Windowed: expose resize grips on the edges and a
        // caption strip on top so the floating window can be moved around.
        WM_NCHITTEST => {
            if state.is_null() || (*state).window_mode.is_fullscreen() {
                return HTCLIENT as LRESULT;
            }
            let (screen_x, screen_y) = point_from_lparam(lparam);
            let mut point = POINT { x: screen_x, y: screen_y };
            if ScreenToClient(hwnd, &mut point) == 0 {
                return HTCLIENT as LRESULT;
            }
            let dpi = (*state).ui.dpi();
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            let border = scale_px(WINDOW_RESIZE_BORDER, dpi);
            let near_left = point.x < border;
            let near_right = point.x >= client.right - border;
            let near_top = point.y < border;
            let near_bottom = point.y >= client.bottom - border;
            if near_top && near_left { return HTTOPLEFT as LRESULT; }
            if near_top && near_right { return HTTOPRIGHT as LRESULT; }
            if near_bottom && near_left { return HTBOTTOMLEFT as LRESULT; }
            if near_bottom && near_right { return HTBOTTOMRIGHT as LRESULT; }
            if near_left { return HTLEFT as LRESULT; }
            if near_right { return HTRIGHT as LRESULT; }
            if near_top { return HTTOP as LRESULT; }
            if near_bottom { return HTBOTTOM as LRESULT; }
            if point.y < scale_px(WINDOW_DRAG_BAR, dpi) {
                return HTCAPTION as LRESULT;
            }
            HTCLIENT as LRESULT
        }
        // Pin the surface to the monitor in fullscreen; in windowed mode only
        // bound the minimum and maximum track size.
        WM_GETMINMAXINFO => {
            if !state.is_null() {
                let monitor = (*state).monitor_rect;
                let monitor_width = (monitor.right - monitor.left).max(1);
                let monitor_height = (monitor.bottom - monitor.top).max(1);
                let info = &mut *(lparam as *mut MINMAXINFO);
                if (*state).window_mode.is_fullscreen() {
                    info.ptMaxTrackSize = POINT { x: monitor_width, y: monitor_height };
                    info.ptMinTrackSize = POINT { x: monitor_width, y: monitor_height };
                    info.ptMaxSize = POINT { x: monitor_width, y: monitor_height };
                    info.ptMaxPosition = POINT { x: 0, y: 0 };
                } else {
                    let dpi = (*state).ui.dpi();
                    let min_width = scale_px(WINDOWED_MIN_WIDTH, dpi).min(monitor_width);
                    let min_height = scale_px(WINDOWED_MIN_HEIGHT, dpi).min(monitor_height);
                    info.ptMinTrackSize = POINT { x: min_width, y: min_height };
                    info.ptMaxTrackSize = POINT { x: monitor_width, y: monitor_height };
                    info.ptMaxSize = POINT { x: monitor_width, y: monitor_height };
                    info.ptMaxPosition = POINT { x: 0, y: 0 };
                }
            }
            0
        }
        // PER_MONITOR_AWARE_V2 windows no longer get a free client-area resize,
        // so rebuild DPI-dependent caches and restore the expected surface size.
        WM_DPICHANGED => {
            if !state.is_null() {
                let dpi = (wparam & 0xFFFF) as u32;
                if (*state).ui.search_active() {
                    close_search_window(state);
                }
                (*state).ui.set_dpi(dpi);
                (*state).scene_dirty = true;
                (*state).back_buffer = None;
                (*state).scene_buffer = None;
                let monitor = monitor_rect_of_window(hwnd);
                (*state).monitor_rect = monitor;
                let rect = if (*state).window_mode.is_fullscreen() {
                    monitor
                } else {
                    windowed_rect(work_rect_of_window(hwnd), dpi)
                };
                apply_monitor_rect(hwnd, rect);
                invalidate_window(hwnd);
            }
            0
        }
        WM_EXITSIZEMOVE => {
            if !state.is_null() {
                // A dragged window may have landed on another monitor; refresh
                // the bounds that WM_GETMINMAXINFO and F11 rely on.
                (*state).monitor_rect = monitor_rect_of_window(hwnd);
            }
            0
        }
        WM_SIZE => {
            if !state.is_null() {
                cancel_pointer_window(state);
                (*state).ui.settings_pointer_up();
                if GetCapture() == hwnd { ReleaseCapture(); }
                (*state).scene_dirty = true;
                (*state).ui.reset_hover();
                (*state).ui.reset_card_motions();
                sync_dialog_control_positions(state);
                sync_search_control_position(state);
            }
            invalidate_window(hwnd);
            0
        }
        WM_HOTKEY if !state.is_null() && wparam == (*state).hotkey_id as usize => {
            if (*state).ui.settings_capturing() {
                let key = (*state).app_data.settings.hotkey.key;
                let modifiers = (*state).app_data.settings.hotkey.modifiers;
                (*state).ui.settings_key(key,modifiers,dialog_client_rect(hwnd));
                invalidate_window(hwnd);
            } else { toggle_window_from_hotkey(hwnd); }
            0
        }
        WM_SHOW_INSTANCE => {
            show_window(hwnd);
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if !state.is_null() {
                if (*state).ui.settings_active() {
                    let modifiers = (if GetKeyState(0x12) < 0 { 1 } else { 0 })
                        | (if GetKeyState(VK_CONTROL as i32) < 0 { 2 } else { 0 })
                        | (if GetKeyState(0x10) < 0 { 4 } else { 0 });
                    if let Some(action) = (*state).ui.settings_key(wparam as u32,modifiers,dialog_client_rect(hwnd)) {
                        handle_settings_action(state,action);
                    }
                    invalidate_window(hwnd);
                    return 0;
                }
                if message == WM_SYSKEYDOWN {
                    let hotkey = &(*state).app_data.settings.hotkey;
                    let alt_hotkey = hotkey.modifiers & 1 != 0;
                    let sys_key = wparam as u16;
                    if alt_hotkey && (sys_key == VK_MENU_KEY || sys_key == hotkey.key as u16) {
                        // RegisterHotKey still delivers WM_HOTKEY separately;
                        // swallowing the matching system-key messages prevents
                        // DefWindowProc from entering the Alt menu loop.
                        return 0;
                    }
                    return DefWindowProcW(hwnd,message,wparam,lparam);
                }
                if (*state).ui.category_dialog_active() {
                    match wparam as u16 {
                        VK_ESCAPE => close_category_dialog_window(state),
                        VK_RETURN => save_category_dialog(state),
                        _ => {}
                    }
                    return 0;
                }
                if (*state).ui.search_active() {
                    let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                    let client = dialog_client_rect(hwnd);
                    match wparam as u16 {
                        VK_ESCAPE => close_search_window(state),
                        VK_RETURN => {
                            if let Some(item_id) = (*state).ui.search_activate() {
                                close_search_window(state);
                                open_item(hwnd, &(*state).app_data, &item_id);
                            }
                        }
                        VK_UP => {
                            if (*state).ui.search_move(-1, client) {
                                invalidate_window(hwnd);
                            }
                        }
                        VK_DOWN => {
                            if (*state).ui.search_move(1, client) {
                                invalidate_window(hwnd);
                            }
                        }
                        VK_F if ctrl => close_search_window(state),
                        _ => {}
                    }
                    return 0;
                }
                if (*state).ui.modal_active() {
                    match wparam as u16 {
                        VK_ESCAPE => close_add_dialog_window(state),
                        VK_RETURN => {
                            let _ = save_dialog_item(state);
                        }
                        _ => {}
                    }
                    return 0;
                }
                match wparam as u16 {
                    VK_F if GetKeyState(VK_CONTROL as i32) < 0 => {
                        open_search_window(state);
                    }
                    VK_ESCAPE => {
                        if (*state).ui.pointer_active() { cancel_pointer_window(state); }
                        else { hide_window(hwnd); }
                    }
                    VK_RETURN => {
                        if (*state).ui.pointer_active() { return 0; }
                        let selected = (*state).ui.selected_ids();
                        for item_id in selected {
                            open_item(hwnd, &(*state).app_data, &item_id);
                        }
                    }
                    VK_A if GetKeyState(VK_CONTROL as i32) < 0 => {
                        cancel_pointer_window(state);
                        (*state).ui.select_all();
                        invalidate_canvas(state);
                    }
                    VK_DELETE => {
                        cancel_pointer_window(state);
                        let selected = (*state).ui.selected_ids();
                        delete_items(state, &selected, true);
                    }
                    VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                        if !(*state).ui.pointer_active() {
                            let direction = match wparam as u16 {
                                VK_LEFT => ui::SelectionMove::Left,
                                VK_RIGHT => ui::SelectionMove::Right,
                                VK_UP => ui::SelectionMove::Up,
                                _ => ui::SelectionMove::Down,
                            };
                            if (*state).ui.move_selection(direction) {
                                invalidate_canvas(state);
                            }
                        }
                    }
                    VK_F11 => {
                        if !(*state).ui.pointer_active() {
                            toggle_window_mode(hwnd);
                        }
                    }
                    _ => {}
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if !state.is_null() {
                let mut tracking = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tracking);
                let (x, y) = point_from_lparam(lparam);
                if (*state).ui.search_active() {
                    if (*state).ui.search_mouse_move(x, y, dialog_client_rect(hwnd)) { invalidate_window(hwnd); }
                } else if (*state).ui.settings_active() {
                    if (*state).ui.settings_mouse_move(x,y,dialog_client_rect(hwnd)) { invalidate_window(hwnd); }
                } else if (*state).ui.category_dialog_active() {
                    let client = dialog_client_rect(hwnd);
                    if (*state).ui.category_dialog_mouse_move(x, y, client) { invalidate_window(hwnd); }
                } else if (*state).ui.modal_active() {
                    if (*state).ui.add_dialog_mouse_move(x, y) { invalidate_window(hwnd); }
                } else if (*state).ui.pointer_active() {
                    (*state).ui.pointer_move(x, y);
                    invalidate_canvas(state);
                    invalidate_sidebar(state);
                } else if (*state).ui.mouse_move(x, y) {
                    invalidate_sidebar(state);
                }
                if !(*state).ui.modal_active()
                    && ((*state).ui.interaction_animation_active() || (*state).hover_timer_running) {
                    schedule_hover_frame(state);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            if !state.is_null() {
                if (*state).ui.search_active() {
                    if (*state).ui.search_mouse_leave() { invalidate_window(hwnd); }
                } else if (*state).ui.mouse_leave() {
                    if (*state).ui.modal_active() { invalidate_window(hwnd); }
                    else { invalidate_sidebar(state); }
                }
                if !(*state).ui.modal_active() { schedule_hover_frame(state); }
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !state.is_null() {
                let (x, y) = point_from_lparam(lparam);
                if (*state).ui.search_active() {
                    let client = dialog_client_rect(hwnd);
                    match (*state).ui.search_click(x, y, client) {
                        ui::SearchAction::Open(item_id) => {
                            close_search_window(state);
                            open_item(hwnd, &(*state).app_data, &item_id);
                        }
                        ui::SearchAction::Close => close_search_window(state),
                        ui::SearchAction::None => {
                            if let Some(controls) = (*state).search_controls.as_ref() {
                                SetFocus(controls.edit);
                            }
                        }
                    }
                    return 0;
                }
                if (*state).ui.settings_active() {
                    SetFocus(hwnd);
                    if let Some(action) = (*state).ui.settings_click(x,y,dialog_client_rect(hwnd)) {
                        handle_settings_action(state,action);
                    }
                    if (*state).ui.settings_dragging() { SetCapture(hwnd); }
                    invalidate_window(hwnd);
                    return 0;
                }
                if (*state).ui.category_dialog_active() {
                    let client = dialog_client_rect(hwnd);
                    if let Some(event) = (*state).ui.category_dialog_click(x, y, client) {
                        match event {
                            ui::CategoryDialogEvent::Close => close_category_dialog_window(state),
                            ui::CategoryDialogEvent::Save => save_category_dialog(state),
                            ui::CategoryDialogEvent::ChooseDestination(anchor) => choose_category_destination(state, anchor),
                            ui::CategoryDialogEvent::Delete => {
                                if let Some(ui::CategoryDialogData { mode: ui::CategoryDialogMode::Edit(id), .. })
                                    = (*state).ui.category_dialog_data() {
                                    close_category_dialog_window(state);
                                    open_category_dialog_window(state, ui::CategoryDialogMode::Delete(id));
                                }
                            }
                        }
                    }
                    invalidate_window(hwnd);
                    return 0;
                }
                if (*state).ui.modal_active() {
                    sync_dialog_texts(state);
                    let client = dialog_client_rect(hwnd);
                    if let Some(event) = (*state).ui.add_dialog_click(x, y, client) {
                        handle_add_dialog_event(state, event);
                    }
                    (*state).ui.prepare_add_dialog_icon(&(*state).app_data);
                    invalidate_window(hwnd);
                } else {
                    SetFocus(hwnd);
                    if (*state).ui.sidebar_settings_at(x,y) { open_settings_window(state); return 0; }
                    if (*state).ui.sidebar_add_at(x, y) {
                        open_category_dialog_window(state, ui::CategoryDialogMode::Create);
                        return 0;
                    }
                    let previous_category = (*state).ui.current_category().to_string();
                    if (*state).ui.pointer_down(x, y, wparam & 0x0008 != 0, wparam & 0x0004 != 0) {
                        if previous_category != (*state).ui.current_category() { invalidate_group_switch(state); }
                        else { invalidate_window(hwnd); }
                    }
                    if (*state).ui.pointer_active() {
                        SetCapture(hwnd);
                        SetTimer(hwnd, POINTER_TIMER_ID, POINTER_SCROLL_MS, None);
                    }
                }
            }
            0
        }
        WM_LBUTTONUP => {
            if !state.is_null() && (*state).ui.settings_active() {
                (*state).ui.settings_pointer_up();
                if GetCapture() == hwnd { ReleaseCapture(); }
                return 0;
            }
            if !state.is_null() && (*state).ui.pointer_active() {
                let (x, y) = point_from_lparam(lparam);
                let drop = (*state).ui.pointer_up(x, y);
                KillTimer(hwnd, POINTER_TIMER_ID);
                ReleaseCapture();
                match drop {
                    Some(ui::PointerDrop::Positions(placements)) => save_desktop_placement(state, &placements),
                    Some(ui::PointerDrop::Category { source, target, item_ids }) =>
                        save_category_transfer(state, &source, &target, &item_ids),
                    None => {}
                }
                invalidate_window(hwnd);
                schedule_hover_frame(state);
            }
            0
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if !state.is_null() { (*state).ui.settings_pointer_up(); }
            if !state.is_null() { cancel_pointer_window(state); }
            0
        }
        WM_DROPFILES => {
            import_dropped_files(state, wparam as HDROP);
            0
        }
        WM_LBUTTONDBLCLK => {
            if !state.is_null() {
                if (*state).ui.modal_active() {
                    return 0;
                }
                cancel_pointer_window(state);
                let (x, y) = point_from_lparam(lparam);
                if let Some(item_id) = (*state).ui.double_click(x, y) {
                    open_item(hwnd, &(*state).app_data, &item_id);
                }
            }
            0
        }
        WM_MOUSEWHEEL => {
            if !state.is_null() {
                if (*state).ui.search_active() {
                    if (*state).ui.search_scroll(wheel_delta_from_wparam(wparam), dialog_client_rect(hwnd)) {
                        invalidate_window(hwnd);
                    }
                    return 0;
                }
                if (*state).ui.settings_active() {
                    if (*state).ui.settings_wheel(wheel_delta_from_wparam(wparam),dialog_client_rect(hwnd)) {
                        invalidate_window(hwnd);
                    }
                    return 0;
                }
                if (*state).ui.modal_active() {
                    return 0;
                }
                let delta = wheel_delta_from_wparam(wparam);
                if (*state).ui.pointer_over_sidebar() {
                    if (*state).ui.sidebar_wheel(delta, (*state).app_data.library.categories.len()) {
                        invalidate_sidebar(state);
                    }
                    return 0;
                }
                // The icon area has no scrollbar: a group that fits on screen
                // hands the wheel to the group rail, and only content that
                // really overflows scrolls first.
                if (*state).ui.wheel(delta) {
                    invalidate_window(hwnd);
                } else if !(*state).ui.pointer_active()
                    && (*state).ui.wheel_category(delta, &(*state).app_data.library) {
                    invalidate_group_switch(state);
                }
            }
            0
        }
        WM_RBUTTONUP => {
            if !state.is_null() {
                if (*state).ui.modal_active() {
                    return 0;
                }
                let (x, y) = point_from_lparam(lparam);
                cancel_pointer_window(state);
                if let Some(category_id) = (*state).ui.category_at(x, y) {
                    show_category_menu(state, &category_id);
                } else if (*state).ui.sidebar_at(x, y) {
                    return 0;
                } else if let Some(item_id) = (*state).ui.item_at(x, y) {
                    if !(*state).ui.is_selected(&item_id) { (*state).ui.select_item(&item_id); }
                    invalidate_window(hwnd);
                    show_item_menu(state, &item_id);
                } else {
                    show_launcher_menu(state);
                }
            }
            0
        }
        WM_TRAYICON => {
            if !state.is_null() {
                match lparam as u32 {
                    WM_LBUTTONUP => toggle_window(hwnd),
                    WM_RBUTTONUP => show_tray_menu(state),
                    _ => {}
                }
            }
            0
        }
        WM_CLOSE => {
            if !state.is_null() && (*state).ui.search_active() {
                close_search_window(state);
            } else if !state.is_null() && (*state).ui.settings_active() {
                close_settings_window(state);
            } else if !state.is_null() && (*state).ui.category_dialog_active() {
                close_category_dialog_window(state);
            } else if !state.is_null() && (*state).ui.modal_active() {
                close_add_dialog_window(state);
            } else if !state.is_null() && (*state).tray_added {
                hide_window(hwnd);
            } else {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            if !state.is_null() {
                cancel_pointer_window(state);
                DragAcceptFiles(hwnd, 0);
                KillTimer(hwnd, PREVIEW_TIMER_ID);
                KillTimer(hwnd, HOVER_TIMER_ID);
                drop((*state).dialog_controls.take());
                drop((*state).category_controls.take());
                drop((*state).search_controls.take());
                if (*state).tray_added {
                    remove_tray_icon(hwnd);
                    (*state).tray_added = false;
                }
                if (*state).hotkey_registered {
                    UnregisterHotKey(hwnd, (*state).hotkey_id);
                    (*state).hotkey_registered = false;
                }
                (*state).search.shutdown();
            }
            PostQuitMessage(0);
            logging::info("app", "shutting down");
            0
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn open_item(hwnd: HWND, app_data: &storage::AppData, item_id: &str) {
    let Some(item) = app_data
        .library
        .items
        .iter()
        .find(|item| item.id == item_id)
    else {
        return;
    };

    if item.kind != "url" && !Path::new(&item.path).exists() {
        show_error(hwnd, "无法打开项目", "文件或文件夹不存在。");
        return;
    }

    let operation = wide("open");
    let target = wide(&item.path);
    let result = ShellExecuteW(
        null_mut(),
        operation.as_ptr(),
        target.as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );

    if result as isize <= 32 {
        show_error(hwnd, "无法打开项目", "系统未能启动该项目。");
    } else {
        hide_window(hwnd);
    }
}

unsafe fn show_error(hwnd: HWND, title: &str, message: &str) {
    let title = wide(title);
    let message = wide(message);
    MessageBoxW(
        hwnd,
        message.as_ptr(),
        title.as_ptr(),
        MB_OK | MB_ICONERROR,
    );
}

fn point_from_lparam(lparam: LPARAM) -> (i32, i32) {
    let value = lparam as u32;
    let x = (value & 0xFFFF) as u16 as i16 as i32;
    let y = ((value >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

fn wheel_delta_from_wparam(wparam: WPARAM) -> i32 {
    ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32
}

fn run() -> Result<(), String> {
    unsafe {
        // The embedded manifest already declares PerMonitorV2 awareness, which
        // makes this call fail harmlessly; it stays as the fallback for builds
        // that run without the resource (for example a stripped test binary).
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            return Err("GetModuleHandleW failed".into());
        }

        let _com = ComApartment::init();

        // A restarted instance is launched before the previous process has
        // finished shutting down. Wait for it to exit so the single-instance
        // mutex below is free instead of waking the instance being replaced.
        if let Some(pid) = parse_restart_wait_pid(std::env::args()) {
            if !wait_for_process_exit(pid, RESTART_WAIT_TIMEOUT_MS) {
                logging::warn("restart", &format!("等待旧实例退出超时（pid={pid}）"));
            }
        }

        let class_name = wide(WINDOW_CLASS);
        let mutex_name = wide(MUTEX_NAME);
        SetLastError(ERROR_SUCCESS);
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if mutex.is_null() {
            return Err("CreateMutexW failed".into());
        }
        let _mutex = OwnedHandle(mutex);

        if GetLastError() == ERROR_ALREADY_EXISTS {
            activate_existing_instance(&class_name);
            return Ok(());
        }

        let app_data = storage::AppData::load()?;

        let title = wide(WINDOW_TITLE);
        let mut window_class: WNDCLASSW = zeroed();
        window_class.style = CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS;
        window_class.lpfnWndProc = Some(window_proc);
        window_class.hInstance = instance;
        window_class.hIcon = app_icon::large();
        window_class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        window_class.lpszClassName = class_name.as_ptr();

        if RegisterClassW(&window_class) == 0 {
            return Err("RegisterClassW failed".into());
        }

        // Cover the monitor under the pointer edge to edge. Creating the window
        // at the final rectangle avoids a visible resize on the first frame.
        let monitor_rect = monitor_rect_at_cursor();
        let width = (monitor_rect.right - monitor_rect.left).max(1);
        let height = (monitor_rect.bottom - monitor_rect.top).max(1);

        let hwnd = CreateWindowExW(
            // Tool window: no taskbar button and no Alt+Tab entry. A launcher
            // covering a whole monitor would otherwise minimise on a taskbar
            // click and desync the Alt+Q visibility toggle.
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            (WS_OVERLAPPEDWINDOW & !WS_MAXIMIZEBOX) | WS_CLIPCHILDREN,
            monitor_rect.left,
            monitor_rect.top,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed".into());
        }

        // The class icon covers the shell surfaces that look at the class;
        // WM_SETICON also sets the per-window icons queried for the window.
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as WPARAM, app_icon::large() as LPARAM);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as WPARAM, app_icon::small() as LPARAM);

        // The launcher starts fullscreen, so the surface stays square and the
        // DWM border line is dropped. F11 switches to a rounded floating window.
        set_window_corners(hwnd, WindowMode::Fullscreen);
        let border = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );

        let launcher_ui = ui::LauncherUi::new(&app_data, GetDpiForWindow(hwnd).max(96));
        let search = search::SearchModule::new(&app_data.paths, app_data.settings.theme.mode == "dark");

        let taskbar_message_name = wide(TASKBAR_CREATED_MESSAGE);
        let mut state = AppState {
            hwnd,
            monitor_rect,
            window_mode: WindowMode::Fullscreen,
            tray_added: false,
            hotkey_registered: false,
            hotkey_id: HOTKEY_ID,
            taskbar_created_message: RegisterWindowMessageW(taskbar_message_name.as_ptr()),
            app_data,
            ui: launcher_ui,
            back_buffer: None,
            scene_buffer: None,
            scene_dirty: true,
            hover_timer_running: false,
            dialog_controls: None,
            category_controls: None,
            search_controls: None,
            search,
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut state as *mut AppState as isize);
        DragAcceptFiles(hwnd, 1);

        state.tray_added = add_tray_icon(hwnd);
        state.hotkey_registered =
            RegisterHotKey(hwnd, state.hotkey_id, state.app_data.settings.hotkey.modifiers | MOD_NOREPEAT,
                state.app_data.settings.hotkey.key) != 0;

        if !state.tray_added {
            logging::warn("tray", "Shell_NotifyIconW 添加托盘图标失败，改为直接显示窗口");
            show_window(hwnd);
        }
        if !state.hotkey_registered {
            logging::warn("hotkey", &format!(
                "RegisterHotKey 注册失败：{}", state.app_data.settings.hotkey.label()
            ));
        }
        logging::info("app", &format!(
            "started version={} pid={} tray_added={} hotkey_registered={}",
            env!("CARGO_PKG_VERSION"), std::process::id(), state.tray_added, state.hotkey_registered
        ));

        SetTimer(hwnd, TIMER_ID, 1000, None);

        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        Ok(())
    }
}

fn main() {
    logging::init();
    if let Err(error) = run() {
        logging::error("startup", &format!("Wind Desktop 启动失败：{error}"));
        #[cfg(debug_assertions)]
        eprintln!("Wind Desktop failed to start: {error}");

        let message = wide(&format!("Wind Desktop 启动失败：\n\n{error}"));
        let caption = wide(WINDOW_TITLE);
        unsafe {
            MessageBoxW(
                null_mut(),
                message.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{colorref_from_hex, hex_from_colorref};

    #[test]
    #[ignore = "measure Windows message pacing separately from parallel rendering tests"]
    fn measure_animation_timer_cadence() {
        use std::ptr::null_mut;
        use std::time::Instant;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
            SetTimer, HWND_MESSAGE, MSG, WM_TIMER,
        };
        unsafe {
            let class = super::wide("STATIC");
            let window = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0,
                HWND_MESSAGE, null_mut(), null_mut(), null_mut());
            assert!(!window.is_null());
            for requested in [16, super::HOVER_FRAME_MS] {
                assert_ne!(SetTimer(window, 1, requested, None), 0);
                let mut previous = None;
                let mut samples = Vec::new();
                while samples.len() < 48 {
                    let mut message: MSG = std::mem::zeroed();
                    assert!(GetMessageW(&mut message, window, 0, 0) > 0);
                    if message.message == WM_TIMER {
                        let now = Instant::now();
                        if let Some(previous) = previous {
                            samples.push(now.duration_since(previous).as_secs_f64()*1000.0);
                        }
                        previous = Some(now);
                    } else { DispatchMessageW(&message); }
                }
                KillTimer(window, 1);
                samples.sort_by(f64::total_cmp);
                println!("animation_timer requested={requested} ms: median {:.2} ms, p95 {:.2} ms",
                    samples[24], samples[45]);
            }
            DestroyWindow(window);
        }
    }

    #[test]
    fn batch_item_ids_are_unique_even_when_the_clock_has_low_resolution() {
        let ids: std::collections::HashSet<_> = (0..1000).map(|_| super::new_item_id()).collect();
        assert_eq!(ids.len(), 1000);
    }

    #[test]
    fn colorref_round_trip_preserves_rgb() {
        for color in ["#ef4444", "#3b82f6", "#10b981", "#64748b"] {
            let colorref = colorref_from_hex(color).expect("valid color");
            assert_eq!(hex_from_colorref(colorref), color);
        }
    }

    #[test]
    fn monitor_rect_at_cursor_always_covers_an_area() {
        let rect = super::monitor_rect_at_cursor();
        assert!(rect.right > rect.left, "monitor width must be positive");
        assert!(rect.bottom > rect.top, "monitor height must be positive");
    }

    #[test]
    fn links_the_application_icon_resource() {
        // Guards the whole chain: build.rs rasterises assets/app-icon.svg, the
        // resource compiler links it as id 1, and app_icon asks for that id.
        assert!(
            !super::app_icon::large().is_null(),
            "large app icon resource is missing"
        );
        assert!(
            !super::app_icon::small().is_null(),
            "small app icon resource is missing"
        );
    }

    #[test]
    fn restart_wait_pid_is_parsed_from_the_command_line() {
        let args = ["wind-desktop.exe", "--restart-wait-pid=4242"].map(String::from);
        assert_eq!(super::parse_restart_wait_pid(args), Some(4242));

        let args = ["wind-desktop.exe", "--restart-wait-pid=not-a-pid"].map(String::from);
        assert_eq!(super::parse_restart_wait_pid(args), None);

        let args = ["wind-desktop.exe"].map(String::from);
        assert_eq!(super::parse_restart_wait_pid(args), None);
    }

    #[test]
    fn restart_waits_for_the_previous_process_to_exit() {
        assert!(!super::wait_for_process_exit(std::process::id(), 10));
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit", "0"])
            .spawn()
            .expect("spawn cmd");
        let pid = child.id();
        assert!(super::wait_for_process_exit(pid, 5_000));
        let _ = child.wait();
    }
}
