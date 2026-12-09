use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromHICON, GdipCreateBitmapFromScan0, GdipDisposeImage, GdipGetImageHeight,
    GdipGetImageWidth, GpBitmap, GpImage,
};

use crate::models::Item;

const ICON_PIXELS: i32 = 256;
const CACHE_LIMIT: usize = 128;
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
const SIIGBF_BIGGERSIZEOK: u32 = 0x1;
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
    _pixels: Option<Vec<u8>>,
}

impl CachedIcon {
    fn from_image(image: *mut GpImage) -> Option<Self> {
        Self::from_image_with_pixels(image, None)
    }

    fn from_scan0(width: i32, height: i32, pixels: Vec<u8>) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let stride = width.checked_mul(4)?;
        let mut image: *mut GpBitmap = null_mut();
        let result = unsafe {
            GdipCreateBitmapFromScan0(
                width,
                height,
                stride,
                PIXEL_FORMAT_32BPP_PARGB,
                pixels.as_ptr(),
                &mut image,
            )
        };
        if result != 0 {
            return None;
        }
        Self::from_image_with_pixels(image as *mut GpImage, Some(pixels))
    }

    fn from_image_with_pixels(image: *mut GpImage, pixels: Option<Vec<u8>>) -> Option<Self> {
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
            _pixels: pixels,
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
        SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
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
    let pixels = read_bitmap_pixels(bitmap);
    unsafe { DeleteObject(bitmap) };
    let (width, height, pixels) = pixels?;
    CachedIcon::from_scan0(width, height, pixels)
}

fn read_bitmap_pixels(bitmap: HBitmap) -> Option<(i32, i32, Vec<u8>)> {
    let mut description: BITMAP = unsafe { std::mem::zeroed() };
    let result = unsafe {
        GetObjectW(
            bitmap,
            std::mem::size_of::<BITMAP>() as i32,
            &mut description as *mut BITMAP as *mut c_void,
        )
    };
    if result == 0 || description.bmWidth <= 0 || description.bmHeight <= 0 {
        return None;
    }

    let width = description.bmWidth;
    let height = description.bmHeight;
    let stride = width.checked_mul(4)?;
    let pixel_len = stride.checked_mul(height)? as usize;
    let mut pixels = vec![0u8; pixel_len];

    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: pixel_len as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    let hdc = unsafe { GetDC(null_mut()) };
    if hdc.is_null() {
        return None;
    }
    let copied = unsafe {
        GetDIBits(
            hdc,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr() as *mut c_void,
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(null_mut(), hdc) };
    if copied == 0 {
        return None;
    }

    flip_rows(&mut pixels, stride as usize, height as usize);
    let mut has_visible = false;
    let mut has_transparency = false;
    for pixel in pixels.chunks_exact(4) {
        if pixel[3] > 0 {
            has_visible = true;
        }
        if pixel[3] < 250 {
            has_transparency = true;
        }
    }
    if !has_visible || !has_transparency {
        return None;
    }

    premultiply_straight_alpha(&mut pixels);
    Some((width, height, pixels))
}

fn flip_rows(pixels: &mut [u8], stride: usize, height: usize) {
    for row in 0..height / 2 {
        let top = row * stride;
        let bottom = (height - 1 - row) * stride;
        let (head, tail) = pixels.split_at_mut(bottom);
        head[top..top + stride].swap_with_slice(&mut tail[..stride]);
    }
}

fn premultiply_straight_alpha(pixels: &mut [u8]) {
    let straight_alpha = pixels.chunks_exact(4).any(|pixel| {
        let alpha = pixel[3] as u32;
        alpha > 0
            && alpha < 255
            && (pixel[0] as u32 > alpha || pixel[1] as u32 > alpha || pixel[2] as u32 > alpha)
    });
    if !straight_alpha {
        return;
    }

    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        pixel[0] = ((pixel[0] as u32 * alpha + 127) / 255) as u8;
        pixel[1] = ((pixel[1] as u32 * alpha + 127) / 255) as u8;
        pixel[2] = ((pixel[2] as u32 * alpha + 127) / 255) as u8;
    }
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
    fn straight_alpha_is_premultiplied() {
        let mut pixels = [255u8, 128, 64, 128];
        premultiply_straight_alpha(&mut pixels);
        assert_eq!(pixels, [128, 64, 32, 128]);
    }

    #[test]
    fn premultiplied_alpha_is_unchanged() {
        let mut pixels = [128u8, 64, 32, 128];
        premultiply_straight_alpha(&mut pixels);
        assert_eq!(pixels, [128, 64, 32, 128]);
    }

    #[test]
    fn bottom_up_rows_are_flipped() {
        let mut pixels = [1u8, 2, 3, 4, 5, 6, 7, 8];
        flip_rows(&mut pixels, 4, 2);
        assert_eq!(pixels, [5, 6, 7, 8, 1, 2, 3, 4]);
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
