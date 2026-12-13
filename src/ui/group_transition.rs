use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::RECT;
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
use crate::desktop::Placement;
use crate::motion::CardMotion;
use crate::storage::AppData;

const DURATION: Duration = Duration::from_millis(320);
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

/// Only the visible card viewport is retained; wallpaper, clock and rail stay live.
struct Layer {
    image: *mut GpImage,
    bounds: RECT,
    labels: Vec<Label>,
}

impl Layer {
    fn capture(bounds: RECT, paint: impl FnOnce(*mut GpGraphics)) -> Option<Self> {
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if width <= 0 || height <= 0 { return None; }
        let mut bitmap = null_mut();
        if unsafe { GdipCreateBitmapFromScan0(width, height, 0, PIXEL_FORMAT_PARGB,
            null_mut(), &mut bitmap) } != 0 || bitmap.is_null() { return None; }
        let layer = Self { image: bitmap as *mut GpImage, bounds, labels: Vec::new() };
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
        if ready { Some(layer) } else { None }
    }

    fn paint(&self, graphics: *mut GpGraphics, offset: i32, alpha: f32) {
        if alpha <= 0.0 { return; }
        let opacity = ImageOpacity::new(alpha as f64);
        let width = self.bounds.right - self.bounds.left;
        let height = self.bounds.bottom - self.bounds.top;
        unsafe {
            GdipDrawImageRectRectI(graphics, self.image, self.bounds.left, self.bounds.top + offset,
                width, height, 0, 0, width, height, UnitPixel, opacity.0 as _, 0, null_mut());
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) { unsafe { GdipDisposeImage(self.image); } }
}

pub(super) struct GroupTransition {
    outgoing: Layer,
    incoming: Layer,
    started: Instant,
    direction: i32,
    distance: i32,
}

#[derive(Debug)]
struct Frame {
    outgoing_y: i32,
    incoming_y: i32,
    incoming_alpha: f32,
}

impl Frame {
    fn at(elapsed: Duration, direction: i32, distance: i32) -> Self {
        let progress = (elapsed.as_secs_f32() / DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let eased = (progress * std::f32::consts::FRAC_PI_2).sin();
        let travel = (eased * distance as f32).round() as i32;
        Self {
            outgoing_y: -travel * direction,
            incoming_y: (distance - travel) * direction,
            incoming_alpha: eased,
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
        self.outgoing.paint(graphics, frame.outgoing_y, 1.0 - frame.incoming_alpha);
        self.incoming.paint(graphics, frame.incoming_y, frame.incoming_alpha);
        unsafe { GdipRestoreGraphics(graphics, saved); }
    }

    fn paint(&self, graphics: *mut GpGraphics, names: &mut NameLabels, now: Instant) {
        let frame = self.frame(now);
        self.paint_images(graphics, &frame);
        names.paint(graphics, &self.outgoing.labels, frame.outgoing_y,
            1.0 - frame.incoming_alpha, self.incoming.bounds);
        names.paint(graphics, &self.incoming.labels, frame.incoming_y,
            frame.incoming_alpha, self.incoming.bounds);
    }

    fn snapshot(&self, bounds: RECT, now: Instant) -> Option<Layer> {
        // Flatten icon pixels, but retain text instructions. Baking ClearType
        // into an RGBA snapshot would lose its destination-dependent coverage.
        let frame = self.frame(now);
        let mut layer = Layer::capture(bounds, |graphics| self.paint_images(graphics, &frame))?;
        for (source, offset, alpha) in [(&self.outgoing, frame.outgoing_y, 1.0 - frame.incoming_alpha),
            (&self.incoming, frame.incoming_y, frame.incoming_alpha)] {
            layer.labels.extend(source.labels.iter().filter_map(|label| label.transformed(offset, alpha, bounds)));
        }
        Some(layer)
    }
}

/// Preserve the actual old poses, scroll and selection until the next paint can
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
    scroll: i32,
    max_scroll: i32,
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
            scroll: ui.scroll_offset, max_scroll: ui.max_scroll,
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
        swap(&mut self.scroll, &mut ui.scroll_offset);
        swap(&mut self.max_scroll, &mut ui.max_scroll);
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

    fn capture_group_layer(&mut self, client: RECT, app_data: &AppData, bounds: RECT) -> Option<Layer> {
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
        layer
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
                previous.snapshot(bounds, Instant::now())
            } else {
                outgoing_page.swap(self);
                let layer = self.capture_group_layer(client, app_data, bounds);
                outgoing_page.swap(self);
                layer
            };
            if let Some(outgoing) = outgoing {
                if let Some(incoming) = self.capture_group_layer(client, app_data, bounds) {
                    let distance = ((bounds.bottom - bounds.top) as f32 * 0.16).round() as i32;
                    self.group_transition = Some(GroupTransition {
                        outgoing, incoming, started: Instant::now(), direction,
                        distance: distance.clamp(self.px(48), self.px(128)),
                    });
                }
            }
        }
        let now = Instant::now();
        if self.group_transition.as_ref().is_some_and(|transition|
            now.saturating_duration_since(transition.started) >= DURATION) {
            // Leave the final repaint to the normal renderer and release both images.
            self.group_transition = None;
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
            let transition = GroupTransition { outgoing, incoming, started: Instant::now(), direction: 1, distance: 80 };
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
    fn page_motion_reverses_without_a_gap_and_settles_at_exact_endpoints() {
        let start = Frame::at(Duration::ZERO, 1, 80);
        assert_eq!((start.outgoing_y, start.incoming_y, start.incoming_alpha), (0, 80, 0.0));
        let end = Frame::at(DURATION, 1, 80);
        assert_eq!((end.outgoing_y, end.incoming_y, end.incoming_alpha), (-80, 0, 1.0));
        let mut previous = 0.0;
        for millis in 0..=400 {
            let forward = Frame::at(Duration::from_millis(millis), 1, 80);
            let reverse = Frame::at(Duration::from_millis(millis), -1, 80);
            assert!(forward.incoming_alpha >= previous && forward.incoming_alpha <= 1.0);
            assert_eq!(forward.outgoing_y, -reverse.outgoing_y);
            assert_eq!(forward.incoming_y, -reverse.incoming_y);
            assert_eq!(forward.incoming_y - forward.outgoing_y, 80);
            previous = forward.incoming_alpha;
        }
    }

    #[test]
    fn switching_preserves_the_old_scroll_blocks_cards_and_releases_the_final_frame() {
        let data = data();
        for dpi in [96, 144, 192] {
            let mut ui = LauncherUi::new(&data, dpi);
            let bounds = ui.cards_viewport(client(), &data.settings.theme);
            let _first = ui.capture_group_layer(client(), &data, bounds).expect("initial page");
            ui.scroll_offset = ui.max_scroll.min(120);
            ui.select_item("b");
            assert!(ui.select_category("work"));
            let pending = ui.pending_group.as_ref().expect("old state");
            assert!(pending.scroll > 0);
            assert!(pending.selection.contains("b"));
            assert_eq!(ui.scroll_offset, 0);
            assert!(paint_transition(&mut ui, &data, true));
            assert!(ui.pending_group.is_none());
            let hit = ui.card_hits.first().expect("incoming layout").rect;
            assert!(ui.item_at(hit.left+1, hit.top+1).is_none());
            assert!(!ui.pointer_down(hit.left+1, hit.top+1, false, false));
            assert!(!ui.click(hit.left+1, hit.top+1));
            ui.select_all();
            assert!(ui.selected_ids().is_empty());
            ui.group_transition.as_mut().unwrap().started = Instant::now() - DURATION;
            assert!(!ui.hover_dirty_rects().is_empty(), "late timers still request the final repaint");
            assert!(!paint_transition(&mut ui, &data, false));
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
