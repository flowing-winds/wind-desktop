use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ptr::null_mut;
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{AlphaBlend, GdiFlush, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage, GdipDrawImageRectRectI,
    GdipGetImageGraphicsContext, GdipGraphicsClear, GdipRestoreGraphics, GdipSaveGraphics,
    GdipSetClipRectI, GdipSetCompositingQuality, GdipSetInterpolationMode,
    GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdipSetTextRenderingHint,
    GdipTranslateWorldTransform, CombineModeIntersect, CompositingQualityHighQuality,
    GpGraphics, GpImage, InterpolationModeHighQualityBicubic, InterpolationModeNearestNeighbor,
    MatrixOrderAppend, PixelOffsetModeNone, SmoothingModeAntiAlias,
    TextRenderingHintAntiAliasGridFit, UnitPixel,
};

use super::{CardHit, GridGeometry, HoverAnimation, ImageOpacity, LauncherUi, PointerGesture};
use super::name_labels::{Label, NameLabels};
use super::bitmap::{Bitmap, GraphicsDc};
use crate::desktop::Placement;
use crate::motion::CardMotion;
use crate::storage::AppData;

const DURATION: Duration = Duration::from_millis(360);
// GDI+ owns these premultiplied pixels. Native GDI text cannot write their alpha.
const PIXEL_FORMAT_PARGB: i32 = 0x000E200B;

thread_local! {
    static CAPTURING: Cell<bool> = Cell::new(false);
}

pub(super) fn capturing() -> bool { CAPTURING.with(Cell::get) }

struct CaptureGuard(bool);
impl CaptureGuard {
    fn new() -> Self { Self(CAPTURING.with(|cell| cell.replace(true))) }
}
impl Drop for CaptureGuard {
    fn drop(&mut self) { CAPTURING.with(|cell| cell.set(self.0)); }
}

/// Only the visible card viewport is retained; wallpaper, clock, dots and pinned row stay live.
struct Layer {
    image: *mut GpImage,
    bitmap: Bitmap,
    bounds: RECT,
    labels: Vec<Label>,
    regions: Vec<RECT>,
}

// Retain a small working set for returning to groups. Layers are shared with
// the current animation; cache hits do not allocate or copy their pixels.
#[derive(Default)]
pub(super) struct PageCache {
    pages: Vec<CachedPage>,
}

struct CachedPage {
    key: Vec<u8>,
    layer: Rc<Layer>,
    grid: Option<GridGeometry>,
    placements: Vec<Placement>,
    hits: Vec<CardHit>,
    missing_paths: HashMap<String, bool>,
    grid_top: i32,
    grid_bottom: i32,
}

impl PageCache {
    fn bytes(&self) -> usize {
        self.pages.iter().map(|page| page.layer.bitmap.width as usize
            * page.layer.bitmap.height as usize * 4).sum()
    }

    fn insert(&mut self, page: CachedPage) {
        const MAX_BYTES: usize = 64 * 1024 * 1024;
        let bytes = page.layer.bitmap.width as usize * page.layer.bitmap.height as usize * 4;
        if bytes > MAX_BYTES { return; }
        self.pages.retain(|entry| entry.key != page.key);
        while !self.pages.is_empty() && (self.pages.len() >= 3 || self.bytes()+bytes > MAX_BYTES) {
            self.pages.remove(0);
        }
        self.pages.push(page);
    }
}

