use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    AlphaBlend, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    DrawTextW, SelectObject, SetBkMode, SetTextColor, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, HGDIOBJ, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipGetDC, GdipReleaseDC, GpGraphics, RectF, StringAlignmentCenter, StringAlignmentNear,
};

use super::{intersect_rect, pop_text_clip, push_text_clip, text_font, TEXT_CLIP};

/// Keep layout instructions rather than transparent glyph pixels. ClearType
/// needs the actual destination RGB background for its subpixel antialiasing.
#[derive(Clone)]
pub(super) struct Label {
    face: Vec<u16>,
    text: String,
    size: i32,
    bold: bool,
    pub(super) rect: RECT,
    pub(super) clip: RECT,
    color: u32,
    ellipsis: bool,
    center_vertically: bool,
    opacity: f32,
}

impl Label {
    pub(super) fn transformed(&self, offset: i32, opacity: f32, bounds: RECT) -> Option<Self> {
        let mut label = self.clone();
        label.rect.top += offset;
        label.rect.bottom += offset;
        label.clip.top += offset;
        label.clip.bottom += offset;
        label.clip = intersect_rect(label.clip, bounds)?;
        label.opacity *= opacity;
        if ((label.color >> 24) as f32 * label.opacity).round() <= 0.0
            || intersect_rect(label.clip, label.rect).is_none() { return None; }
        Some(label)
    }

    fn paint(&self, graphics: *mut GpGraphics, surface: &mut Option<Surface>) {
        let clip = match TEXT_CLIP.with(|cell| cell.get()) {
            Some(dirty) => intersect_rect(self.clip, dirty),
            None => Some(self.clip),
        };
        let Some(visible) = clip.and_then(|clip| intersect_rect(clip, self.rect)) else { return; };
        let alpha = (((self.color >> 24) as f32 * self.opacity).round() as i32).clamp(0, 255) as u8;
        if alpha == 0 { return; }
        if alpha == 255 {
            let saved = push_text_clip(visible);
            unsafe {
                super::draw_text_gdi(graphics, &self.face, self.size, self.bold, &self.text,
                    RectF { X: self.rect.left as f32, Y: self.rect.top as f32,
                        Width: (self.rect.right - self.rect.left) as f32,
                        Height: (self.rect.bottom - self.rect.top) as f32 },
                    self.color, StringAlignmentCenter,
                    if self.center_vertically { StringAlignmentCenter } else { StringAlignmentNear },
                    self.ellipsis);
            }
            pop_text_clip(saved);
            return;
        }

        let width = visible.right - visible.left;
        let height = visible.bottom - visible.top;
        if surface.as_ref().map_or(true, |scratch| scratch.width < width || scratch.height < height) {
            *surface = Surface::new(width, height);
        }
        let Some(scratch) = surface.as_ref() else { return; };
        let font = text_font(&self.face, self.size, self.bold);
        if font.is_null() { return; }
        let mut target = null_mut();
        unsafe {
            if GdipGetDC(graphics, &mut target) != 0 || target.is_null() { return; }
            // Copy just the visible label area after the icons have been composed.
            // Fade the resulting RGB rectangle; no subpixel channel is averaged
            // into a grayscale alpha, and no wallpaper patch moves with the text.
            if BitBlt(scratch.hdc, 0, 0, width, height, target, visible.left, visible.top, SRCCOPY) != 0 {
                let previous = SelectObject(scratch.hdc, font);
                let old_mode = SetBkMode(scratch.hdc, TRANSPARENT as i32);
                let old_color = SetTextColor(scratch.hdc, ((self.color & 255) << 16)
                    | (self.color & 0xFF00) | ((self.color >> 16) & 255));
                let mut rect = RECT { left: self.rect.left - visible.left, top: self.rect.top - visible.top,
                    right: self.rect.right - visible.left, bottom: self.rect.bottom - visible.top };
                let text: Vec<u16> = self.text.encode_utf16().collect();
                let flags = DT_SINGLELINE | DT_NOPREFIX | DT_CENTER
                    | if self.ellipsis { DT_END_ELLIPSIS } else { 0 }
                    | if self.center_vertically { DT_VCENTER } else { 0 };
                DrawTextW(scratch.hdc, text.as_ptr(), text.len() as i32, &mut rect, flags);
                SetTextColor(scratch.hdc, old_color);
                SetBkMode(scratch.hdc, old_mode);
                SelectObject(scratch.hdc, previous);
                AlphaBlend(target, visible.left, visible.top, width, height, scratch.hdc,
                    0, 0, width, height, BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 0 });
            }
            GdipReleaseDC(graphics, target);
        }
    }
}

/// Reused for one visible name at a time, never for a whole page or wallpaper.
struct Surface {
    hdc: HDC,
    bitmap: HGDIOBJ,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
    #[cfg(test)]
    bits: *mut u8,
}

