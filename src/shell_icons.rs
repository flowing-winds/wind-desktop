use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromHICON, GdipDisposeImage, GdipGetImageHeight, GdipGetImageWidth, GpBitmap,
    GpImage,
};

use crate::models::Item;

const CACHE_LIMIT: usize = 24;
const MAX_ICON_PIXELS: i32 = 256;
const CLSCTX_INPROC_SERVER: u32 = 1;
const STGM_READ: u32 = 0;
const SLGP_RAWPATH: u32 = 0x0000_0004;
const SHGFI_ICON: u32 = 0x0000_0100;
const SHGFI_USEFILEATTRIBUTES: u32 = 0x0000_0010;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

const CLSID_SHELL_LINK: Guid = Guid {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: Guid = Guid {
    data1: 0x0002_14f9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: Guid = Guid {
    data1: 0x0000_010b,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

type HIcon = *mut c_void;

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct ShFileInfoW {
    h_icon: HIcon,
    _icon_index: i32,
    _attributes: u32,
    _display_name: [u16; 260],
    _type_name: [u16; 80],
}

#[link(name = "shell32")]
#[allow(non_snake_case)]
extern "system" {
    fn SHGetFileInfoW(
        path: *const u16,
        file_attributes: u32,
        file_info: *mut ShFileInfoW,
        file_info_size: u32,
        flags: u32,
    ) -> usize;
}

#[link(name = "user32")]
#[allow(non_snake_case)]
extern "system" {
    fn DestroyIcon(icon: HIcon) -> i32;
    fn PrivateExtractIconsW(
        file_name: *const u16,
        icon_index: i32,
        icon_width: i32,
        icon_height: i32,
        icons: *mut HIcon,
        icon_ids: *mut u32,
        icon_count: u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "ole32")]
#[allow(non_snake_case)]
extern "system" {
    fn CoCreateInstance(
        class_id: *const Guid,
        outer: *mut c_void,
        class_context: u32,
        interface_id: *const Guid,
        interface: *mut *mut c_void,
    ) -> i32;
}

#[derive(Clone, Copy)]
pub struct ShellIcon {
    pub image: *mut GpImage,
    pub width: i32,
    pub height: i32,
}

struct CachedIcon {
    image: *mut GpImage,
    width: i32,
    height: i32,
}

impl CachedIcon {
    fn from_image(image: *mut GpImage) -> Option<Self> {
        if image.is_null() {
            return None;
        }
        let mut width = 0u32;
        let mut height = 0u32;
        if unsafe { GdipGetImageWidth(image, &mut width) } != 0
            || unsafe { GdipGetImageHeight(image, &mut height) } != 0
            || width == 0
            || height == 0
        {
            unsafe { GdipDisposeImage(image) };
            return None;
        }
        Some(Self {
            image,
            width: width.min(i32::MAX as u32) as i32,
            height: height.min(i32::MAX as u32) as i32,
        })
    }

    fn render(&self) -> ShellIcon {
        ShellIcon {
            image: self.image,
            width: self.width,
            height: self.height,
        }
    }
}

impl Drop for CachedIcon {
    fn drop(&mut self) {
        if !self.image.is_null() {
            unsafe { GdipDisposeImage(self.image) };
            self.image = null_mut();
        }
    }
}

pub struct ShellIconCache {
    entries: HashMap<String, Option<CachedIcon>>,
    order: VecDeque<String>,
    limit: usize,
}

impl ShellIconCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            limit: CACHE_LIMIT,
        }
    }

    pub fn icon_for(&mut self, item: &Item, target_px: i32) -> Option<ShellIcon> {
        if item.kind == "url" {
            return None;
        }

        let target_px = normalize_icon_pixels(target_px);
        let key = icon_cache_key(item, target_px);
        match self.entries.get(&key) {
            Some(Some(icon)) => return Some(icon.render()),
            Some(None) => return None,
            None => {}
        }

        let loaded = load_icon(item, target_px);
        let rendered = loaded.as_ref().map(CachedIcon::render);
        self.insert(key, loaded);
        rendered
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    fn insert(&mut self, key: String, icon: Option<CachedIcon>) {
        while self.entries.len() >= self.limit {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, icon);
    }
}

fn normalize_icon_pixels(value: i32) -> i32 {
    let rounded = ((value.clamp(32, MAX_ICON_PIXELS) + 15) / 16) * 16;
    rounded.clamp(64, MAX_ICON_PIXELS)
}

fn icon_cache_key(item: &Item, target_px: i32) -> String {
    let kind = if item.kind == "folder" { "folder" } else { "file" };
    let path = item.path.replace('/', "\\").to_lowercase();
    format!("{kind}:{path}:{target_px}")
}

fn load_icon(item: &Item, target_px: i32) -> Option<CachedIcon> {
    if item.kind == "folder" {
        return shell_file_icon(&item.path, true);
    }

    let extension = Path::new(&item.path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "exe" | "com" | "ico" | "dll" => extract_icon_file(&item.path, 0, target_px),
        "lnk" => shortcut_icon(&item.path, target_px)
            .or_else(|| shell_file_icon(&item.path, false)),
        _ => shell_file_icon(&item.path, false),
    }
}

fn extract_icon_file(path: &str, icon_index: i32, target_px: i32) -> Option<CachedIcon> {
    let path = wide(path);
    let mut icon = null_mut();
    let mut icon_id = 0u32;
    let count = unsafe {
        PrivateExtractIconsW(
            path.as_ptr(),
            icon_index.max(0),
            target_px,
            target_px,
            &mut icon,
            &mut icon_id,
            1,
            0,
        )
    };
    if count == 0 || icon.is_null() {
        return None;
    }
    hicon_to_icon(icon)
}

fn shortcut_icon(path: &str, target_px: i32) -> Option<CachedIcon> {
    let (icon_path, icon_index) = unsafe { resolve_shortcut_icon(path) }?;
    extract_icon_file(&icon_path, icon_index, target_px)
}

unsafe fn resolve_shortcut_icon(path: &str) -> Option<(String, i32)> {
    let mut shell_link = null_mut();
    let create_result = CoCreateInstance(
        &CLSID_SHELL_LINK,
        null_mut(),
        CLSCTX_INPROC_SERVER,
        &IID_ISHELL_LINK_W,
        &mut shell_link,
    );
    if create_result < 0 || shell_link.is_null() {
        return None;
    }

    let vtable = *(shell_link as *const *const usize);
    if vtable.is_null() {
        return None;
    }

    let query_interface: unsafe extern "system" fn(
        *mut c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = std::mem::transmute(*vtable);
    let get_path: unsafe extern "system" fn(
        *mut c_void,
        *mut u16,
        i32,
        *mut c_void,
        u32,
    ) -> i32 = std::mem::transmute(*vtable.add(3));
    let get_icon_location: unsafe extern "system" fn(
        *mut c_void,
        *mut u16,
        i32,
        *mut i32,
    ) -> i32 = std::mem::transmute(*vtable.add(16));

    let mut persist_file = null_mut();
    let query_result =
        query_interface(shell_link, &IID_IPERSIST_FILE, &mut persist_file);
    if query_result < 0 || persist_file.is_null() {
        release_com(shell_link);
        return None;
    }

    let persist_vtable = *(persist_file as *const *const usize);
    if persist_vtable.is_null() {
        release_com(persist_file);
        release_com(shell_link);
        return None;
    }
    let load: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32 =
        std::mem::transmute(*persist_vtable.add(5));
    let path_wide = wide(path);
    let load_result = load(persist_file, path_wide.as_ptr(), STGM_READ);
    if load_result < 0 {
        release_com(persist_file);
        release_com(shell_link);
        return None;
    }

    let mut target_buffer = [0u16; 1024];
    let mut icon_buffer = [0u16; 1024];
    let mut icon_index = 0i32;
    let path_result = get_path(
        shell_link,
        target_buffer.as_mut_ptr(),
        target_buffer.len() as i32,
        null_mut(),
        SLGP_RAWPATH,
    );
    let icon_result = get_icon_location(
        shell_link,
        icon_buffer.as_mut_ptr(),
        icon_buffer.len() as i32,
        &mut icon_index,
    );

    release_com(persist_file);
    release_com(shell_link);

    let target = if path_result >= 0 {
        expand_environment(&wide_to_string(&target_buffer))
    } else {
        String::new()
    };
    let icon_location = if icon_result >= 0 {
        expand_environment(&wide_to_string(&icon_buffer))
    } else {
        String::new()
    };

    let icon_source = if !icon_location.is_empty() && Path::new(&icon_location).exists() {
        icon_location
    } else if !target.is_empty() && Path::new(&target).exists() {
        target
    } else {
        return None;
    };
    Some((icon_source, icon_index))
}

unsafe fn release_com(value: *mut c_void) {
    if value.is_null() {
        return;
    }
    let vtable = *(value as *const *const usize);
    if vtable.is_null() {
        return;
    }
    let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtable.add(2));
    release(value);
}

fn shell_file_icon(path: &str, is_dir: bool) -> Option<CachedIcon> {
    let target = if path.trim().is_empty() {
        if is_dir { "C:\\" } else { "file.bin" }
    } else {
        path
    };
    let flags = if Path::new(target).exists() {
        SHGFI_ICON
    } else {
        SHGFI_ICON | SHGFI_USEFILEATTRIBUTES
    };
    let attributes = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let target = wide(target);
    let mut info: ShFileInfoW = unsafe { std::mem::zeroed() };
    let result = unsafe {
        SHGetFileInfoW(
            target.as_ptr(),
            attributes,
            &mut info,
            std::mem::size_of::<ShFileInfoW>() as u32,
            flags,
        )
    };
    if result == 0 || info.h_icon.is_null() {
        return None;
    }
    hicon_to_icon(info.h_icon)
}

fn hicon_to_icon(icon: HIcon) -> Option<CachedIcon> {
    let mut image: *mut GpBitmap = null_mut();
    let result = unsafe { GdipCreateBitmapFromHICON(icon, &mut image) };
    unsafe { DestroyIcon(icon) };
    if result != 0 {
        return None;
    }
    CachedIcon::from_image(image as *mut GpImage)
}

fn expand_environment(value: &str) -> String {
    if !value.contains('%') {
        return value.to_string();
    }
    let mut result = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        let Some(end) = after_start.find('%') else {
            result.push_str(&rest[start..]);
            return result;
        };
        let name = &after_start[..end];
        if let Ok(replacement) = std::env::var(name) {
            result.push_str(&replacement);
        } else {
            result.push('%');
            result.push_str(name);
            result.push('%');
        }
        rest = &after_start[end + 1..];
    }
    result.push_str(rest);
    result
}

fn wide_to_string(buffer: &[u16]) -> String {
    let length = buffer.iter().position(|value| *value == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_key_normalizes_separators_and_case() {
        let item = Item {
            kind: "file".to_string(),
            path: r"C:\Apps/Test.EXE".to_string(),
            ..Item::default()
        };
        assert_eq!(icon_cache_key(&item, 96), r"file:c:\apps\test.exe:96");
    }

    #[test]
    fn icon_sizes_round_to_small_cache_buckets() {
        assert_eq!(normalize_icon_pixels(76), 80);
        assert_eq!(normalize_icon_pixels(95), 96);
        assert_eq!(normalize_icon_pixels(102), 112);
        assert_eq!(normalize_icon_pixels(400), 256);
    }

    #[test]
    fn urls_do_not_request_shell_icons() {
        let item = Item {
            kind: "url".to_string(),
            path: "https://example.com".to_string(),
            ..Item::default()
        };
        let mut cache = ShellIconCache::new();
        assert!(cache.icon_for(&item, 96).is_none());
    }
}