impl Layer {
    fn capture(bounds: RECT, paint: impl FnOnce(*mut GpGraphics)) -> Option<Self> {
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if width <= 0 || height <= 0 { return None; }
        let pixels = Bitmap::new(width, height)?;
        let mut bitmap = null_mut();
        if unsafe { GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_PARGB,
            pixels.bits, &mut bitmap) } != 0 || bitmap.is_null() { return None; }
        let mut layer = Self { image: bitmap as *mut GpImage, bitmap: pixels, bounds,
            labels: Vec::new(), regions: Vec::new() };
        let mut graphics = null_mut();
        if unsafe { GdipGetImageGraphicsContext(layer.image, &mut graphics) } != 0
            || graphics.is_null() { return None; }
        let ready = unsafe {
            GdipGraphicsClear(graphics, 0) == 0
                && GdipTranslateWorldTransform(graphics, -bounds.left as f32,
                    -bounds.top as f32, MatrixOrderAppend) == 0
        };
        if ready {
            unsafe {
                GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
                GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
                GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
                GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
                GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            }
            let _guard = CaptureGuard::new();
            paint(graphics);
        }
        unsafe { GdipDeleteGraphics(graphics); }
        if ready { layer.regions = layer.occupied_regions(); }
        if ready { Some(layer) } else { None }
    }

    fn occupied_regions(&self) -> Vec<RECT> {
        // Scan once at capture time. Merge equal occupied tile runs vertically;
        // sparse grids never repeatedly blend the transparent viewport gaps.
        const TILE: i32 = 32;
        let width = self.bitmap.width;
        let height = self.bitmap.height;
        let pixels = unsafe { std::slice::from_raw_parts(self.bitmap.bits, (width * height * 4) as usize) };
        let mut regions: Vec<RECT> = Vec::new();
        for top in (0..height).step_by(TILE as usize) {
            let bottom = (top + TILE).min(height);
            let mut left_run = None;
            for left in (0..width + TILE).step_by(TILE as usize) {
                let occupied = left < width && (top..bottom).any(|y| {
                    let start = ((y * width + left) * 4) as usize;
                    let end = ((y * width + (left + TILE).min(width)) * 4) as usize;
                    pixels[start..end].chunks_exact(4).any(|pixel| pixel[3] != 0)
                });
                if occupied { if left_run.is_none() { left_run = Some(left); } }
                else if let Some(run) = left_run.take() {
                    let right = left.min(width);
                    if let Some(previous) = regions.iter_mut().rev().find(|rect|
                        rect.bottom == top && rect.left == run && rect.right == right) {
                        previous.bottom = bottom;
                    } else { regions.push(RECT { left: run, top, right, bottom }); }
                }
            }
        }
        regions
    }

    #[cfg(test)]
    fn blend_into(&self, target: &mut Layer, offset: i32, alpha: f32) {
        let opacity = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        if opacity == 0 { return; }
        let source = unsafe { std::slice::from_raw_parts(self.bitmap.bits,
            (self.bitmap.width * self.bitmap.height * 4) as usize) };
        let destination = unsafe { std::slice::from_raw_parts_mut(target.bitmap.bits,
            (target.bitmap.width * target.bitmap.height * 4) as usize) };
        for rect in &self.regions {
            let moved = RECT { left: self.bounds.left + rect.left + offset, top: self.bounds.top + rect.top,
                right: self.bounds.left + rect.right + offset, bottom: self.bounds.top + rect.bottom };
            let Some(visible) = super::intersect_rect(moved, target.bounds) else { continue; };
            for y in visible.top..visible.bottom {
                let source_start = (((y - self.bounds.top) * self.bitmap.width
                    + visible.left - self.bounds.left - offset) * 4) as usize;
                let target_start = (((y - target.bounds.top) * target.bitmap.width
                    + visible.left - target.bounds.left) * 4) as usize;
                let bytes = ((visible.right - visible.left) * 4) as usize;
                for (pixel, target) in source[source_start..source_start+bytes].chunks_exact(4)
                    .zip(destination[target_start..target_start+bytes].chunks_exact_mut(4)) {
                    let inverse = 255 - (pixel[3] as u32 * opacity + 127) / 255;
                    for channel in 0..4 {
                        target[channel] = (((pixel[channel] as u32 * opacity + 127) / 255)
                            + (target[channel] as u32 * inverse + 127) / 255).min(255) as u8;
                    }
                }
            }
        }
    }

    fn blend_native_into(&self, target: &mut Layer, offset: i32, alpha: f32) {
        let opacity = (alpha.clamp(0.0, 1.0)*255.0).round() as u8;
        if opacity == 0 { return; }
        for rect in &self.regions {
            let moved = RECT { left: self.bounds.left + rect.left + offset, top: self.bounds.top + rect.top,
                right: self.bounds.left + rect.right + offset, bottom: self.bounds.top + rect.bottom };
            let Some(visible) = super::intersect_rect(moved, target.bounds) else { continue; };
            let width = visible.right-visible.left;
            let height = visible.bottom-visible.top;
            // Both DIBs contain premultiplied BGRA. AlphaBlend preserves their
            // alpha channel, so rapid retargets need no Rust pixel-by-pixel loop.
            unsafe { AlphaBlend(target.bitmap.hdc, visible.left-target.bounds.left,
                visible.top-target.bounds.top, width, height, self.bitmap.hdc,
                visible.left-self.bounds.left-offset, visible.top-self.bounds.top, width, height,
                BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0,
                    SourceConstantAlpha: opacity, AlphaFormat: AC_SRC_ALPHA as u8 }); }
        }
    }

    fn paint(&self, graphics: *mut GpGraphics, offset: i32, alpha: f32) {
        if alpha <= 0.0 { return; }
        if !capturing() {
            if let Some(target) = GraphicsDc::new(graphics) {
                let dirty = super::TEXT_CLIP.with(|cell| cell.get()).unwrap_or(self.bounds);
                let Some(clip) = super::intersect_rect(self.bounds, dirty) else { return; };
                let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                for rect in &self.regions {
                    let destination = RECT { left: rect.left + self.bounds.left + offset,
                        top: rect.top + self.bounds.top,
                        right: rect.right + self.bounds.left + offset, bottom: rect.bottom + self.bounds.top };
                    let Some(visible) = super::intersect_rect(destination, clip) else { continue; };
                    let width = visible.right - visible.left;
                    let height = visible.bottom - visible.top;
                    unsafe { AlphaBlend(target.hdc, visible.left, visible.top, width, height, self.bitmap.hdc,
                        visible.left - self.bounds.left - offset, visible.top - self.bounds.top, width, height,
                        BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0,
                            SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 }); }
                }
                return;
            }
        }
        // Transparent snapshot targets need GDI+ to preserve their alpha.
        let opacity = ImageOpacity::new(alpha as f64);
        let width = self.bounds.right - self.bounds.left;
        let height = self.bounds.bottom - self.bounds.top;
        unsafe {
            GdipDrawImageRectRectI(graphics, self.image, self.bounds.left + offset, self.bounds.top,
                width, height, 0, 0, width, height, UnitPixel, opacity.0 as _, 0, null_mut());
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) { unsafe { GdipDisposeImage(self.image); } }
}

pub(super) struct GroupTransition {
    outgoing: Rc<Layer>,
    incoming: Rc<Layer>,
    started: Instant,
    direction: i32,
    distance: i32,
}

#[derive(Debug)]
struct Frame {
    outgoing_x: i32,
    incoming_x: i32,
}

impl Frame {
    fn at(elapsed: Duration, direction: i32, distance: i32) -> Self {
        let progress = (elapsed.as_secs_f32() / DURATION.as_secs_f32()).clamp(0.0, 1.0);
        // Smootherstep starts and ends with zero velocity and acceleration,
        // keeping a full-page push calm even when the viewport is wide.
        let eased = progress * progress * progress
            * (progress * (progress * 6.0 - 15.0) + 10.0);
        let travel = (eased * distance as f32).round() as i32;
        Self {
            outgoing_x: -travel * direction,
            incoming_x: (distance - travel) * direction,
        }
    }
}

impl GroupTransition {
    fn frame(&self, now: Instant) -> Frame {
        Frame::at(now.saturating_duration_since(self.started), self.direction, self.distance)
    }

