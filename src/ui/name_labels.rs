use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    GdiFlush, SelectObject, SetBkMode, SetTextColor, ANTIALIASED_QUALITY, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    FF_DONTCARE, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS, TRANSPARENT,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromScan0, GdipDisposeImage, GdipDrawImageRectRectI,
    GdipRestoreGraphics, GdipSaveGraphics, GdipSetInterpolationMode,
    GpGraphics, GpImage, InterpolationModeNearestNeighbor, RectF, UnitPixel,
};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;
const PIXEL_FORMAT_PARGB: i32 = 0x000E200B;

#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    face: Vec<u16>,
    text: String,
    size: i32,
    width: i32,
    height: i32,
    color: u32,
    flags: u32,
    bold: bool,
}

/// Native GDI supplies the font metrics and ellipsis. Its grayscale coverage
/// becomes premultiplied pixels shared by the desktop and transition layers.
struct Label {
    image: *mut GpImage,
    pixels: Vec<u8>,
}

impl Label {
    fn new(key: &Key) -> Option<Self> {
        let byte_count = (key.width as usize).checked_mul(key.height as usize)?.checked_mul(4)?;
        if key.width <= 0 || key.height <= 0 || byte_count > MAX_BYTES { return None; }
        let mask = Mask::new(key, byte_count)?;
        let coverage = unsafe { std::slice::from_raw_parts(mask.bits as *const u8, byte_count) };
        let mut pixels = vec![0u8; byte_count];
        let color_alpha = key.color >> 24;
        for (source, target) in coverage.chunks_exact(4).zip(pixels.chunks_exact_mut(4)) {
            let coverage = (source[0] as u32 + source[1] as u32 + source[2] as u32 + 1) / 3;
            let alpha = (coverage * color_alpha + 127) / 255;
            target[0] = (((key.color & 255) * alpha + 127) / 255) as u8;
            target[1] = ((((key.color >> 8) & 255) * alpha + 127) / 255) as u8;
            target[2] = ((((key.color >> 16) & 255) * alpha + 127) / 255) as u8;
            target[3] = alpha as u8;
        }
        let mut bitmap = null_mut();
        if unsafe { GdipCreateBitmapFromScan0(key.width, key.height, key.width.checked_mul(4)?,
            PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap) } != 0 || bitmap.is_null() {
            return None;
        }
        Some(Self { image: bitmap as *mut GpImage, pixels })
    }

    fn paint(&self, graphics: *mut GpGraphics, key: &Key, x: i32, y: i32) {
        let mut saved = 0;
        unsafe {
            GdipSaveGraphics(graphics, &mut saved);
            GdipSetInterpolationMode(graphics, InterpolationModeNearestNeighbor);
            GdipDrawImageRectRectI(graphics, self.image, x, y, key.width, key.height,
                0, 0, key.width, key.height, UnitPixel, null_mut(), 0, null_mut());
            GdipRestoreGraphics(graphics, saved);
        }
    }
}

impl Drop for Label {
    fn drop(&mut self) { unsafe { GdipDisposeImage(self.image); } }
}

/// A top-down 32 bit DIB is only used while creating a new cached label.
struct Mask {
    hdc: HDC,
    bitmap: HGDIOBJ,
    previous_bitmap: HGDIOBJ,
    font: HFONT,
    previous_font: HGDIOBJ,
    bits: *mut c_void,
}

impl Mask {
    fn new(key: &Key, byte_count: usize) -> Option<Self> {
        unsafe {
            let mut mask = Self { hdc: CreateCompatibleDC(null_mut()), bitmap: null_mut(),
                previous_bitmap: null_mut(), font: null_mut(), previous_font: null_mut(), bits: null_mut() };
            if mask.hdc.is_null() { return None; }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = key.width;
            info.bmiHeader.biHeight = -key.height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            mask.bitmap = CreateDIBSection(mask.hdc, &info, DIB_RGB_COLORS, &mut mask.bits, null_mut(), 0);
            if mask.bitmap.is_null() || mask.bits.is_null() { return None; }
            mask.previous_bitmap = SelectObject(mask.hdc, mask.bitmap);
            if mask.previous_bitmap.is_null() { return None; }
            mask.font = CreateFontW(-key.size.max(1), 0, 0, 0, if key.bold { 700 } else { 400 },
                0, 0, 0, DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32, DEFAULT_PITCH as u32 | FF_DONTCARE as u32, key.face.as_ptr());
            if mask.font.is_null() { return None; }
            mask.previous_font = SelectObject(mask.hdc, mask.font);
            if mask.previous_font.is_null() { return None; }
            std::ptr::write_bytes(mask.bits as *mut u8, 0, byte_count);
            SetBkMode(mask.hdc, TRANSPARENT as i32);
            SetTextColor(mask.hdc, 0x00FFFFFF);
            let mut area = RECT { left: 0, top: 0, right: key.width, bottom: key.height };
            let text: Vec<u16> = key.text.encode_utf16().collect();
            DrawTextW(mask.hdc, text.as_ptr(), text.len() as i32, &mut area, key.flags);
            // GDI batches drawing; finish before reading the DIB coverage.
            if GdiFlush() == 0 { return None; }
            Some(mask)
        }
    }
}

impl Drop for Mask {
    fn drop(&mut self) {
        unsafe {
            if !self.previous_font.is_null() { SelectObject(self.hdc, self.previous_font); }
            if !self.font.is_null() { DeleteObject(self.font); }
            if !self.previous_bitmap.is_null() { SelectObject(self.hdc, self.previous_bitmap); }
            if !self.bitmap.is_null() { DeleteObject(self.bitmap); }
            if !self.hdc.is_null() { DeleteDC(self.hdc); }
        }
    }
}