impl Surface {
    fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 { return None; }
        unsafe {
            let mut surface = Self { hdc: CreateCompatibleDC(null_mut()), bitmap: null_mut(),
                previous: null_mut(), width, height, #[cfg(test)] bits: null_mut() };
            if surface.hdc.is_null() { return None; }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut c_void = null_mut();
            surface.bitmap = CreateDIBSection(surface.hdc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if surface.bitmap.is_null() || bits.is_null() { return None; }
            surface.previous = SelectObject(surface.hdc, surface.bitmap);
            if surface.previous.is_null() { return None; }
            #[cfg(test)]
            { surface.bits = bits as *mut u8; }
            Some(surface)
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() { SelectObject(self.hdc, self.previous); }
            if !self.bitmap.is_null() { DeleteObject(self.bitmap); }
            if !self.hdc.is_null() { DeleteDC(self.hdc); }
        }
    }
}

#[derive(Default)]
pub(super) struct NameLabels {
    recording: Option<Vec<Label>>,
    surface: Option<Surface>,
}

impl NameLabels {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, graphics: *mut GpGraphics, face: &[u16], size: i32, bold: bool,
        text: &str, rect: RectF, color: u32, ellipsis: bool, center_vertically: bool) {
        if text.is_empty() { return; }
        let rect = RECT { left: rect.X.round() as i32, top: rect.Y.round() as i32,
            right: (rect.X + rect.Width).round() as i32, bottom: (rect.Y + rect.Height).round() as i32 };
        let clip = TEXT_CLIP.with(|cell| cell.get()).unwrap_or(rect);
        let label = Label { face: face.to_vec(), text: text.into(), size, bold, rect, clip, color,
            ellipsis, center_vertically, opacity: 1.0 };
        if let Some(recording) = self.recording.as_mut() { recording.push(label); }
        else { label.paint(graphics, &mut self.surface); }
    }

    pub(super) fn begin_capture(&mut self) { self.recording = Some(Vec::new()); }
    pub(super) fn finish_capture(&mut self) -> Vec<Label> { self.recording.take().unwrap_or_default() }

    pub(super) fn paint(&mut self, graphics: *mut GpGraphics, labels: &[Label],
        offset: i32, opacity: f32, bounds: RECT) {
        for label in labels {
            if let Some(label) = label.transformed(offset, opacity, bounds) {
                label.paint(graphics, &mut self.surface);
            }
        }
    }

