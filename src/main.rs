#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod models;
mod storage;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Duration;

use chrono::Local;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE, HWND,
    LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, DT_CENTER, DT_SINGLELINE,
    DT_VCENTER, EndPaint, FillRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor,
    UpdateWindow, PAINTSTRUCT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_NOREPEAT, VK_Q,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, IsWindowVisible, LoadCursorW, LoadIconW, MessageBoxW, PostMessageW,
    PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    ShowWindow, TrackPopupMenu, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW,
    IDI_APPLICATION, MB_ICONERROR, MB_OK, MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SW_HIDE, SW_SHOW,
    TPM_NONOTIFY, TPM_RIGHTBUTTON, TPM_RETURNCMD, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY,
    WM_LBUTTONUP, WM_NULL, WM_PAINT, WM_RBUTTONUP, WM_SIZE, WM_TIMER, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};

const TIMER_ID: usize = 1;
const HOTKEY_ID: i32 = 1;
const TRAY_ICON_ID: u32 = 1;
const WINDOW_CLASS: &str = "WindDesktop.Rust.Window";
const WINDOW_TITLE: &str = "Wind Desktop";
const MUTEX_NAME: &str = "Local\\WindDesktop.Rust.SingleInstance";
const TASKBAR_CREATED_MESSAGE: &str = "TaskbarCreated";
const TRANSPARENT: i32 = 1;
const WM_APP: u32 = 0x8000;
const WM_TRAYICON: u32 = WM_APP + 1;
const WM_SHOW_INSTANCE: u32 = WM_APP + 2;
const ID_TRAY_TOGGLE: usize = 1001;
const ID_TRAY_EXIT: usize = 1002;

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
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | ((green as u32) << 8) | ((blue as u32) << 16)
}

unsafe fn create_font(height: i32, weight: i32, face: &[u16]) -> *mut c_void {
    CreateFontW(
        -height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    )
}

unsafe fn draw_text(
    hdc: *mut c_void,
    font: *mut c_void,
    text: &str,
    mut rect: RECT,
    color: u32,
) {
    let previous = SelectObject(hdc, font);
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, color);
    let mut buffer: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    DrawTextW(
        hdc,
        buffer.as_mut_ptr(),
        -1,
        &mut rect,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    SelectObject(hdc, previous);
}

unsafe fn show_window(hwnd: HWND) {
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

unsafe fn toggle_window(hwnd: HWND) {
    if IsWindowVisible(hwnd) != 0 {
        ShowWindow(hwnd, SW_HIDE);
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
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);

            let background = CreateSolidBrush(rgb(15, 23, 42));
            FillRect(hdc, &client, background);
            DeleteObject(background);

            let now = Local::now();
            let clock = now.format("%H:%M:%S").to_string();
            let date = now.format("%Y-%m-%d").to_string();
            let height = (client.bottom - client.top).max(1);
            let clock_size = (height / 3).clamp(56, 144);
            let date_size = (height / 16).clamp(20, 34);

            let clock_face = wide("Segoe UI");
            let date_face = wide("Microsoft YaHei UI");
            let clock_font = create_font(clock_size, 700, &clock_face);
            let date_font = create_font(date_size, 400, &date_face);

            let clock_rect = RECT {
                left: 0,
                top: height * 31 / 100,
                right: client.right,
                bottom: height * 73 / 100,
            };
            let date_rect = RECT {
                left: 0,
                top: height * 72 / 100,
                right: client.right,
                bottom: height * 84 / 100,
            };
            draw_text(hdc, clock_font, &clock, clock_rect, rgb(226, 232, 240));
            draw_text(hdc, date_font, &date, date_rect, rgb(148, 163, 184));

            DeleteObject(clock_font);
            DeleteObject(date_font);
            EndPaint(hwnd, &paint);
            0
        }
        WM_TIMER if wparam == TIMER_ID => {
            if IsWindowVisible(hwnd) != 0 {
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
                ShowWindow(hwnd, SW_HIDE);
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

fn run() -> Result<(), String> {
    unsafe {
        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            return Err("GetModuleHandleW failed".into());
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

        let _app_data = storage::AppData::load()?;

        let title = wide(WINDOW_TITLE);
        let mut window_class: WNDCLASSW = zeroed();
        window_class.style = CS_HREDRAW | CS_VREDRAW;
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
        let width = (screen_width - 160).clamp(560, 820);
        let height = (screen_height - 180).clamp(380, 520);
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