struct Entry { label: Label, used: u64 }

#[derive(Default)]
pub(super) struct NameLabels {
    entries: HashMap<Key, Entry>,
    bytes: usize,
    tick: u64,
}

impl NameLabels {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, graphics: *mut GpGraphics, face: &[u16], size: i32, bold: bool,
        text: &str, rect: RectF, color: u32, ellipsis: bool, center_vertically: bool) {
        if text.is_empty() { return; }
        let x = rect.X.round() as i32;
        let y = rect.Y.round() as i32;
        let key = Key { face: face.to_vec(), text: text.into(), size, bold, color,
            width: (rect.X + rect.Width).round() as i32 - x,
            height: (rect.Y + rect.Height).round() as i32 - y,
            flags: DT_SINGLELINE | DT_NOPREFIX | DT_CENTER
                | if ellipsis { DT_END_ELLIPSIS } else { 0 }
                | if center_vertically { DT_VCENTER } else { 0 },
        };
        self.tick = self.tick.wrapping_add(1);
        if !self.entries.contains_key(&key) {
            let Some(label) = Label::new(&key) else { return; };
            while !self.entries.is_empty() && (self.bytes + label.pixels.len() > MAX_BYTES
                || self.entries.len() >= MAX_ENTRIES) {
                let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.used)
                    .map(|(key, _)| key.clone());
                if let Some(oldest) = oldest {
                    if let Some(entry) = self.entries.remove(&oldest) { self.bytes -= entry.label.pixels.len(); }
                }
            }
            self.bytes += label.pixels.len();
            self.entries.insert(key.clone(), Entry { label, used: self.tick });
        }
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.used = self.tick;
            entry.label.paint(graphics, &key, x, y);
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    #[cfg(test)]
    pub(super) fn count(&self) -> usize { self.entries.len() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Settings;
    use crate::storage::{AppData, StoragePaths};
    use crate::models::Library;
    use super::super::LauncherUi;

    fn key(text: &str, color: u32) -> Key {
        Key { face: super::super::wide("Segoe UI"), text: text.into(), size: 16,
            bold: true, width: 112, height: 30, color,
            flags: DT_SINGLELINE | DT_NOPREFIX | DT_CENTER | DT_END_ELLIPSIS }
    }

    fn ui() -> LauncherUi {
        LauncherUi::new(&AppData { settings: Settings::default(), library: Library::default(),
            paths: StoragePaths::discover().expect("storage locations") }, 96)
    }

    #[test]
    fn native_name_layout_and_ellipsis_are_preserved_in_premultiplied_pixels() {
        let _ui = ui();
        for name in ["DeepSeek Haichat Long Name", "工作资料和学习工具长名称", "OpenAI ChatGPT"] {
            let key = key(name, 0x804080C0);
            let byte_count = (key.width * key.height * 4) as usize;
            let mask = Mask::new(&key, byte_count).expect("native name layout");
            let coverage = unsafe { std::slice::from_raw_parts(mask.bits as *const u8, byte_count) };
            let label = Label::new(&key).expect("transparent name cache");
            assert!(label.pixels.chunks_exact(4).any(|p| p[3] > 0));
            for (source, actual) in coverage.chunks_exact(4).zip(label.pixels.chunks_exact(4)) {
                let coverage = (source[0] as u32 + source[1] as u32 + source[2] as u32 + 1) / 3;
                let alpha = ((coverage * 128 + 127) / 255) as u8;
                assert_eq!(actual[3], alpha, "GDI layout and ellipsis must survive mask conversion");
                assert!(actual[..3].iter().all(|channel| *channel <= alpha));
                if alpha == 0 { assert_eq!(actual, &[0,0,0,0], "transparent edges must not have halos"); }
            }
        }
    }

    #[test]
    fn label_cache_reuses_translated_names_and_stays_within_its_memory_limit() {
        let _ui = ui();
        let key = key("DeepSeek Haichat Long Name", 0xFF102030);
        let label = Label::new(&key).unwrap();
        let image = label.image;
        let mut cache = NameLabels::default();
        cache.bytes = label.pixels.len();
        cache.entries.insert(key, Entry { label, used: 0 });
        let mut bitmap = null_mut();
        assert_eq!(unsafe { GdipCreateBitmapFromScan0(300, 80, 0, PIXEL_FORMAT_PARGB,
            null_mut(), &mut bitmap) }, 0);
        let target = Label { image: bitmap as *mut GpImage, pixels: Vec::new() };
        let mut graphics = null_mut();
        assert_eq!(unsafe { windows_sys::Win32::Graphics::GdiPlus::GdipGetImageGraphicsContext(
            target.image, &mut graphics) }, 0);
        for y in [0.0, 15.0, 31.0] {
            cache.draw(graphics, &super::super::wide("Segoe UI"), 16, true,
                "DeepSeek Haichat Long Name", RectF { X: 5.0, Y: y, Width: 112.0, Height: 30.0 },
                0xFF102030, true, false);
        }
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.entries.values().next().unwrap().label.image, image);
        for index in 0..300 {
            cache.draw(graphics, &super::super::wide("Segoe UI"), 16, true, &format!("Long name {index}"),
                RectF { X: 0.0, Y: 0.0, Width: 112.0, Height: 30.0 }, 0xFF102030, true, false);
            assert!(cache.bytes <= MAX_BYTES && cache.entries.len() <= MAX_ENTRIES);
        }
        cache.clear();
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.is_empty());
        unsafe { windows_sys::Win32::Graphics::GdiPlus::GdipDeleteGraphics(graphics); }
    }
}