    pub(super) fn clear(&mut self) { self.recording = None; self.surface = None; }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::models::{Library, Settings};
    use crate::storage::{AppData, StoragePaths};
    use super::super::LauncherUi;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateFontW, GdiFlush, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
        DEFAULT_PITCH, FF_DONTCARE, OUT_TT_PRECIS,
    };
    use windows_sys::Win32::Graphics::GdiPlus::{
        GdipCreateFromHDC, GdipDeleteGraphics, GdipSetPixelOffsetMode, PixelOffsetModeNone,
    };

    pub(super) fn ui() -> LauncherUi {
        LauncherUi::new(&AppData { settings: Settings::default(), library: Library::default(),
            paths: StoragePaths::discover().expect("storage locations") }, 96)
    }

    pub(in crate::ui) fn render(width: i32, height: i32, background: u32,
        paint: impl FnOnce(*mut GpGraphics)) -> Vec<u8> {
        let surface = Surface::new(width, height).expect("opaque RGB test surface");
        unsafe {
            let pixels = std::slice::from_raw_parts_mut(surface.bits, (width * height * 4) as usize);
            for (index, pixel) in pixels.chunks_exact_mut(4).enumerate() {
                // Include a varying background: copying black/white or a fixed
                // wallpaper color behind the text cannot pass this comparison.
                let color = if (index / width as usize) % 19 < 9 { background } else { background ^ 0x003B1729 };
                pixel.copy_from_slice(&color.to_le_bytes());
            }
            let mut graphics = null_mut();
            assert_eq!(GdipCreateFromHDC(surface.hdc, &mut graphics), 0);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
            paint(graphics);
            GdipDeleteGraphics(graphics);
            assert_ne!(GdiFlush(), 0);
            // A GDI destination's alpha byte is unspecified; compare actual RGB.
            for pixel in pixels.chunks_exact_mut(4) { pixel[3] = 255; }
            pixels.to_vec()
        }
    }

    fn record(names: &mut NameLabels, size: i32, text: &str, color: u32, center: bool) -> Vec<Label> {
        names.begin_capture();
        names.draw(null_mut(), &super::super::wide("Segoe UI"), size, true, text,
            RectF { X: 11.0, Y: 9.0, Width: 112.0 * size as f32 / 16.0,
                Height: 34.0 * size as f32 / 16.0 }, color, true, center);
        names.finish_capture()
    }

    fn native(graphics: *mut GpGraphics, label: &Label) {
        // Independent reference: the original GDI font quality, DrawTextW layout
        // and ellipsis, with no mask conversion and no GDI+ DrawString fallback.
        unsafe {
            let font = CreateFontW(-label.size, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET as u32,
                OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32 | FF_DONTCARE as u32, label.face.as_ptr());
            assert!(!font.is_null());
            let mut hdc = null_mut();
            assert_eq!(GdipGetDC(graphics, &mut hdc), 0);
            let previous = SelectObject(hdc, font);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, ((label.color & 255) << 16) | (label.color & 0xFF00) | ((label.color >> 16) & 255));
            let mut rect = label.rect;
            let text: Vec<u16> = label.text.encode_utf16().collect();
            DrawTextW(hdc, text.as_ptr(), text.len() as i32, &mut rect, DT_SINGLELINE | DT_NOPREFIX
                | DT_CENTER | DT_END_ELLIPSIS | if label.center_vertically { DT_VCENTER } else { 0 });
            SelectObject(hdc, previous);
            DeleteObject(font);
            GdipReleaseDC(graphics, hdc);
        }
    }

    #[test]
    fn names_match_original_native_cleartype_on_light_dark_and_patterned_backgrounds() {
        let _ui = ui();
        let bounds = RECT { left: 0, top: 0, right: 300, bottom: 100 };
        for size in [16, 24, 32] {
            for text in ["DeepSeek Haichat Long Name", "工作资料和学习工具长名称", "OpenAI ChatGPT 名称"] {
                for (background, color) in [(0xFF172135, 0xFFFFFFFF), (0xFFF2EBDD, 0xFF172135)] {
                    let mut names = NameLabels::default();
                    let labels = record(&mut names, size, text, color, size == 24);
                    let expected = render(300, 100, background, |graphics| native(graphics, &labels[0]));
                    let actual = render(300, 100, background, |graphics| names.paint(graphics, &labels, 0, 1.0, bounds));
                    assert_eq!(actual, expected, "original ClearType pixels: {text}, {size}px");
                    assert_ne!(actual, render(300, 100, background, |_| {}), "text must actually be visible");
                }
            }
        }
    }

    #[test]
    fn fading_preserves_cleartype_channels_and_the_actual_background() {
        let _ui = ui();
        let bounds = RECT { left: 0, top: 0, right: 300, bottom: 100 };
        for (background, color) in [(0xFF183157, 0xFFFFFFFF), (0xFFF0E5D3, 0xFF172135)] {
            let mut names = NameLabels::default();
            let labels = record(&mut names, 16, "DeepSeek Haichat Long Name", color, false);
            let base = render(300, 100, background, |_| {});
            let full = render(300, 100, background, |graphics| native(graphics, &labels[0]));
            for alpha in [0u8, 1, 64, 128, 254, 255] {
                let actual = render(300, 100, background, |graphics|
                    names.paint(graphics, &labels, 0, alpha as f32 / 255.0, bounds));
                for (index, ((actual, base), full)) in actual.iter().zip(&base).zip(&full).enumerate() {
                    if index % 4 == 3 { continue; }
                    let expected = (*full as i32 * alpha as i32 + *base as i32 * (255 - alpha as i32) + 127) / 255;
                    assert!((*actual as i32 - expected).abs() <= 1, "RGB channel fade at alpha {alpha}, byte {index}");
                }
                if alpha == 0 { assert_eq!(actual, base); }
                if alpha == 255 { assert_eq!(actual, full); }
            }
            names.clear();
            assert!(names.surface.is_none() && names.recording.is_none());
        }
    }

    #[test]
    fn animated_names_respect_dirty_rectangles_and_moving_viewport_clips() {
        let _ui = ui();
        let bounds = RECT { left: 0, top: 0, right: 300, bottom: 100 };
        let mut names = NameLabels::default();
        let mut labels = record(&mut names, 16, "DeepSeek Haichat Long Name", 0xFFFFFFFF, false);
        labels[0].clip = RECT { left: 20, top: 14, right: 105, bottom: 38 };
        let dirty = RECT { left: 35, top: 20, right: 95, bottom: 48 };
        let base = render(300, 100, 0xFF173147, |_| {});
        for alpha in [0.5, 1.0] {
            let actual = render(300, 100, 0xFF173147, |graphics| {
                let saved = push_text_clip(dirty);
                names.paint(graphics, &labels, 5, alpha, bounds);
                pop_text_clip(saved);
            });
            let transformed = labels[0].transformed(5, alpha, bounds).unwrap();
            let allowed = intersect_rect(transformed.clip, dirty).unwrap();
            for y in 0..100 {
                for x in 0..300 {
                    if x >= allowed.left && x < allowed.right && y >= allowed.top && y < allowed.bottom { continue; }
                    let index = ((y * 300 + x) * 4) as usize;
                    assert_eq!(&actual[index..index+4], &base[index..index+4], "text leaked beyond its clip");
                }
            }
            assert_ne!(actual, base, "partly clipped text remains visible");
        }
    }
}
