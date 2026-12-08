#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::mem::zeroed;
use std::ptr::{null, null_mut};

use chrono::Local;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, DT_CENTER, DT_SINGLELINE,
    DT_VCENTER, EndPaint, FillRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor,
    UpdateWindow, PAINTSTRUCT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, GetSystemMetrics,
    LoadCursorW, PostQuitMessage, RegisterClassW, SetTimer, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, IDC_ARROW, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_DESTROY, WM_ERASEBKGND, WM_PAINT,
    WM_SIZE, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

const TIMER_ID: usize = 1;
const WINDOW_CLASS: &str = "WindDesktop.Rust.Window";
const WINDOW_TITLE: &str = "Wind Desktop";
const TRANSPARENT: i32 = 1;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | ((green as u32) << 8) | ((blue as u32) << 16)
}

unsafe fn create_font(height: i32, weight: i32, face: &[u16]) -> *mut std::ffi::c_void {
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
    hdc: *mut std::ffi::c_void,
    font: *mut std::ffi::c_void,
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

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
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
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_ERASEBKGND => 1,
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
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
        let title = wide(WINDOW_TITLE);
        let mut window_class: WNDCLASSW = zeroed();
        window_class.style = CS_HREDRAW | CS_VREDRAW;
        window_class.lpfnWndProc = Some(window_proc);
        window_class.hInstance = instance;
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

        SetTimer(hwnd, TIMER_ID, 1000, None);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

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
        eprintln!("Wind Desktop failed to start: {error}");
        std::process::exit(1);
    }
}
