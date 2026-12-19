use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT,
};

use crate::search::model::SearchHotkey;

/// Search hotkeys use ids 2/3, alternating so a replacement can be reserved
/// before the active shortcut is released. The launcher owns id 1.
pub const HOTKEY_ID_A: i32 = 2;
pub const HOTKEY_ID_B: i32 = 3;

pub fn register_initial(hwnd: HWND, hotkey: &SearchHotkey) -> Option<i32> {
    if unsafe {
        RegisterHotKey(
            hwnd,
            HOTKEY_ID_A,
            hotkey.modifiers | MOD_NOREPEAT,
            hotkey.key,
        )
    } != 0
    {
        Some(HOTKEY_ID_A)
    } else {
        None
    }
}

/// Reserves `hotkey` under the alternate id without touching the active
/// shortcut. The caller commits after the settings were written, or cancels
/// the reservation when saving fails.
pub fn reserve(hwnd: HWND, current_id: i32, hotkey: &SearchHotkey) -> Result<i32, String> {
    let next_id = if current_id == HOTKEY_ID_A {
        HOTKEY_ID_B
    } else {
        HOTKEY_ID_A
    };
    let registered = unsafe {
        RegisterHotKey(
            hwnd,
            next_id,
            hotkey.modifiers | MOD_NOREPEAT,
            hotkey.key,
        )
    } != 0;
    if !registered {
        return Err(format!("热键 {} 已被占用，请换一个组合。", hotkey.label()));
    }
    Ok(next_id)
}

/// Releases the previous shortcut after `next_id` became the active one.
pub fn commit(hwnd: HWND, previous_id: i32, previous_registered: bool, next_id: i32) {
    if previous_registered && previous_id != next_id {
        unsafe { UnregisterHotKey(hwnd, previous_id) };
    }
}

pub fn unregister(hwnd: HWND, id: i32) {
    if !hwnd.is_null() {
        unsafe { UnregisterHotKey(hwnd, id) };
    }
}
