use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Graphics::Gdi::DeleteObject;
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromHBITMAP, GdipCreateBitmapFromHICON, GdipDisposeImage, GdipGetImageHeight,
    GdipGetImageWidth, GpBitmap, GpImage,
};

use crate::models::Item;

const ICON_PIXELS: i32 = 128;
const CACHE_LIMIT: usize = 128;
const SIIGBF_ICONONLY: u32 = 0x4;
const SHGFI_ICON: u32 = 0x0000_0100;
const SHGFI_USEFILEATTRIBUTES: u32 = 0x0000_0010;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

const IID_ISHELL_ITEM_IMAGE_FACTORY: Guid = Guid {
    data1: 0xbcc1_8b79,
    data2: 0xba16,
    data3: 0x442f,
    data4: [0x80, 0xc4, 0x8a, 0x59, 0xc3, 0x0c, 0x46, 0x3b],
};

type HBitmap = *mut c_void;
type HIcon = *mut c_void;

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct Size {
    cx: i32,
    cy: i32,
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
    fn SHCreateItemFromParsingName(
        path: *const u16,
        bind_context: *const c_void,
        interface_id: *const Guid,
        shell_item: *mut *mut c_void,
    ) -> i32;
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

    pub fn icon_for(&mut self, item: &Item) -> Option<ShellIcon> {
        if item.kind == "url" {
            return None;
        }

        let key = icon_cache_key(item);
        match self.entries.get(&key) {
            Some(Some(icon)) => return Some(icon.render()),
            Some(None) => return None,
            None => {}
        }

        let loaded = load_shell_icon(&item.path, item.kind == "folder");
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

fn icon_cache_key(item: &Item) -> String {
    let kind = if item.kind == "folder" { "folder" } else { "file" };
    let path = item.path.replace('/', "\\").to_lowercase();
    format!("{kind}:{path}")
}

fn load_shell_icon(path: &str, is_dir: bool) -> Option<CachedIcon> {
    if !path.trim().is_empty() {
        if let Some(bitmap) = unsafe { shell_item_bitmap(path) } {
            if let Some(icon) = bitmap_to_icon(bitmap) {
                return Some(icon);
            }
        }
    }
    fallback_file_icon(path, is_dir)
}

unsafe fn shell_item_bitmap(path: &str) -> Option<HBitmap> {
    let path = wide(path);
    let mut shell_item = null_mut();
    let result = SHCreateItemFromParsingName(
        path.as_ptr(),
        null(),
        &IID_ISHELL_ITEM_IMAGE_FACTORY,
        &mut shell_item,
    );
    if result < 0 || shell_item.is_null() {
        return None;
    }

    let vtable = *(shell_item as *const *const usize);
    if vtable.is_null() {
        release_shell_item(shell_item);
        return None;
    }

    let get_image: unsafe extern "system" fn(*mut c_void, Size, u32, *mut HBitmap) -> i32 =
        std::mem::transmute(*vtable.add(3));
    let mut bitmap = null_mut();
    let result = get_image(
        shell_item,
        Size {
            cx: ICON_PIXELS,
            cy: ICON_PIXELS,
        },
        SIIGBF_ICONONLY,
        &mut bitmap,
    );
    release_shell_item(shell_item);

    if result < 0 || bitmap.is_null() {
        None
    } else {
        Some(bitmap)
    }
}

unsafe fn release_shell_item(shell_item: *mut c_void) {
    let vtable = *(shell_item as *const *const usize);
    if vtable.is_null() {
        return;
    }
    let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtable.add(2));
    release(shell_item);
}

fn bitmap_to_icon(bitmap: HBitmap) -> Option<CachedIcon> {
    let mut image: *mut GpBitmap = null_mut();
    let result = unsafe { GdipCreateBitmapFromHBITMAP(bitmap, null_mut(), &mut image) };
    unsafe { DeleteObject(bitmap) };
    if result != 0 {
        return None;
    }
    CachedIcon::from_image(image as *mut GpImage)
}

fn fallback_file_icon(path: &str, is_dir: bool) -> Option<CachedIcon> {
    let target = if path.trim().is_empty() {
        if is_dir { "C:\\" } else { "file.bin" }
    } else {
        path
    };
    let (attributes, flags) = if Path::new(target).exists() {
        (
            if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL },
            SHGFI_ICON,
        )
    } else {
        (
            if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL },
            SHGFI_ICON | SHGFI_USEFILEATTRIBUTES,
        )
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

    let icon = info.h_icon;
    let mut image: *mut GpBitmap = null_mut();
    let result = unsafe { GdipCreateBitmapFromHICON(icon, &mut image) };
    unsafe { DestroyIcon(icon) };
    if result != 0 {
        return None;
    }
    CachedIcon::from_image(image as *mut GpImage)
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
        assert_eq!(icon_cache_key(&item), r"file:c:\apps\test.exe");
    }

    #[test]
    fn urls_do_not_request_shell_icons() {
        let item = Item {
            kind: "url".to_string(),
            path: "https://example.com".to_string(),
            ..Item::default()
        };
        let mut cache = ShellIconCache::new();
        assert!(cache.icon_for(&item).is_none());
    }
}
