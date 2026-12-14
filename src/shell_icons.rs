use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromFile, GdipCreateBitmapFromHICON, GdipCreateBitmapFromScan0,
    GdipDisposeImage, GdipGetImageHeight, GdipGetImageWidth, GpBitmap, GpImage,
};

use crate::models::Item;
use crate::svg_icons;

const CACHE_LIMIT: usize = 24;
// Keep a bounded working set across groups. Reserving just one page caused
// alternating groups to synchronously decode/extract each other's icons.
const RECENT_CACHE_LIMIT: usize = 128;
const MAX_ICON_PIXELS: i32 = 256;
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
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
type HBitmap = *mut c_void;

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct DibInfo {
    header: BITMAPINFOHEADER,
    colors: [u32; 256],
}

#[repr(C)]
struct IconInfo {
    is_icon: i32,
    hot_spot_x: u32,
    hot_spot_y: u32,
    mask: HBitmap,
    color: HBitmap,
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
    fn GetIconInfo(icon: HIcon, info: *mut IconInfo) -> i32;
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

    pub fn icon_for(&mut self, item: &Item, target_px: i32, assets_dir: &Path) -> Option<ShellIcon> {
        let target_px = normalize_icon_pixels(target_px);
        let key = icon_cache_key(item, target_px, assets_dir);
        if let Some(icon) = self.entries.get(&key) {
            let rendered = icon.as_ref().map(CachedIcon::render);
            // A later cache miss must not evict an icon already used this frame.
            self.order.retain(|entry| entry != &key);
            self.order.push_back(key);
            return rendered;
        }

        let loaded = load_icon(item, target_px, assets_dir);
        let rendered = loaded.as_ref().map(CachedIcon::render);
        self.insert(key, loaded);
        rendered
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub fn reserve_visible(&mut self, count: usize) {
        self.limit = self.limit.max(RECENT_CACHE_LIMIT).max(count);
        while self.entries.len() > self.limit {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
    }

    pub fn cached_icon_for(&self, item: &Item, target_px: i32, assets_dir: &Path) -> Option<ShellIcon> {
        let key = icon_cache_key(item, normalize_icon_pixels(target_px), assets_dir);
        self.entries.get(&key)?.as_ref().map(CachedIcon::render)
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

/// Cache key of the icon an item renders at `target_px`. Other caches that
/// derive from the icon bitmap use it so a changed icon invalidates them too.
pub fn icon_key(item: &Item, target_px: i32, assets_dir: &Path) -> String {
    icon_cache_key(item, normalize_icon_pixels(target_px), assets_dir)
}

fn icon_cache_key(item: &Item, target_px: i32, assets_dir: &Path) -> String {
    // A downloaded/custom image is independent of the editable launch path.
    let icon = item
        .icon_url
        .as_deref()
        .and_then(|value| local_icon_path(value, assets_dir));
    if let Some(path) = icon {
        return format!("image:{}:{target_px}", path.to_string_lossy().to_lowercase());
    }
    if item.kind == "url" {
        return format!("url:{target_px}");
    }
    let kind = if item.kind == "folder" { "folder" } else { "file" };
    let path = item.path.replace('/', "\\").to_lowercase();
    format!("{kind}:{path}:{target_px}")
}

fn load_icon(item: &Item, target_px: i32, assets_dir: &Path) -> Option<CachedIcon> {
    if let Some(path) = item
        .icon_url
        .as_deref()
        .and_then(|value| local_icon_path(value, assets_dir))
    {
        if let Some(icon) = load_image_file(&path, target_px) {
            return Some(icon);
        }
    }

    if item.kind == "url" {
        return None;
    }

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

fn local_icon_path(value: &str, assets_dir: &Path) -> Option<std::path::PathBuf> {
    let value = value.trim();
    if value.is_empty()
        || value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("//")
    {
        return None;
    }
    let path = Path::new(value);
    let resolved = if path.is_absolute() { path.to_path_buf() } else { assets_dir.join(path) };
    // Cache lookups must not touch disk. The image loader handles missing files.
    Some(resolved)
}

/// Custom icons are either vector (SVG) or bitmap (PNG, ICO, WebP, ...).
fn load_image_file(path: &Path, target_px: i32) -> Option<CachedIcon> {
    if svg_icons::has_svg_extension(path) {
        return svg_file_icon(path, target_px);
    }
    if let Some(icon) = bitmap_file_icon(path) {
        return Some(icon);
    }
    // A vector file saved without its extension still loads when the content is SVG.
    svg_file_icon(path, target_px)
}

fn bitmap_file_icon(path: &Path) -> Option<CachedIcon> {
    let path_wide = wide(&path.to_string_lossy());
    let mut image: *mut GpBitmap = null_mut();
    if unsafe { GdipCreateBitmapFromFile(path_wide.as_ptr(), &mut image) } != 0 {
        return None;
    }
    CachedIcon::from_image(image as *mut GpImage)
}

fn svg_file_icon(path: &Path, target_px: i32) -> Option<CachedIcon> {
    let bitmap = svg_icons::render_bitmap_file(path, target_px.max(1) as u32).ok()?;
    CachedIcon::from_scan0(bitmap.width as i32, bitmap.height as i32, bitmap.pixels)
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
    let mut info: IconInfo = unsafe { std::mem::zeroed() };
    let got_info = unsafe { GetIconInfo(icon, &mut info) } != 0;
    let mut result = None;

    if got_info && !info.color.is_null() {
        if let Some((width, height, mut pixels)) = read_color_bitmap(info.color) {
            apply_icon_mask(&mut pixels, width, height, info.mask);
            premultiply_straight_alpha(&mut pixels);
            result = CachedIcon::from_scan0(width, height, pixels);
        }
    }

    if !info.mask.is_null() {
        unsafe { DeleteObject(info.mask) };
    }
    if !info.color.is_null() {
        unsafe { DeleteObject(info.color) };
    }

    if result.is_none() {
        let mut image: *mut GpBitmap = null_mut();
        if unsafe { GdipCreateBitmapFromHICON(icon, &mut image) } == 0 {
            result = CachedIcon::from_image(image as *mut GpImage);
        }
    }

    unsafe { DestroyIcon(icon) };
    result
}

fn read_color_bitmap(bitmap: HBitmap) -> Option<(i32, i32, Vec<u8>)> {
    read_bitmap_bits(bitmap, 32)
}

fn read_bitmap_bits(bitmap: HBitmap, bits_per_pixel: u16) -> Option<(i32, i32, Vec<u8>)> {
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
    let stride = if bits_per_pixel == 32 {
        width.checked_mul(4)?
    } else {
        width.checked_add(31)? / 32 * 4
    };
    let pixel_len = stride.checked_mul(height)? as usize;
    let mut pixels = vec![0u8; pixel_len];

    let mut info: DibInfo = unsafe { std::mem::zeroed() };
    info.header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: height,
        biPlanes: 1,
        biBitCount: bits_per_pixel,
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
            &mut info as *mut DibInfo as *mut BITMAPINFO,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(null_mut(), hdc) };
    if copied == 0 {
        return None;
    }

    flip_rows(&mut pixels, stride as usize, height as usize);
    Some((width, height, pixels))
}

fn apply_icon_mask(pixels: &mut [u8], width: i32, height: i32, mask: HBitmap) {
    let has_alpha = pixels.chunks_exact(4).any(|pixel| pixel[3] > 0);
    if mask.is_null() {
        if !has_alpha {
            fill_alpha(pixels, 255);
        }
        return;
    }

    let Some((mask_width, mask_height, mask_pixels)) = read_bitmap_bits(mask, 1) else {
        if !has_alpha {
            fill_alpha(pixels, 255);
        }
        return;
    };
    if mask_width != width || mask_height != height {
        if !has_alpha {
            fill_alpha(pixels, 255);
        }
        return;
    }

    let width = width as usize;
    let height = height as usize;
    let mask_stride = (width + 31) / 32 * 4;
    for y in 0..height {
        for x in 0..width {
            let mask_byte = mask_pixels[y * mask_stride + x / 8];
            let transparent = (mask_byte >> (7 - (x % 8))) & 1 != 0;
            let alpha = &mut pixels[(y * width + x) * 4 + 3];
            if has_alpha {
                if transparent {
                    *alpha = 0;
                }
            } else {
                *alpha = if transparent { 0 } else { 255 };
            }
        }
    }
}

fn fill_alpha(pixels: &mut [u8], alpha: u8) {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel[3] = alpha;
    }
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
        assert_eq!(icon_cache_key(&item, 96, Path::new(r"C:\assets")), r"file:c:\apps\test.exe:96");
    }

    #[test]
    fn editing_launch_path_reuses_custom_image() {
        let mut item = Item {
            kind: "url".to_string(), path: "https://example.com".to_string(),
            icon_url: Some(r"C:\assets\web-example.png".to_string()), ..Item::default()
        };
        let assets = Path::new(r"C:\assets");
        let before = icon_cache_key(&item, 256, assets);
        item.path.push_str("/edited");
        assert_eq!(icon_cache_key(&item, 256, assets), before);
        item.icon_url = Some(r"C:\assets\another.png".to_string());
        assert_ne!(icon_cache_key(&item, 256, assets), before);
    }

    #[test]
    fn cache_retains_more_than_24_visible_icons_across_frames() {
        let mut cache = ShellIconCache::new();
        cache.reserve_visible(39);
        for index in 0..39 { cache.insert(format!("icon-{index}"), None); }
        for _ in 0..3 {
            for index in 0..39 { assert!(cache.entries.contains_key(&format!("icon-{index}"))); }
        }
        cache.reserve_visible(4);
        assert_eq!(cache.entries.len(), 39, "a smaller group must not evict the previous page");
        assert_eq!(cache.order.len(), 39);
        for index in 39..200 { cache.insert(format!("icon-{index}"), None); }
        assert_eq!(cache.entries.len(), RECENT_CACHE_LIMIT);
        assert_eq!(cache.order.len(), RECENT_CACHE_LIMIT);
    }

    #[test]
    fn a_new_visible_icon_does_not_evict_an_icon_used_this_frame() {
        let assets = Path::new(r"C:\assets");
        let items: Vec<Item> = (0..CACHE_LIMIT).map(|index| Item {
            path: format!(r"C:\apps\{index}.exe"), kind: "file".to_string(), ..Item::default()
        }).collect();
        let mut cache = ShellIconCache::new();
        for item in &items { cache.insert(icon_cache_key(item, 256, assets), None); }
        assert!(cache.icon_for(&items[0], 256, assets).is_none());
        cache.insert("new-visible-icon".to_string(), None);
        assert!(cache.entries.contains_key(&icon_cache_key(&items[0], 256, assets)));
        assert!(!cache.entries.contains_key(&icon_cache_key(&items[1], 256, assets)));
    }

    #[test]
    fn icon_sizes_round_to_small_cache_buckets() {
        assert_eq!(normalize_icon_pixels(76), 80);
        assert_eq!(normalize_icon_pixels(95), 96);
        assert_eq!(normalize_icon_pixels(102), 112);
        assert_eq!(normalize_icon_pixels(400), 256);
    }

    #[test]
    fn straight_alpha_is_premultiplied() {
        let mut pixels = [255u8, 128, 64, 128];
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
        assert!(cache.icon_for(&item, 96, Path::new(r"C:\assets")).is_none());
    }
}
