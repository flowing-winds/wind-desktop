use std::collections::HashMap;
use std::ptr::null_mut;
use std::rc::Rc;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    AlphaBlend, BitBlt, CreateRectRgn, DeleteObject, DrawTextW, GetClipRgn, IntersectClipRect,
    SelectClipRgn, SelectObject, SetBkMode, SetTextColor, AC_SRC_OVER, BLENDFUNCTION, DT_CENTER,
    DT_CALCRECT, DT_END_ELLIPSIS, DT_MODIFYSTRING, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    HDC, HFONT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GpGraphics, RectF, StringAlignmentCenter, StringAlignmentNear,
};

use super::{intersect_rect, pop_text_clip, push_text_clip, text_font, TEXT_CLIP};
use super::bitmap::{Bitmap as Surface, GraphicsDc};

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
    utf16: Vec<u16>,
    font: HFONT,
    prepared: Option<Rc<[u16]>>,
}

impl Label {
    #[cfg(test)]
    pub(super) fn use_original_layout(&mut self) { self.prepared = None; }

    pub(super) fn transformed(&self, offset: i32, opacity: f32, bounds: RECT) -> Option<Self> {
        let mut label = self.clone();
        label.rect.left += offset;
        label.rect.right += offset;
        label.clip.left += offset;
        label.clip.right += offset;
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

        if let Some(target) = GraphicsDc::new(graphics) {
            paint_batch(target.hdc, &[self], 0, alpha, visible, surface);
        }
    }
}

fn moved(rect: RECT, offset: i32) -> RECT {
    RECT { left: rect.left + offset, right: rect.right + offset, ..rect }
}

fn visible(label: &Label, offset: i32, clip: RECT) -> Option<RECT> {
    intersect_rect(moved(label.rect, offset), moved(label.clip, offset))
        .and_then(|rect| intersect_rect(rect, clip))
}

fn paint_batch(target: HDC, labels: &[&Label], offset: i32, alpha: u8, clip: RECT, surface: &mut Option<Surface>) {
    let area = labels.iter().filter_map(|label| visible(label, offset, clip)).reduce(|left, right|
        RECT { left: left.left.min(right.left), top: left.top.min(right.top),
            right: left.right.max(right.right), bottom: left.bottom.max(right.bottom) });
    let Some(area) = area else { return; };
    let width = area.right - area.left;
    let height = area.bottom - area.top;
    if alpha < 255 && surface.as_ref().map_or(true, |scratch| scratch.width < width || scratch.height < height) {
        *surface = Surface::new(width, height);
    }
    let (dc, origin_x, origin_y) = if alpha == 255 { (target, 0, 0) }
        else if let Some(scratch) = surface.as_ref() {
            if unsafe { BitBlt(scratch.hdc, 0, 0, width, height, target, area.left, area.top, SRCCOPY) } == 0 { return; }
            (scratch.hdc, area.left, area.top)
        } else { return; };
    unsafe {
        let saved_region = CreateRectRgn(0, 0, 0, 0);
        let had_region = !saved_region.is_null() && GetClipRgn(dc, saved_region) == 1;
        let old_mode = SetBkMode(dc, TRANSPARENT as i32);
        let mut previous_color = None;
        for label in labels {
            if label.font.is_null() { continue; }
            let Some(visible) = visible(label, offset, clip) else { continue; };
            SelectClipRgn(dc, if had_region { saved_region } else { null_mut() });
            IntersectClipRect(dc, visible.left-origin_x, visible.top-origin_y, visible.right-origin_x, visible.bottom-origin_y);
            let previous = SelectObject(dc, label.font);
            let old_color = SetTextColor(dc, ((label.color & 255) << 16)
                | (label.color & 0xFF00) | ((label.color >> 16) & 255));
            if previous_color.is_none() { previous_color = Some(old_color); }
            let mut rect = moved(label.rect, offset);
            rect.left -= origin_x; rect.right -= origin_x;
            rect.top -= origin_y; rect.bottom -= origin_y;
            let flags = DT_SINGLELINE | DT_NOPREFIX | DT_CENTER
                | if label.ellipsis && label.prepared.is_none() { DT_END_ELLIPSIS } else { 0 }
                | if label.center_vertically { DT_VCENTER } else { 0 };
            let text = label.prepared.as_deref().unwrap_or(&label.utf16);
            DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut rect, flags);
            SelectObject(dc, previous);
        }
        if let Some(color) = previous_color { SetTextColor(dc, color); }
        SetBkMode(dc, old_mode);
        SelectClipRgn(dc, if had_region { saved_region } else { null_mut() });
        if !saved_region.is_null() { DeleteObject(saved_region); }
        if alpha < 255 {
            AlphaBlend(target, area.left, area.top, width, height, dc, 0, 0, width, height,
                BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 0 });
        }
    }
}