    fn paint_images(&self, graphics: *mut GpGraphics, frame: &Frame) {
        let bounds = self.incoming.bounds;
        let mut saved = 0;
        unsafe {
            GdipSaveGraphics(graphics, &mut saved);
            GdipSetClipRectI(graphics, bounds.left, bounds.top, bounds.right - bounds.left,
                bounds.bottom - bounds.top, CombineModeIntersect);
            // Icons move at integer pixels. Names are drawn against the final
            // background afterwards, retaining native ClearType subpixels.
            GdipSetInterpolationMode(graphics, InterpolationModeNearestNeighbor);
        }
        self.outgoing.paint(graphics, frame.outgoing_x, 1.0);
        self.incoming.paint(graphics, frame.incoming_x, 1.0);
        unsafe { GdipRestoreGraphics(graphics, saved); }
    }

    fn paint(&self, graphics: *mut GpGraphics, names: &mut NameLabels, now: Instant) {
        let frame = self.frame(now);
        self.paint_images(graphics, &frame);
        names.paint(graphics, &self.outgoing.labels, frame.outgoing_x, 1.0, self.incoming.bounds);
        names.paint(graphics, &self.incoming.labels, frame.incoming_x, 1.0, self.incoming.bounds);
    }

    fn snapshot(&self, bounds: RECT, now: Instant) -> Option<Layer> {
        // Flatten icon pixels, but retain text instructions. Baking ClearType
        // into an RGBA snapshot would lose its destination-dependent coverage.
        let frame = self.frame(now);
        let mut layer = Layer::capture(bounds, |_| {})?;
        self.outgoing.blend_native_into(&mut layer, frame.outgoing_x, 1.0);
        self.incoming.blend_native_into(&mut layer, frame.incoming_x, 1.0);
        unsafe { GdiFlush(); }
        layer.regions = layer.occupied_regions();
        for (source, offset) in [(&self.outgoing, frame.outgoing_x),
            (&self.incoming, frame.incoming_x)] {
            layer.labels.extend(source.labels.iter().filter_map(|label| label.transformed(offset, 1.0, bounds)));
        }
        Some(layer)
    }
}

/// Preserve the actual old poses and selection until the next paint can
/// capture them. Swapping this state avoids rebuilding the old group at its top.
pub(super) struct OutgoingPage {
    category: String,
    direction: Option<i32>,
    selection: HashSet<String>,
    grid: Option<GridGeometry>,
    placements: Vec<Placement>,
    pointer: Option<PointerGesture>,
    motions: HashMap<String, CardMotion>,
    hovered: Option<String>,
    hover_animations: HashMap<String, HoverAnimation>,
    missing_paths: HashMap<String, bool>,
    hits: Vec<CardHit>,
    grid_top: i32,
    grid_bottom: i32,
}

impl OutgoingPage {
    fn take(ui: &mut LauncherUi) -> Self {
        Self {
            category: ui.current_category.clone(),
            direction: None,
            selection: std::mem::take(&mut ui.selected_items),
            grid: ui.grid.take(),
            placements: std::mem::take(&mut ui.placements),
            pointer: ui.pointer.take(),
            motions: std::mem::take(&mut ui.card_motions),
            hovered: ui.hovered_item.take(),
            hover_animations: std::mem::take(&mut ui.hover_animations),
            missing_paths: std::mem::take(&mut ui.missing_paths),
            hits: std::mem::take(&mut ui.card_hits),
            grid_top: ui.grid_top, grid_bottom: ui.grid_bottom,
        }
    }

    fn swap(&mut self, ui: &mut LauncherUi) {
        use std::mem::swap;
        swap(&mut self.category, &mut ui.current_category);
        swap(&mut self.selection, &mut ui.selected_items);
        swap(&mut self.grid, &mut ui.grid);
        swap(&mut self.placements, &mut ui.placements);
        swap(&mut self.pointer, &mut ui.pointer);
        swap(&mut self.motions, &mut ui.card_motions);
        swap(&mut self.hovered, &mut ui.hovered_item);
        swap(&mut self.hover_animations, &mut ui.hover_animations);
        swap(&mut self.missing_paths, &mut ui.missing_paths);
        swap(&mut self.hits, &mut ui.card_hits);
        swap(&mut self.grid_top, &mut ui.grid_top);
        swap(&mut self.grid_bottom, &mut ui.grid_bottom);
    }
}

impl LauncherUi {
    pub(super) fn queue_group_transition(&mut self) {
        if !self.modal_active() && self.pending_group.is_none()
            && (self.grid.is_some() || self.group_transition.is_some()) {
            self.pending_group = Some(OutgoingPage::take(self));
        }
    }

    pub(super) fn cancel_group_transition(&mut self) {
        self.pending_group = None;
        self.group_transition = None;
        self.group_pages.pages.clear();
    }

    pub(super) fn set_group_transition_direction(&mut self, direction: i32) {
        if let Some(page) = self.pending_group.as_mut() { page.direction = Some(direction); }
    }

    pub(super) fn group_transition_blocks_input(&self) -> bool {
        self.pending_group.is_some() || self.group_transition.is_some()
    }

    pub(super) fn group_transition_dirty_rect(&self) -> Option<RECT> {
        self.group_transition.as_ref().map(|transition| transition.incoming.bounds)
            .or_else(|| self.pending_group.as_ref().and_then(|page| page.grid.map(|grid| grid.viewport)))
    }

