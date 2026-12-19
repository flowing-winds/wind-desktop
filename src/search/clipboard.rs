use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::slice;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId,
};

const CF_UNICODETEXT: u32 = 13;
const VK_CONTROL_KEY: u16 = 0x11;
const VK_C_KEY: u16 = 0x43;

/// Copies the current selection of the foreground window (one synthetic
/// Ctrl+C) and returns it as a single line. Returns `None` when there is no
/// selection, the foreground window is ours, or the clipboard does not change
/// within 250 ms.
pub fn grab_selected_text() -> Option<String> {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(foreground, &mut pid);
        if pid == std::process::id() {
            return None;
        }
        let before = GetClipboardSequenceNumber();
        send_ctrl_c();
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline {
            if GetClipboardSequenceNumber() != before {
                let text = read_clipboard_text()?;
                let collapsed = text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                return (!collapsed.is_empty()).then_some(collapsed);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

fn key_input(vk: u16, key_up: bool) -> INPUT {
    let mut input: INPUT = unsafe { zeroed() };
    input.r#type = INPUT_KEYBOARD;
    input.Anonymous.ki = KEYBDINPUT {
        wVk: vk,
        wScan: 0,
        dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
        time: 0,
        dwExtraInfo: 0,
    };
    input
}

fn send_input(input: &INPUT) {
    unsafe {
        SendInput(1, input, size_of::<INPUT>() as i32);
    }
}

fn send_ctrl_c() {
    let ctrl_down = key_input(VK_CONTROL_KEY, false);
    let c_down = key_input(VK_C_KEY, false);
    let c_up = key_input(VK_C_KEY, true);
    let ctrl_up = key_input(VK_CONTROL_KEY, true);
    send_input(&ctrl_down);
    std::thread::sleep(Duration::from_millis(15));
    send_input(&c_down);
    std::thread::sleep(Duration::from_millis(20));
    send_input(&c_up);
    std::thread::sleep(Duration::from_millis(15));
    send_input(&ctrl_up);
}

unsafe fn read_clipboard_text() -> Option<String> {
    for _ in 0..6 {
        if OpenClipboard(null_mut()) != 0 {
            let handle = GetClipboardData(CF_UNICODETEXT);
            let result = if handle.is_null() {
                None
            } else {
                read_handle_text(handle)
            };
            CloseClipboard();
            return result;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    None
}

unsafe fn read_handle_text(handle: HANDLE) -> Option<String> {
    let pointer = GlobalLock(handle) as *const u16;
    if pointer.is_null() {
        return None;
    }
    let length = (0usize..)
        .take_while(|index| *pointer.add(*index) != 0)
        .count();
    let text = String::from_utf16_lossy(slice::from_raw_parts(pointer, length));
    GlobalUnlock(handle);
    Some(text)
}
