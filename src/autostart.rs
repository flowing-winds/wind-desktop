//! Current-user startup registration. The Run entry is the source of truth;
//! importing or resetting desktop settings never changes Windows startup.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ,
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "WindDesktop.Rust";
const MAX_COMMAND_UNITS: usize = 260;

struct RegistryKey(HKEY);

impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0); }
    }
}

fn registry_error(action: &str, status: u32) -> String {
    format!("{action}：{}", std::io::Error::from_raw_os_error(status as i32))
}

fn open_key(path: &str, access: u32, create: bool) -> Result<Option<RegistryKey>, String> {
    let path = crate::ui::wide(path);
    let mut key = null_mut();
    let status = unsafe {
        if create {
            RegCreateKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, null(), 0, access,
                null(), &mut key, null_mut())
        } else {
            RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &mut key)
        }
    };
    match status {
        ERROR_SUCCESS => Ok(Some(RegistryKey(key))),
        ERROR_FILE_NOT_FOUND if !create => Ok(None),
        _ => Err(registry_error("无法打开 Windows 启动项", status)),
    }
}

fn read_command(path: &str, name: &str) -> Result<Option<Vec<u16>>, String> {
    let Some(key) = open_key(path, KEY_QUERY_VALUE, false)? else { return Ok(None); };
    let name = crate::ui::wide(name);
    let mut bytes = 0;
    let status = unsafe {
        RegGetValueW(key.0, null(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), &mut bytes)
    };
    if status == ERROR_FILE_NOT_FOUND { return Ok(None); }
    if status != ERROR_SUCCESS { return Err(registry_error("无法读取 Windows 启动项", status)); }
    if bytes > 4096 || bytes % 2 != 0 { return Err("Windows 启动项的内容无效。".into()); }
    let mut command = vec![0u16; (bytes as usize / 2).max(1)];
    let status = unsafe {
        RegGetValueW(key.0, null(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(),
            command.as_mut_ptr().cast(), &mut bytes)
    };
    if status == ERROR_FILE_NOT_FOUND { return Ok(None); }
    if status != ERROR_SUCCESS { return Err(registry_error("无法读取 Windows 启动项", status)); }
    command.truncate(command.iter().position(|unit| *unit == 0).unwrap_or(command.len()));
    Ok(Some(command))
}

fn write_command(path: &str, name: &str, command: Option<&[u16]>) -> Result<(), String> {
    let Some(key) = open_key(path, KEY_SET_VALUE, command.is_some())? else { return Ok(()); };
    let name = crate::ui::wide(name);
    let status = unsafe {
        match command {
            Some(command) => RegSetValueExW(key.0, name.as_ptr(), 0, REG_SZ,
                command.as_ptr().cast(), (command.len() * 2) as u32),
            None => RegDeleteValueW(key.0, name.as_ptr()),
        }
    };
    if status == ERROR_SUCCESS || (command.is_none() && status == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(registry_error("无法更新 Windows 启动项", status))
    }
}

fn command_for_exe(path: &Path) -> Result<Vec<u16>, String> {
    let path: Vec<u16> = path.as_os_str().encode_wide().collect();
    if path.is_empty() || path.iter().any(|unit| matches!(*unit, 0 | 34)) {
        return Err("应用程序路径无效。".into());
    }
    if path.len() + 2 > MAX_COMMAND_UNITS {
        return Err("应用程序路径过长，请将 Wind Desktop 移到较短的路径后重试。".into());
    }
    let mut command = Vec::with_capacity(path.len() + 3);
    command.push(34);
    command.extend(path);
    command.extend([34, 0]);
    Ok(command)
}

fn command_matches(actual: &[u16], expected: &[u16]) -> bool {
    let ascii_lower = |unit: &u16| if (65..=90).contains(unit) { *unit + 32 } else { *unit };
    actual.len() + 1 == expected.len()
        && actual.iter().map(ascii_lower).eq(expected[..expected.len() - 1].iter().map(ascii_lower))
}

pub fn is_enabled() -> Result<bool, String> {
    let Some(command) = read_command(RUN_KEY, VALUE_NAME)? else { return Ok(false); };
    let executable = std::env::current_exe().map_err(|error| format!("无法获取应用程序路径：{error}"))?;
    Ok(command_matches(&command, &command_for_exe(&executable)?))
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let executable = std::env::current_exe().map_err(|error| format!("无法获取应用程序路径：{error}"))?;
        write_command(RUN_KEY, VALUE_NAME, Some(&command_for_exe(&executable)?))?;
    } else {
        write_command(RUN_KEY, VALUE_NAME, None)?;
    }
    if is_enabled()? != enabled { return Err("Windows 启动项已被其他程序更改，请重试。".into()); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    #[test]
    fn startup_command_preserves_unicode_spaces_and_quotes_the_executable() {
        let command = command_for_exe(Path::new("C:\\应用程序\\Wind Desktop\\WindDesktop.exe")).unwrap();
        assert_eq!(command.last(), Some(&0));
        assert_eq!(String::from_utf16(&command[..command.len() - 1]).unwrap(),
            "\"C:\\应用程序\\Wind Desktop\\WindDesktop.exe\"");
        let actual = crate::ui::wide("\"c:\\应用程序\\wind desktop\\winddesktop.exe\"");
        assert!(command_matches(&actual[..actual.len() - 1], &command));
        let old = crate::ui::wide("\"C:\\old.exe\"");
        assert!(!command_matches(&old[..old.len() - 1], &command));
        assert!(command_for_exe(Path::new(&format!("C:\\{}\\WindDesktop.exe", "a".repeat(260)))).is_err());
    }

    #[test]
    fn registration_round_trip_is_idempotent_without_touching_the_run_key() {
        struct TestKey(String);
        impl Drop for TestKey {
            fn drop(&mut self) {
                let path = crate::ui::wide(&self.0);
                unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr()); }
            }
        }
        let key = TestKey(format!("Software\\WindDesktop.Autostart.Test-{}", std::process::id()));
        let command = command_for_exe(Path::new("C:\\中文 path\\WindDesktop.exe")).unwrap();
        assert_eq!(read_command(&key.0, VALUE_NAME).unwrap(), None);
        for _ in 0..2 {
            write_command(&key.0, VALUE_NAME, Some(&command)).unwrap();
            let actual = read_command(&key.0, VALUE_NAME).unwrap().unwrap();
            assert!(command_matches(&actual, &command));
        }
        for _ in 0..2 {
            write_command(&key.0, VALUE_NAME, None).unwrap();
            assert_eq!(read_command(&key.0, VALUE_NAME).unwrap(), None);
        }
    }
}