    fn capture_group_layer(&mut self, client: RECT, app_data: &AppData, bounds: RECT) -> Option<Rc<Layer>> {
        let now = Instant::now();
        // Moving/hovered/dragged pages capture their actual current appearance.
        // Stable pages can reuse pixels, text instructions and hit-test layout.
        let reusable = self.pointer.is_none()
            && self.hover_animations.values().all(|animation| animation.value(now) <= 0.001)
            && self.card_motions.values().all(|motion| !motion.active(now) && motion.value(now).lift <= 0.001);
        let mut selection: Vec<_> = self.selected_items.iter().collect();
        selection.sort();
        let key = if reusable {
            serde_json::to_vec(&(&self.current_category, self.dpi,
                [client.left,client.top,client.right,client.bottom,bounds.left,bounds.top,bounds.right,bounds.bottom],
                &app_data.settings.theme.icon, &app_data.settings.theme.mode,
                &app_data.paths.assets_dir, super::visible_items(&app_data.library, &self.current_category),
                selection)).ok()
        } else { None };
        if let Some(index) = key.as_ref().and_then(|key|
            self.group_pages.pages.iter().position(|page| &page.key == key)) {
            let cached = self.group_pages.pages.remove(index);
            self.grid = cached.grid;
            self.placements = cached.placements.clone();
            self.card_hits = cached.hits.clone();
            self.missing_paths = cached.missing_paths.clone();
            self.grid_top = cached.grid_top; self.grid_bottom = cached.grid_bottom;
            self.sync_card_motions(now);
            let layer = Rc::clone(&cached.layer);
            self.group_pages.pages.push(cached);
            return Some(layer);
        }
        self.name_labels.begin_capture();
        // Capture the complete viewport even when the current WM_PAINT is local.
        let saved_clip = super::TEXT_CLIP.with(|cell| cell.replace(Some(bounds)));
        let mut layer = Layer::capture(bounds, |graphics| {
            let items = super::visible_items(&app_data.library, &self.current_category);
            self.paint_cards(graphics, client, &app_data.settings.theme, &items, &app_data.paths.assets_dir);
        });
        super::pop_text_clip(saved_clip);
        let labels = self.name_labels.finish_capture();
        if let Some(layer) = layer.as_mut() { layer.labels = labels; }
        let layer = Rc::new(layer?);
        if let Some(key) = key {
            self.group_pages.insert(CachedPage { key, layer: Rc::clone(&layer), grid: self.grid,
                placements: self.placements.clone(), hits: self.card_hits.clone(),
                missing_paths: self.missing_paths.clone(),
                grid_top: self.grid_top, grid_bottom: self.grid_bottom });
        }
        Some(layer)
    }

