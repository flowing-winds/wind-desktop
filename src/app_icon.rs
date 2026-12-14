//! The application icon embedded by `build.rs`.
//!
//! `build.rs` rasterises `assets/app-icon.svg` into a multi-resolution ICO and
//! links it as resource id 1, so the exe file, the window class and the
//! notification area all read the same icon instead of the Windows default.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadImageW, IMAGE_ICON, LR_SHARED, SM_CXICON, SM_CXSMICON, SM_CYICON,
    SM_CYSMICON,
};

/// Resource id of the icon written by `build.rs` (`1 ICON "app-icon.ico"`).
pub const APP_ICON_ID: u16 = 1;

/// Large icon: the window class icon and `WM_SETICON`/`ICON_BIG`.
pub fn large() -> HANDLE {
    unsafe { load(GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)) }
}

/// Small icon: the notification area and `WM_SETICON`/`ICON_SMALL`.
pub fn small() -> HANDLE {
    unsafe { load(GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) }
}

/// Asks the shell for the icon frame that matches `width` x `height`.
///
/// `LR_SHARED` keeps one handle per size for the lifetime of the process, so
/// repeated tray setup and window creation neither leak nor need destroying.
unsafe fn load(width: i32, height: i32) -> HANDLE {
    let instance = GetModuleHandleW(null());
    if instance.is_null() {
        return null_mut();
    }
    // MAKEINTRESOURCEW: ids below 0x10000 travel in the pointer slot.
    let name = APP_ICON_ID as usize as *const u16;
    LoadImageW(instance, name, IMAGE_ICON, width, height, LR_SHARED)
}
