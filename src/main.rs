#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod models;
mod shell_icons;
mod storage;
mod ui;

use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE, HWND,
    LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, InvalidateRect, SelectObject, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SetFocus, UnregisterHotKey, MOD_ALT, MOD_NOREPEAT, VK_ESCAPE, VK_Q, VK_RETURN,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, IsWindowVisible, LoadCursorW, LoadIconW, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, ShowWindow, TrackPopupMenu, TranslateMessage, CS_DBLCLKS,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW, IDI_APPLICATION, MB_ICONERROR, MB_OK,
    MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW, SW_SHOWNORMAL,
    TPM_NONOTIFY, TPM_RIGHTBUTTON, TPM_RETURNCMD, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY,
    WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NULL, WM_PAINT, WM_RBUTTONUP, WM_SIZE, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

const TIMER_ID: usize = 1;
const HOTKEY_ID: i32 = 1;
const TRAY_ICON_ID: u32 = 1;
const WINDOW_CLASS: &str = "WindDesktop.Rust.Window";
const WINDOW_TITLE: &str = "Wind Desktop";
const MUTEX_NAME: &str = "Local\\WindDesktop.Rust.SingleInstance";
const TASKBAR_CREATED_MESSAGE: &str = "TaskbarCreated";
const WM_APP: u32 = 0x8000;
const WM_TRAYICON: u32 = WM_APP + 1;
const WM_SHOW_INSTANCE: u32 = WM_APP + 2;
const ID_TRAY_TOGGLE: usize = 1001;
const ID_TRAY_EXIT: usize = 1002;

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

struct AppState {
    hwnd: HWND,
    tray_added: bool,
    hotkey_registered: bool,
    taskbar_created_message: u32,
    app_data: storage::AppData,
    ui: ui::LauncherUi,
    back_buffer: Option<BackBuffer>,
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

fn scale_px(value: i32, dpi: u32) -> i32 {
    (value as f64 * dpi as f64 / 96.0).round() as i32
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn show_window(hwnd: HWND) {
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
    SetFocus(hwnd);
}

unsafe fn hide_window(hwnd: HWND) {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if !state.is_null() {
        (*state).back_buffer = None;
        (*state).ui.release_resources();
    }
    ShowWindow(hwnd, SW_HIDE);
}

unsafe fn toggle_window(hwnd: HWND) {
    if IsWindowVisible(hwnd) != 0 {
        hide_window(hwnd);
    } else {
        show_window(hwnd);
    }
}

unsafe fn add_tray_icon(hwnd: HWND) -> bool {
    let icon = LoadIconW(null_mut(), IDI_APPLICATION);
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
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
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
        ID_TRAY_EXIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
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
                    .unwrap_or(true);
                if recreate {
                    (*state).back_buffer = BackBuffer::ensure(hdc, width, height);
                }
                if let Some(buffer) = (*state).back_buffer.as_ref() {
                    (*state).ui.paint(buffer.hdc, client, &(*state).app_data);
                    BitBlt(
                        hdc,
                        0,
                        0,
                        width,
                        height,
                        buffer.hdc,
                        0,
                        0,
                        SRCCOPY,
                    );
                } else {
                    (*state).ui.paint(hdc, client, &(*state).app_data);
                }
            }
            EndPaint(hwnd, &paint);
            0
        }
        WM_TIMER if wparam == TIMER_ID => {
            if !state.is_null()
                && IsWindowVisible(hwnd) != 0
                && (*state).ui.clock_minute_changed()
            {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_HOTKEY if wparam == HOTKEY_ID as usize => {
            toggle_window(hwnd);
            0
        }
        WM_SHOW_INSTANCE => {
            show_window(hwnd);
            0
        }
        WM_KEYDOWN => {
            if !state.is_null() {
                match wparam as u16 {
                    VK_ESCAPE => {
                        hide_window(hwnd);
                    }
                    VK_RETURN => {
                        let selected = (*state).ui.selected_item().map(str::to_owned);
                        if let Some(item_id) = selected {
                            open_item(hwnd, &(*state).app_data, &item_id);
                        }
                    }
                    _ => {}
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if !state.is_null() {
                let (x, y) = point_from_lparam(lparam);
                if (*state).ui.mouse_move(x, y) {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !state.is_null() {
                let (x, y) = point_from_lparam(lparam);
                if (*state).ui.click(x, y) {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            if !state.is_null() {
                let (x, y) = point_from_lparam(lparam);
                if let Some(item_id) = (*state).ui.double_click(x, y) {
                    open_item(hwnd, &(*state).app_data, &item_id);
                }
            }
            0
        }
        WM_MOUSEWHEEL => {
            if !state.is_null() {
                let delta = wheel_delta_from_wparam(wparam);
                if (*state).ui.wheel(delta) {
                    InvalidateRect(hwnd, null(), 0);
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
            if !state.is_null() && (*state).tray_added {
                hide_window(hwnd);
            } else {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            if !state.is_null() {
                if (*state).tray_added {
                    remove_tray_icon(hwnd);
                    (*state).tray_added = false;
                }
                if (*state).hotkey_registered {
                    UnregisterHotKey(hwnd, HOTKEY_ID);
                    (*state).hotkey_registered = false;
                }
            }
            PostQuitMessage(0);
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
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let system_dpi = GetDpiForSystem().max(96);

        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            return Err("GetModuleHandleW failed".into());
        }

        let _com = ComApartment::init();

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
        let launcher_ui = ui::LauncherUi::new(&app_data, system_dpi);

        let title = wide(WINDOW_TITLE);
        let mut window_class: WNDCLASSW = zeroed();
        window_class.style = CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS;
        window_class.lpfnWndProc = Some(window_proc);
        window_class.hInstance = instance;
        window_class.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        window_class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        window_class.lpszClassName = class_name.as_ptr();

        if RegisterClassW(&window_class) == 0 {
            return Err("RegisterClassW failed".into());
        }

        let screen_width = GetSystemMetrics(SM_CXSCREEN);
        let screen_height = GetSystemMetrics(SM_CYSCREEN);
        let width_margin = scale_px(300, system_dpi);
        let height_margin = scale_px(240, system_dpi);
        let width = (screen_width - width_margin).clamp(
            scale_px(760, system_dpi),
            scale_px(1200, system_dpi),
        );
        let height = (screen_height - height_margin).clamp(
            scale_px(520, system_dpi),
            scale_px(820, system_dpi),
        );
        let x = (screen_width - width) / 2;
        let y = (screen_height - height) / 2;

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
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

        let taskbar_message_name = wide(TASKBAR_CREATED_MESSAGE);
        let mut state = AppState {
            hwnd,
            tray_added: false,
            hotkey_registered: false,
            taskbar_created_message: RegisterWindowMessageW(taskbar_message_name.as_ptr()),
            app_data,
            ui: launcher_ui,
            back_buffer: None,
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut state as *mut AppState as isize);

        state.tray_added = add_tray_icon(hwnd);
        state.hotkey_registered =
            RegisterHotKey(hwnd, HOTKEY_ID, MOD_ALT | MOD_NOREPEAT, VK_Q as u32) != 0;

        if !state.tray_added {
            show_window(hwnd);
        }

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
    if let Err(error) = run() {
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