#[derive(Default)]
pub(super) struct NameLabels {
    recording: Option<Vec<Label>>,
    surface: Option<Surface>,
    layouts: HashMap<(usize, i32, Vec<u16>), PreparedLayout>,
    layout_clock: u64,
}

const LAYOUT_LIMIT: usize = 256;

struct PreparedLayout {
    text: Rc<[u16]>,
    used: u64,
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
            ellipsis, center_vertically, opacity: 1.0, utf16: text.encode_utf16().collect(),
            font: text_font(face, size, bold), prepared: None };
        if let Some(recording) = self.recording.as_mut() { recording.push(label); }
        else { label.paint(graphics, &mut self.surface); }
    }

    pub(super) fn begin_capture(&mut self) { self.recording = Some(Vec::new()); }
    pub(super) fn finish_capture(&mut self) -> Vec<Label> {
        let mut labels = self.recording.take().unwrap_or_default();
        // DrawText's ellipsis handling measures and truncates the same name
        // repeatedly. Resolve it once with GDI, then retain DrawText for exactly
        // the same centering, font fallback, glyph spacing and ClearType pixels.
        // CALCRECT does not draw, so a tiny measuring DC is sufficient.
        let mut measuring = None;
        for label in &mut labels {
            if !label.ellipsis || label.font.is_null() { continue; }
            self.layout_clock = self.layout_clock.wrapping_add(1);
            let key = (label.font as usize, label.rect.right-label.rect.left, label.utf16.clone());
            if let Some(layout) = self.layouts.get_mut(&key) {
                layout.used = self.layout_clock;
                label.prepared = Some(Rc::clone(&layout.text));
                continue;
            }
            if measuring.is_none() { measuring = Surface::new(1, 1); }
            let Some(dc) = measuring.as_ref().map(|surface| surface.hdc) else { continue; };
            // DT_MODIFYSTRING requires four extra UTF-16 code units, including
            // room for the terminator. The original text remains available for
            // fallback and for the normal opaque renderer.
            let mut text = label.utf16.clone();
            text.resize(text.len()+4, 0);
            let mut rect = label.rect;
            let height = unsafe {
                let previous = SelectObject(dc, label.font);
                let height = DrawTextW(dc, text.as_mut_ptr(), label.utf16.len() as i32, &mut rect,
                    DT_SINGLELINE | DT_NOPREFIX | DT_CENTER | DT_END_ELLIPSIS
                        | DT_MODIFYSTRING | DT_CALCRECT);
                SelectObject(dc, previous);
                height
            };
            if height == 0 { continue; }
            let length = text.iter().position(|unit| *unit == 0).unwrap_or(text.len());
            text.truncate(length);
            let text: Rc<[u16]> = text.into();
            if self.layouts.len() >= LAYOUT_LIMIT {
                if let Some(oldest) = self.layouts.iter().min_by_key(|(_, layout)| layout.used)
                    .map(|(key, _)| key.clone()) { self.layouts.remove(&oldest); }
            }
            self.layouts.insert(key, PreparedLayout { text: Rc::clone(&text), used: self.layout_clock });
            label.prepared = Some(text);
        }
        labels
    }

    pub(super) fn paint(&mut self, graphics: *mut GpGraphics, labels: &[Label],
        offset: i32, opacity: f32, bounds: RECT) {
        let clip = match TEXT_CLIP.with(|cell| cell.get()) {
            Some(dirty) => intersect_rect(bounds, dirty), None => Some(bounds),
        };
        let Some(clip) = clip else { return; };
        let Some(target) = GraphicsDc::new(graphics) else { return; };
        let mut batch = Vec::new();
        let mut batch_alpha = 0;
        for label in labels {
            let alpha = (((label.color >> 24) as f32 * label.opacity * opacity).round() as i32).clamp(0, 255) as u8;
            if alpha == 0 || visible(label, offset, clip).is_none() { continue; }
            // Disjoint labels on one grid row share a single RGB copy/blend.
            // Keep overlapping records sequential (rapid-switch snapshots can
            // contain several pages) so opacity remains visually identical.
            let row_changed = batch.first().is_some_and(|first: &&Label| first.rect.top != label.rect.top);
            let overlaps = batch.iter().any(|other| intersect_rect(other.rect, label.rect).is_some());
            if (alpha != batch_alpha || row_changed || overlaps) && !batch.is_empty() {
                paint_batch(target.hdc, &batch, offset, batch_alpha, clip, &mut self.surface);
                batch.clear();
            }
            batch_alpha = alpha;
            batch.push(label);
        }
        if !batch.is_empty() { paint_batch(target.hdc, &batch, offset, batch_alpha, clip, &mut self.surface); }
    }

    pub(super) fn clear(&mut self) {
        self.recording = None; self.surface = None;
        self.layouts.clear(); self.layout_clock = 0;
    }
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
        GdipCreateFromHDC, GdipDeleteGraphics, GdipGetDC, GdipReleaseDC,
        GdipSetPixelOffsetMode, PixelOffsetModeNone,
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
                | DT_CENTER | if label.ellipsis { DT_END_ELLIPSIS } else { 0 }
                | if label.center_vertically { DT_VCENTER } else { 0 });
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
            assert!(names.surface.is_none() && names.recording.is_none() && names.layouts.is_empty());
        }
    }

    #[test]
    fn cached_ellipsis_keeps_native_layout_for_narrow_names_and_complex_unicode() {
        let _ui = ui();
        let bounds = RECT { left: 0, top: 0, right: 300, bottom: 110 };
        let mut names = NameLabels::default();
        for size in [12, 16, 24, 32] {
            for width in [8, 17, 57, 112, 183, 224] {
                for text in ["DeepSeek Haichat Long Name", "工作资料和学习工具长名称",
                    "OpenAI ChatGPT 名称", "مرحبا بالعالم", "Hello 😀 test", "a\tb\nc",
                    "e\u{0301}cole combining", "日本語の長い名前", "한국어 긴 이름",
                    "हिन्दी नाम लंबा", "👨‍👩‍👧 family 😀😀😀", "space at end   "] {
                    for center in [false, true] {
                        names.begin_capture();
                        names.draw(null_mut(), &super::super::wide("Segoe UI"), size, true, text,
                            RectF { X: 11.0, Y: 9.0, Width: width as f32, Height: (size+35) as f32 },
                            0xFFFFFFFF, true, center);
                        let labels = names.finish_capture();
                        assert!(labels[0].prepared.is_some(), "ellipsis must be resolved before animation");
                        let expected = render(300, 110, 0xFF172135, |graphics| native(graphics, &labels[0]));
                        let actual = render(300, 110, 0xFF172135, |graphics|
                            names.paint(graphics, &labels, 0, 1.0, bounds));
                        assert_eq!(actual, expected, "cached native ellipsis: {text}, {size}px, {width}px, center={center}");
                    }
                }
            }
        }
    }

    #[test]
    fn prepared_layouts_are_reused_bounded_and_owned_by_rapid_switch_snapshots() {
        let _ui = ui();
        let mut names = NameLabels::default();
        let first = record(&mut names, 16, "DeepSeek Haichat Long Name", 0xFFFFFFFF, false);
        let second = record(&mut names, 16, "DeepSeek Haichat Long Name", 0xFFFFFFFF, false);
        assert!(Rc::ptr_eq(first[0].prepared.as_ref().unwrap(), second[0].prepared.as_ref().unwrap()));
        let wider = record(&mut names, 24, "DeepSeek Haichat Long Name", 0xFFFFFFFF, false);
        assert!(!Rc::ptr_eq(first[0].prepared.as_ref().unwrap(), wider[0].prepared.as_ref().unwrap()));
        for index in 0..LAYOUT_LIMIT+10 {
            record(&mut names, 16, &format!("Name {index}"), 0xFFFFFFFF, false);
        }
        assert_eq!(names.layouts.len(), LAYOUT_LIMIT);
        let bounds = RECT { left: 0, top: 0, right: 300, bottom: 100 };
        let snapshot = first[0].transformed(7, 0.5, bounds).unwrap();
        assert_eq!(snapshot.rect.left, first[0].rect.left + 7);
        assert_eq!(snapshot.rect.top, first[0].rect.top);
        assert!(Rc::ptr_eq(first[0].prepared.as_ref().unwrap(), snapshot.prepared.as_ref().unwrap()));
        names.clear();
        let expected = render(300, 100, 0xFF172135, |graphics| native(graphics, &first[0]));
        let actual = render(300, 100, 0xFF172135, |graphics| names.paint(graphics, &first, 0, 1.0, bounds));
        assert_eq!(actual, expected, "live page records retain their layout after cache eviction");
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