    pub(super) fn paint_group_transition(&mut self, graphics: *mut GpGraphics, client: RECT,
        app_data: &AppData, refresh_scene: bool) -> bool {
        if self.modal_active() || (refresh_scene && self.pending_group.is_none()) {
            self.cancel_group_transition();
            return false;
        }
        if let Some(mut outgoing_page) = self.pending_group.take() {
            if outgoing_page.category == self.current_category && self.group_transition.is_none() {
                return false;
            }
            let bounds = self.cards_viewport(client, &app_data.settings.theme);
            let index = |id: &str| app_data.library.categories.iter().position(|category| category.id == id);
            let direction = outgoing_page.direction.unwrap_or_else(|| match (index(&outgoing_page.category), index(&self.current_category)) {
                (Some(from), Some(to)) if to < from => -1,
                _ => 1,
            });
            let outgoing = if let Some(previous) = self.group_transition.take() {
                // A rapid switch starts from the current composite, including both
                // partly visible pages, instead of snapping to the previous target.
                previous.snapshot(bounds, Instant::now()).map(Rc::new)
            } else {
                outgoing_page.swap(self);
                let layer = self.capture_group_layer(client, app_data, bounds);
                outgoing_page.swap(self);
                layer
            };
            if let Some(outgoing) = outgoing {
                if let Some(incoming) = self.capture_group_layer(client, app_data, bounds) {
                    // Push the entire icon viewport as one page. Keeping both
                    // layers opaque removes the fade-out/disappearance effect.
                    let distance = (bounds.right - bounds.left).max(1);
                    self.group_transition = Some(GroupTransition {
                        outgoing, incoming, started: Instant::now(), direction,
                        distance,
                    });
                }
            }
        }
        let now = Instant::now();
        if self.group_transition.as_ref().is_some_and(|transition|
            now.saturating_duration_since(transition.started) >= DURATION) {
            // Present the already prepared final page. Rebuilding every icon
            // and long name on this frame would add a hitch as the motion ends.
            let transition = self.group_transition.take().unwrap();
            transition.incoming.paint(graphics, 0, 1.0);
            self.name_labels.paint(graphics, &transition.incoming.labels, 0, 1.0, transition.incoming.bounds);
            return true;
        }
        if let Some(transition) = self.group_transition.as_ref() {
            transition.paint(graphics, &mut self.name_labels, now);
            true
        } else { false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Category, Item, Library, Settings};
    use crate::storage::StoragePaths;
    use windows_sys::Win32::Graphics::GdiPlus::{GdipBitmapGetPixel, RectF};

    fn data() -> AppData {
        let mut settings = Settings::default();
        settings.theme.clock.show = false;
        let mut library = Library::default();
        library.categories.push(Category { id: "work".into(), ..Category::default() });
        library.categories.push(Category { id: "empty".into(), ..Category::default() });
        for (id, category, row) in [("a", "General", 0), ("b", "General", 8), ("c", "work", 0)] {
            library.items.push(Item { id: id.into(), name: id.into(), kind: "url".into(),
                category: category.into(), grid_position: Some(crate::models::GridPosition { column: 0, row }),
                ..Item::default() });
        }
        AppData { settings, library, paths: StoragePaths::discover().expect("storage locations") }
    }

    fn client() -> RECT { RECT { left: 0, top: 0, right: 800, bottom: 600 } }

    fn pixel(layer: &Layer, x: i32, y: i32) -> u32 {
        let mut color = 0;
        assert_eq!(unsafe { GdipBitmapGetPixel(layer.image as _, x, y, &mut color) }, 0);
        color
    }

    fn paint_transition(ui: &mut LauncherUi, data: &AppData, refresh_scene: bool) -> bool {
        let mut painted = false;
        let _target = Layer::capture(client(), |graphics| {
            painted = ui.paint_group_transition(graphics, client(), data, refresh_scene);
        }).expect("test target");
        painted
    }

    #[test]
    fn layers_keep_icon_alpha_and_record_names_without_baking_their_subpixels() {
        let data = data();
        let mut ui = LauncherUi::new(&data, 96);
        let bounds = RECT { left: 100, top: 80, right: 260, bottom: 160 };
        ui.name_labels.begin_capture();
        let mut layer = Layer::capture(bounds, |graphics| {
            super::super::fill_rect(graphics, 104, 84, 120, 100, 0xFF336699);
            ui.name_labels.draw(graphics, &ui.text_face, 18, false, "Test",
                RectF { X: 124.0, Y: 84.0, Width: 100.0, Height: 32.0 },
                0xFFFFFFFF, false, false);
        }).expect("transparent card layer");
        layer.labels = ui.name_labels.finish_capture();
        assert_eq!(pixel(&layer, 0, 0), 0, "background must remain transparent");
        assert_eq!(pixel(&layer, 8, 8), 0xFF336699);
        let text_pixels = (24..100).flat_map(|x| (4..36).map(move |y| (x,y)))
            .filter(|(x,y)| pixel(&layer, *x, *y) >> 24 > 0).count();
        assert_eq!(text_pixels, 0, "ClearType names must be composed on the actual background");
        assert_eq!(layer.labels.len(), 1);
        assert!(!capturing(), "the normal GDI text path must be restored");
        assert!(Layer::capture(RECT { right: 100, ..bounds }, |_| panic!("invalid size")).is_none());
    }

    #[test]
    fn sparse_regions_cover_alpha_exactly_once_and_native_blends_match_premultiplied_pixels() {
        let data = data();
        let _ui = LauncherUi::new(&data, 96);
        let bounds = RECT { left: 10, top: 17, right: 310, bottom: 217 };
        let layer = Layer::capture(bounds, |graphics| {
            super::super::fill_rect(graphics, 13, 20, 40, 45, 0xFF204080);
            super::super::fill_rect(graphics, 250, 165, 309, 215, 0x8050A020);
            super::super::fill_rect(graphics, 80, 70, 85, 75, 0x40103090);
        }).unwrap();
        let area: i32 = layer.regions.iter().map(|rect| (rect.right-rect.left)*(rect.bottom-rect.top)).sum();
        assert!(area < layer.bitmap.width * layer.bitmap.height / 2, "transparent viewport gaps must be skipped");
        for y in 0..layer.bitmap.height {
            for x in 0..layer.bitmap.width {
                let coverage = layer.regions.iter().filter(|rect|
                    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom).count();
                assert!(coverage <= 1, "overlapping regions would blend pixels twice");
                if pixel(&layer,x,y) >> 24 != 0 { assert_eq!(coverage, 1); }
            }
        }
        for offset in [-40, 0, 35] {
            for alpha in [0.0, 0.4, 1.0] {
                let mut expected = Layer::capture(bounds, |_| {}).unwrap();
                layer.blend_into(&mut expected, offset, alpha);
                let mut snapshot = Layer::capture(bounds, |_| {}).unwrap();
                layer.blend_native_into(&mut snapshot, offset, alpha);
                layer.blend_native_into(&mut snapshot, -offset, 1.0-alpha);
                layer.blend_into(&mut expected, -offset, 1.0-alpha);
                unsafe { GdiFlush(); }
                let expected_pixels = unsafe { std::slice::from_raw_parts(expected.bitmap.bits,
                    (expected.bitmap.width*expected.bitmap.height*4) as usize) };
                let actual_pixels = unsafe { std::slice::from_raw_parts(snapshot.bitmap.bits, expected_pixels.len()) };
                assert!(expected_pixels.iter().zip(actual_pixels).all(|(a,b)|
                    (*a as i32-*b as i32).abs() <= 2), "native snapshots retain premultiplied RGB and alpha");
                // Restore the single-source reference for opaque destination checks.
                let mut expected = Layer::capture(bounds, |_| {}).unwrap();
                layer.blend_into(&mut expected, offset, alpha);
                let base = super::super::name_labels::tests::render(340, 240, 0xFF123751, |_| {});
                let actual = super::super::name_labels::tests::render(340, 240, 0xFF123751, |graphics|
                    layer.paint(graphics, offset, alpha));
                let pixels = unsafe { std::slice::from_raw_parts(expected.bitmap.bits,
                    (expected.bitmap.width * expected.bitmap.height * 4) as usize) };
                for y in 0..240 {
                    for x in 0..340 {
                        let index = ((y * 340 + x) * 4) as usize;
                        let local = if x >= bounds.left && x < bounds.right && y >= bounds.top && y < bounds.bottom {
                            let i = (((y-bounds.top)*expected.bitmap.width+x-bounds.left)*4) as usize;
                            &pixels[i..i+4]
                        } else { &[0,0,0,0] };
                        for channel in 0..3 {
                            let reference = local[channel] as i32 + (base[index+channel] as i32 * (255-local[3] as i32) + 127) / 255;
                            assert!((actual[index+channel] as i32-reference).abs() <= 2, "sparse alpha/clip mismatch at ({x},{y})");
                        }
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "release-mode rendering measurements run separately in Windows CI"]
    fn measure_sparse_group_transition_frames() {
        use super::super::bitmap::Bitmap;
        use windows_sys::Win32::Graphics::Gdi::{BitBlt, GdiFlush, SRCCOPY};
        use windows_sys::Win32::Graphics::GdiPlus::GdipCreateFromHDC;
        for (width, height) in [(1920,1080), (3840,2160)] {
            let mut data = data();
            data.library.items.clear();
            for group in ["General", "work"] {
                for index in 0..48 {
                    data.library.items.push(Item { id: format!("{group}-{index}"),
                        name: format!("DeepSeek 长名称 {index}"), kind: "url".into(), category: group.into(),
                        grid_position: Some(crate::models::GridPosition { column: index % 8, row: index / 8 }),
                        ..Item::default() });
                }
            }
            let mut ui = LauncherUi::new(&data, 96);
            let client = RECT { left: 0, top: 0, right: width, bottom: height };
            let bounds = ui.cards_viewport(client, &data.settings.theme);
            let before = Instant::now();
            let outgoing = ui.capture_group_layer(client, &data, bounds).unwrap();
            ui.current_category = "work".into();
            let incoming = ui.capture_group_layer(client, &data, bounds).unwrap();
            println!("transition_prepare {width}x{height}: {:.2} ms", before.elapsed().as_secs_f64()*1000.0);
            let sparse_area: i32 = incoming.regions.iter().map(|rect| (rect.right-rect.left)*(rect.bottom-rect.top)).sum();
            println!("transition_regions {width}x{height}: {} regions, {sparse_area}/{} pixels", incoming.regions.len(), incoming.bitmap.width*incoming.bitmap.height);
            let before = Instant::now();
            let repeated = ui.capture_group_layer(client, &data, bounds).unwrap();
            println!("transition_prepare_cached {width}x{height}: {:.2} ms", before.elapsed().as_secs_f64()*1000.0);
            assert!(Rc::ptr_eq(&incoming, &repeated));
            let transition = GroupTransition { outgoing, incoming, started: Instant::now(), direction: 1,
                distance: bounds.right - bounds.left };
            let scene = Bitmap::new(width,height).unwrap();
            let target = Bitmap::new(width,height).unwrap();
            let mut graphics = null_mut();
            assert_eq!(unsafe { GdipCreateFromHDC(target.hdc, &mut graphics) }, 0);
            unsafe { GdipSetCompositingQuality(graphics, CompositingQualityHighQuality); }
            for old_path in [true, false] {
                let mut samples = Vec::new();
                for frame in 0..24 {
                    let now = transition.started + Duration::from_millis((frame * 13) as u64);
                    let before = Instant::now();
                    unsafe { BitBlt(target.hdc, 0, 0, width, height, scene.hdc, 0, 0, SRCCOPY); }
                    if old_path {
                        let _guard = CaptureGuard::new();
                        transition.paint(graphics, &mut ui.name_labels, now);
                    } else { transition.paint(graphics, &mut ui.name_labels, now); }
                    unsafe { GdiFlush(); }
                    samples.push(before.elapsed().as_secs_f64()*1000.0);
                }
                samples.sort_by(f64::total_cmp);
                println!("transition_frame {width}x{height} path={}: median {:.2} ms, p95 {:.2} ms",
                    if old_path { "full_gdiplus" } else { "sparse_native" }, samples[12], samples[22]);
            }
            // Isolate repeated ellipsis measurement from icon compositing.
            // Both cases retain the same native ClearType background and font.
            for cached in [false, true] {
                let mut labels = transition.incoming.labels.clone();
                if !cached { for label in &mut labels { label.use_original_layout(); } }
                let mut samples = Vec::new();
                for _ in 0..24 {
                    let before = Instant::now();
                    unsafe { BitBlt(target.hdc, 0, 0, width, height, scene.hdc, 0, 0, SRCCOPY); }
                    ui.name_labels.paint(graphics, &labels, -40, 0.4, bounds);
                    ui.name_labels.paint(graphics, &labels, 60, 0.6, bounds);
                    unsafe { GdiFlush(); }
                    samples.push(before.elapsed().as_secs_f64()*1000.0);
                }
                samples.sort_by(f64::total_cmp);
                println!("transition_names {width}x{height} cached={cached}: median {:.2} ms, p95 {:.2} ms",
                    samples[12], samples[22]);
            }
            let before = Instant::now();
            let _retarget = transition.snapshot(bounds, transition.started+Duration::from_millis(140)).unwrap();
            println!("transition_retarget {width}x{height}: {:.2} ms", before.elapsed().as_secs_f64()*1000.0);
            unsafe { GdipDeleteGraphics(graphics); }
        }
    }

    #[test]
    fn long_names_match_normal_rendering_at_both_transition_endpoints() {
        let mut data = data();
        for (index, item) in data.library.items.iter_mut().enumerate() {
            item.name = ["OpenAI ChatGPT 名称", "工作资料和学习工具长名称", "DeepSeek Haichat Long Name"][index].into();
        }
        for dpi in [96, 144, 192] {
            let mut ui = LauncherUi::new(&data, dpi);
            let bounds = ui.cards_viewport(client(), &data.settings.theme);
            let normal = super::super::name_labels::tests::render(800, 600, 0xFF123751, |graphics| {
                let items = super::super::visible_items(&data.library, &ui.current_category);
                ui.paint_cards(graphics, client(), &data.settings.theme, &items, &data.paths.assets_dir);
            });
            let outgoing = ui.capture_group_layer(client(), &data, bounds).unwrap();
            let incoming = ui.capture_group_layer(client(), &data, bounds).unwrap();
            assert!(!incoming.labels.is_empty());
            let transition = GroupTransition { outgoing, incoming, started: Instant::now(), direction: 1,
                distance: bounds.right - bounds.left };
            for elapsed in [Duration::ZERO, DURATION] {
                let actual = super::super::name_labels::tests::render(800, 600, 0xFF123751, |graphics|
                    transition.paint(graphics, &mut ui.name_labels, transition.started + elapsed));
                // GDI+ icon interpolation may differ by a byte between the two
                // surfaces. Compare the text bands exactly, outside the icons.
                for label in &transition.incoming.labels {
                    let Some(rect) = super::super::intersect_rect(label.rect, bounds) else { continue; };
                    for y in rect.top..rect.bottom {
                        let start = ((y * 800 + rect.left) * 4) as usize;
                        let end = ((y * 800 + rect.right) * 4) as usize;
                        assert_eq!(&actual[start..end], &normal[start..end], "name endpoint at DPI {dpi}");
                    }
                }
            }
        }
    }

    #[test]
    fn recent_pages_reuse_pixels_restore_hit_tests_and_refresh_changed_content() {
        let mut data = data();
        let mut ui = LauncherUi::new(&data, 96);
        let bounds = ui.cards_viewport(client(), &data.settings.theme);
        let first = ui.capture_group_layer(client(), &data, bounds).unwrap();
        let first_hits: Vec<_> = ui.card_hits.iter().map(|hit| hit.item_id.clone()).collect();
        ui.card_hits.clear(); ui.grid = None; ui.placements.clear();
        let repeated = ui.capture_group_layer(client(), &data, bounds).unwrap();
        assert!(Rc::ptr_eq(&first, &repeated), "returning to a prepared group must share its pixels");
        assert_eq!(first_hits, ui.card_hits.iter().map(|hit| hit.item_id.clone()).collect::<Vec<_>>());
        assert!(ui.grid.is_some() && !ui.placements.is_empty());
        let hit = ui.card_hits.first().unwrap().rect;
        assert_eq!(ui.item_at(hit.left+1,hit.top+1).as_deref(), Some("a"));
        ui.select_item("a");
        let selected = ui.capture_group_layer(client(), &data, bounds).unwrap();
        assert!(!Rc::ptr_eq(&first, &selected), "selection borders are part of the captured page");
        data.library.items[0].name = "Changed name".into();
        let edited = ui.capture_group_layer(client(), &data, bounds).unwrap();
        assert!(!Rc::ptr_eq(&selected, &edited));
        data.settings.theme.icon.size += 4;
        let restyled = ui.capture_group_layer(client(), &data, bounds).unwrap();
        assert!(!Rc::ptr_eq(&edited, &restyled));
        let larger = RECT { right: 900, ..client() };
        let bounds = ui.cards_viewport(larger, &data.settings.theme);
        let resized = ui.capture_group_layer(larger, &data, bounds).unwrap();
        assert!(!Rc::ptr_eq(&restyled, &resized));
        assert!(ui.group_pages.pages.len() <= 3 && ui.group_pages.bytes() <= 64*1024*1024);
        ui.set_dpi(144);
        assert!(ui.group_pages.pages.is_empty());
    }

    #[test]
    fn page_cache_does_not_reuse_hover_poses_and_cancellation_releases_it() {
        let data = data();
        let mut ui = LauncherUi::new(&data, 96);
        let bounds = ui.cards_viewport(client(), &data.settings.theme);
        let first = ui.capture_group_layer(client(), &data, bounds).unwrap();
        ui.hover_animations.insert("a".into(), HoverAnimation { from: 1.0, target: 1.0, started: Instant::now() });
        let hovered = ui.capture_group_layer(client(), &data, bounds).unwrap();
        assert!(!Rc::ptr_eq(&first, &hovered));
        assert_eq!(ui.group_pages.pages.len(), 1, "transient poses must not replace stable pages");
        ui.reset_hover();
        assert!(Rc::ptr_eq(&first, &ui.capture_group_layer(client(), &data, bounds).unwrap()));
        ui.cancel_group_transition();
        assert!(ui.group_pages.pages.is_empty());
        // A live transition or snapshot keeps its shared layer until it finishes.
        assert!(first.bitmap.width > 0 && !first.image.is_null());
    }

    #[test]
    fn full_page_push_reverses_without_fading_and_settles_at_exact_endpoints() {
        let distance = 480;
        let start = Frame::at(Duration::ZERO, 1, distance);
        assert_eq!((start.outgoing_x, start.incoming_x), (0, distance));
        let end = Frame::at(DURATION, 1, distance);
        assert_eq!((end.outgoing_x, end.incoming_x), (-distance, 0));
        let first = Frame::at(Duration::from_millis(1), 1, distance);
        let middle = Frame::at(DURATION / 2, 1, distance);
        assert!(first.outgoing_x.abs() <= 1, "the page starts gently");
        assert!(middle.outgoing_x.abs() > first.outgoing_x.abs(), "the page gains speed smoothly");
        let mut previous_travel = 0;
        for millis in 0..=400 {
            let forward = Frame::at(Duration::from_millis(millis), 1, distance);
            let reverse = Frame::at(Duration::from_millis(millis), -1, distance);
            let travel = -forward.outgoing_x;
            assert!(travel >= previous_travel && travel <= distance);
            assert_eq!(forward.outgoing_x, -reverse.outgoing_x);
            assert_eq!(forward.incoming_x, -reverse.incoming_x);
            assert_eq!(forward.incoming_x - forward.outgoing_x, distance);
            previous_travel = travel;
        }
    }

    #[test]
    fn page_capture_omits_pinned_labels_but_retains_their_hit_targets() {
        let mut data = data();
        data.library.items[1].pinned = true;
        let mut ui = LauncherUi::new(&data, 96);
        let bounds = ui.cards_viewport(client(), &data.settings.theme);
        for category in ["General", "work"] {
            ui.current_category = category.into();
            let layer = ui.capture_group_layer(client(), &data, bounds).unwrap();
            assert_eq!(layer.labels.len(), 1);
            let fixed = ui.card_hits.iter().find(|hit| hit.item_id == "b").unwrap();
            assert!(fixed.rect.top >= bounds.bottom);
            assert_eq!(ui.item_at(fixed.rect.left + 1, fixed.rect.top + 1).as_deref(), Some("b"));
        }
    }

    #[test]
    fn switching_preserves_the_old_selection_blocks_cards_and_releases_the_final_frame() {
        let data = data();
        for dpi in [96, 144, 192] {
            let mut ui = LauncherUi::new(&data, dpi);
            let bounds = ui.cards_viewport(client(), &data.settings.theme);
            let _first = ui.capture_group_layer(client(), &data, bounds).expect("initial page");
            ui.select_item("b");
            assert!(ui.select_category("work"));
            let pending = ui.pending_group.as_ref().expect("old state");
            assert!(pending.grid.is_some());
            assert!(pending.selection.contains("b"));
            assert!(paint_transition(&mut ui, &data, true));
            assert!(ui.pending_group.is_none());
            assert_eq!(ui.group_transition.as_ref().unwrap().distance, bounds.right - bounds.left);
            let hit = ui.card_hits.first().expect("incoming layout").rect;
            assert!(ui.item_at(hit.left+1, hit.top+1).is_none());
            assert!(!ui.pointer_down(hit.left+1, hit.top+1, false, false));
            assert!(!ui.click(hit.left+1, hit.top+1));
            ui.select_all();
            assert!(ui.selected_ids().is_empty());
            ui.group_transition.as_mut().unwrap().started = Instant::now() - DURATION;
            assert!(!ui.hover_dirty_rects().is_empty(), "late timers still request the final repaint");
            assert!(paint_transition(&mut ui, &data, false), "the prepared final frame must be presented");
            assert!(ui.group_transition.is_none());
            assert!(!ui.interaction_animation_active());
            assert_eq!(ui.item_at(hit.left+1, hit.top+1).as_deref(), Some("c"));
        }
    }

    #[test]
    fn rapid_switches_keep_the_current_composite_and_empty_groups_can_transition() {
        let data = data();
        let mut ui = LauncherUi::new(&data, 96);
        let bounds = ui.cards_viewport(client(), &data.settings.theme);
        let _first = ui.capture_group_layer(client(), &data, bounds).unwrap();
        ui.select_category("work");
        assert!(paint_transition(&mut ui, &data, true));
        // Freeze at a partial frame and compare the displayed text as well as
        // icon pixels after retargeting; opacity and moving clips must survive.
        let frozen = Instant::now();
        ui.group_transition.as_mut().unwrap().started = frozen - Duration::from_millis(140);
        let expected = super::super::name_labels::tests::render(800, 600, 0xFF123751, |graphics|
            ui.group_transition.as_ref().unwrap().paint(graphics, &mut ui.name_labels, frozen));
        let snapshot = ui.group_transition.as_ref().unwrap().snapshot(bounds, frozen).unwrap();
        let actual = super::super::name_labels::tests::render(800, 600, 0xFF123751, |graphics| {
            let mut saved = 0;
            unsafe {
                GdipSaveGraphics(graphics, &mut saved);
                GdipSetInterpolationMode(graphics, InterpolationModeNearestNeighbor);
            }
            snapshot.paint(graphics, 0, 1.0);
            ui.name_labels.paint(graphics, &snapshot.labels, 0, 1.0, bounds);
            unsafe { GdipRestoreGraphics(graphics, saved); }
        });
        // Transparent icon layers may round when flattened; text is retained
        // separately and must keep the same names, clips and effective alpha.
        for label in &snapshot.labels {
            let Some(rect) = super::super::intersect_rect(label.rect, label.clip) else { continue; };
            for y in rect.top..rect.bottom {
                let start = ((y * 800 + rect.left) * 4) as usize;
                let end = ((y * 800 + rect.right) * 4) as usize;
                for (actual, expected) in actual[start..end].iter().zip(&expected[start..end]) {
                    assert!((*actual as i32 - *expected as i32).abs() <= 2, "retarget keeps ClearType names");
                }
            }
        }
        // The next switch must use that snapshot path, including text records.
        ui.group_transition.as_mut().unwrap().started = Instant::now() + Duration::from_secs(60);
        let expected = ui.group_transition.as_ref().unwrap().snapshot(bounds, Instant::now()).unwrap();
        ui.select_category("empty");
        assert!(paint_transition(&mut ui, &data, true));
        let outgoing = &ui.group_transition.as_ref().unwrap().outgoing;
        assert_eq!(outgoing.labels.len(), expected.labels.len());
        for y in (0..bounds.bottom-bounds.top).step_by(11) {
            for x in (0..bounds.right-bounds.left).step_by(11) {
                assert_eq!(pixel(outgoing,x,y), pixel(&expected,x,y), "retarget must preserve the composite");
            }
        }
        assert!(ui.card_hits.is_empty());
        assert!(ui.pending_group.is_none());
        assert_eq!(ui.current_category(), "empty");
        ui.reset_interaction();
        assert!(ui.group_transition.is_none());
        assert!(!ui.interaction_animation_active());
    }

    #[test]
    fn pending_switches_coalesce_and_resize_dialogs_and_dpi_cancel_snapshots() {
        let data = data();
        let mut ui = LauncherUi::new(&data, 96);
        let bounds = ui.cards_viewport(client(), &data.settings.theme);
        let _first = ui.capture_group_layer(client(), &data, bounds).unwrap();
        ui.select_category("work");
        ui.select_category("empty");
        assert_eq!(ui.pending_group.as_ref().unwrap().category, "General");
        ui.select_category("General");
        assert!(!paint_transition(&mut ui, &data, true));
        assert!(ui.pending_group.is_none());
        let _first = ui.capture_group_layer(client(), &data, bounds).unwrap();
        ui.wheel_category(120, &data.library);
        assert_eq!(ui.current_category(), "empty");
        assert_eq!(ui.pending_group.as_ref().unwrap().direction, Some(-1));
        assert!(paint_transition(&mut ui, &data, true));
        ui.reset_card_motions();
        assert!(!ui.group_transition_blocks_input());
        ui.select_category("work");
        assert!(paint_transition(&mut ui, &data, true));
        ui.open_add_dialog(super::super::AddItemKind::Url);
        assert!(!ui.group_transition_blocks_input());
        ui.close_add_dialog();
        ui.select_category("General");
        assert!(paint_transition(&mut ui, &data, true));
        ui.set_dpi(144);
        assert!(!ui.group_transition_blocks_input());
    }
}
