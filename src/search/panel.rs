use windows_sys::Win32::Foundation::RECT;

use crate::search::engine::{self, FilterTail};
use crate::search::model::{SearchEngine, SearchSettings};

pub fn px(scale: f32, value: i32) -> i32 {
    (value as f32 * scale).round() as i32
}

/// Whether the panel paints a drop shadow. Blur zero or an opaque-zero shadow
/// is treated the same as switching it off, including the window margin.
pub fn shadow_enabled(settings: &SearchSettings) -> bool {
    settings.panel.shadow && settings.panel.shadow_opacity > 0 && settings.panel.shadow_blur > 0
}

/// Window margin (in physical pixels) needed to paint the whole shadow.
/// Without a shadow the layered window matches the panel content exactly.
pub fn shadow_padding(scale: f32, settings: &SearchSettings) -> i32 {
    if !shadow_enabled(settings) {
        return 0;
    }
    let blur = (settings.panel.shadow_blur.max(1) as f32 * scale).max(1.0);
    let offset = px(scale, settings.panel.shadow_y.max(0));
    (blur * 2.6 + offset as f32).ceil().max(1.0) as i32
}

pub fn point_in_rect(x: i32, y: i32, rect: RECT) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveDir {
    Prev,
    Next,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitOutcome {
    KeepOpen,
    Open(Vec<String>),
}

/// Pure interaction state of the search panel. All methods are deterministic
/// so filtering, navigation and submission can be unit tested without a window.
#[derive(Debug, Clone, Default)]
pub struct PanelState {
    pub query: String,
    /// Indices into the full engine list that are currently shown.
    pub visible: Vec<usize>,
    /// Index into `visible`.
    pub current: usize,
    /// Multi-selected indices into `visible`, sorted.
    pub selected: Vec<usize>,
    pub scroll: i32,
    pub hover: Option<usize>,
    /// Whether the user has moved the keyboard cursor. `current` starts at 0
    /// so Enter still opens the first engine, but it is only highlighted once
    /// the user actually navigates with the arrow keys.
    pub nav_active: bool,
    pub filter_pending: bool,
    pub filtered: bool,
}

fn enabled_indices(engines: &[SearchEngine]) -> Vec<usize> {
    engines
        .iter()
        .enumerate()
        .filter(|(_, engine)| engine.enabled)
        .map(|(index, _)| index)
        .collect()
}

impl PanelState {
    pub fn reset(&mut self, engines: &[SearchEngine]) {
        self.query.clear();
        self.filter_pending = false;
        self.filtered = false;
        self.scroll = 0;
        self.hover = None;
        self.current = 0;
        self.nav_active = false;
        self.selected.clear();
        self.visible = enabled_indices(engines);
    }

    pub fn set_query(&mut self, text: &str) {
        self.query = text.to_string();
        self.filter_pending = true;
    }

    /// Applies the `@alias` filter described by the current query. Without an
    /// `@` tail this restores every engine only if a filter was active, so an
    /// in-progress multi-selection is not disturbed.
    pub fn apply_filter(&mut self, engines: &[SearchEngine]) {
        self.filter_pending = false;
        match engine::filter_tail(&self.query) {
            FilterTail::NoAt | FilterTail::EmptyTail => {
                if self.filtered {
                    self.show_all(engines);
                }
            }
            FilterTail::Tail(tail) => {
                self.selected.clear();
                self.visible = engines
                    .iter()
                    .enumerate()
                    .filter(|(_, engine)| engine.enabled && engine.matches_tail(&tail))
                    .map(|(index, _)| index)
                    .collect();
                self.current = 0;
                self.nav_active = false;
                self.scroll = 0;
                self.hover = None;
                self.filtered = true;
            }
        }
    }

    pub fn show_all(&mut self, engines: &[SearchEngine]) {
        self.selected.clear();
        self.visible = enabled_indices(engines);
        self.current = 0;
        self.nav_active = false;
        self.scroll = 0;
        self.hover = None;
        self.filtered = false;
    }

    pub fn move_selection(&mut self, dir: MoveDir, layout: &PanelLayout) -> bool {
        if self.visible.is_empty() {
            return false;
        }
        let len = self.visible.len();
        self.current = match dir {
            MoveDir::Next => (self.current + 1) % len,
            MoveDir::Prev => (self.current + len - 1) % len,
        };
        self.nav_active = true;
        self.scroll_into_view(layout);
        true
    }

    pub fn scroll_into_view(&mut self, layout: &PanelLayout) {
        if self.visible.is_empty() {
            return;
        }
        let row = (self.current / layout.columns) as i32;
        let top = row * (layout.tile_h + layout.gap);
        let bottom = top + layout.tile_h;
        let view_height = (layout.grid.bottom - layout.grid.top).max(1);
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + view_height {
            self.scroll = bottom - view_height;
        }
        self.scroll = self.scroll.clamp(0, layout.max_scroll(self.visible.len()));
    }

    pub fn scroll_by(&mut self, delta: i32, layout: &PanelLayout) -> bool {
        let max = layout.max_scroll(self.visible.len());
        let next = (self.scroll + delta).clamp(0, max);
        if next == self.scroll {
            return false;
        }
        self.scroll = next;
        true
    }

    pub fn toggle_multi(&mut self, visible_index: usize) -> bool {
        if visible_index >= self.visible.len() {
            return false;
        }
        if let Some(position) = self.selected.iter().position(|value| *value == visible_index) {
            self.selected.remove(position);
        } else {
            self.selected.push(visible_index);
            self.selected.sort_unstable();
        }
        true
    }

    /// Selects every visible engine (Ctrl+A). Returns true when the selection
    /// actually changed so the caller can avoid a needless repaint.
    pub fn select_all(&mut self) -> bool {
        let all: Vec<usize> = (0..self.visible.len()).collect();
        if self.selected == all {
            return false;
        }
        self.selected = all;
        self.nav_active = true;
        true
    }

    pub fn hit_test(&self, x: i32, y: i32, layout: &PanelLayout) -> Option<usize> {
        if !point_in_rect(x, y, layout.grid) {
            return None;
        }
        (0..self.visible.len()).find(|index| {
            point_in_rect(x, y, layout.tile_rect(*index, self.scroll))
        })
    }

    /// Resolves the typed text into URLs for the multi-selected engines, or the
    /// current engine when nothing is multi-selected.
    pub fn submit(&mut self, engines: &[SearchEngine]) -> SubmitOutcome {
        let Some(resolved) = engine::resolve_query(&self.query, engines) else {
            return SubmitOutcome::KeepOpen;
        };
        if resolved.restore_all {
            self.show_all(engines);
        }
        let mut targets: Vec<usize> = Vec::new();
        if !self.selected.is_empty() {
            for visible_index in &self.selected {
                if let Some(engine_index) = self.visible.get(*visible_index) {
                    targets.push(*engine_index);
                }
            }
        } else if let Some(engine_index) = self.visible.get(self.current) {
            targets.push(*engine_index);
        }
        let mut urls = Vec::new();
        for index in targets {
            if let Some(engine) = engines.get(index) {
                if !engine.url.is_empty() {
                    urls.push(engine::build_url(&engine.url, &resolved.query));
                }
            }
        }
        SubmitOutcome::Open(urls)
    }

    /// Clicking a tile opens that engine immediately (clearing multi-selection).
    pub fn open_at(&mut self, visible_index: usize, engines: &[SearchEngine]) -> SubmitOutcome {
        if visible_index >= self.visible.len() {
            return SubmitOutcome::KeepOpen;
        }
        self.current = visible_index;
        self.selected.clear();
        self.submit(engines)
    }
}

#[derive(Clone)]
pub struct PanelLayout {
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    /// Search box rectangle (the native EDIT overlays it; the preview paints
    /// the text into it directly).
    pub bar: RECT,
    /// Native EDIT rectangle in window client coordinates.
    pub edit: RECT,
    /// Y coordinate of the 1 px divider under the search box.
    pub divider_y: i32,
    /// Engine list viewport.
    pub grid: RECT,
    /// Always 1: the legacy search window uses a single column list.
    pub columns: usize,
    pub tile_w: i32,
    pub tile_h: i32,
    pub gap: i32,
    pub icon_px: i32,
    pub icon_radius: i32,
}

impl PanelLayout {
    pub fn tile_rect(&self, index: usize, scroll: i32) -> RECT {
        let row = (index / self.columns) as i32;
        let column = (index % self.columns) as i32;
        let left = self.grid.left + column * (self.tile_w + self.gap);
        let top = self.grid.top - scroll + row * (self.tile_h + self.gap);
        RECT {
            left,
            top,
            right: left + self.tile_w,
            bottom: top + self.tile_h,
        }
    }

    pub fn max_scroll(&self, count: usize) -> i32 {
        if count == 0 {
            return 0;
        }
        let rows = count.div_ceil(self.columns) as i32;
        let content = rows * (self.tile_h + self.gap) - self.gap;
        (content - (self.grid.bottom - self.grid.top).max(1)).max(0)
    }
}

/// Computes the panel layout in target pixel coordinates, mirroring the legacy
/// `search.py` window: a borderless search box 20 px from the top and 50 px
/// from the left, a thin divider 10 px below it, then a single-column list of
/// 70 px engine rows with a 40 px icon and 50 px horizontal margins.
pub fn layout_at(
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    scale: f32,
    settings: &SearchSettings,
) -> PanelLayout {
    let width = width.max(160);
    let height = height.max(120);
    let margin_x = px(scale, 50);
    let top_margin = px(scale, 20);
    let input_height = px(scale, 40);
    let edit = RECT {
        left: left + margin_x,
        top: top + top_margin,
        right: (left + width - px(scale, 20)).max(left + margin_x + px(scale, 120)),
        bottom: top + top_margin + input_height,
    };
    let divider_y = edit.bottom + px(scale, 10);
    let divider_height = px(scale, 1).max(1);
    let grid = RECT {
        left,
        top: divider_y + divider_height,
        right: left + width,
        bottom: top + height,
    };
    let icon_px = ((settings.icon.size.max(12) as f32) * scale).round().max(4.0) as i32;
    let icon_radius = ((settings.icon.radius.max(0) as f32) * scale).round() as i32;
    PanelLayout {
        width,
        height,
        scale,
        bar: edit,
        edit,
        divider_y,
        grid,
        columns: 1,
        tile_w: width,
        tile_h: px(scale, 70),
        gap: 0,
        icon_px,
        icon_radius,
    }
}

/// Resolves the panel content size in physical pixels (without the shadow
/// margin) for the monitor work area and DPI. A fixed width/height is already
/// expressed in physical pixels: applying DPI scaling here would turn the
/// configured 1080×607 panel into 1350×759 at 125% scaling.
pub fn content_size(
    settings: &SearchSettings,
    wallpaper: Option<(u32, u32)>,
    work: RECT,
    dpi: u32,
) -> (i32, i32, f32) {
    let scale = ((dpi.max(96) as f32) / 96.0).clamp(1.0, 2.0);
    let work_w = (work.right - work.left).max(1) as f32;
    let work_h = (work.bottom - work.top).max(1) as f32;
    let (base_w, base_h) = if settings.panel.size_mode == "fixed" {
        (
            settings.panel.width.max(1) as f32,
            settings.panel.height.max(1) as f32,
        )
    } else if let Some((w, h)) = wallpaper {
        (w.max(1) as f32, h.max(1) as f32)
    } else {
        (px(scale, 1096).max(1) as f32, px(scale, 728).max(1) as f32)
    };
    // Like the legacy window, the panel follows the wallpaper's native size
    // and only shrinks when it would not fit inside the work area.
    let factor = ((work_w / base_w).min(work_h / base_h)).min(1.0);
    let width = (base_w * factor).round().max(160.0) as i32;
    let height = (base_h * factor).round().max(120.0) as i32;
    (width.min(work_w as i32), height.min(work_h as i32), scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::model::default_engines;

    #[test]
    fn filtering_hides_disabled_and_matches_name_or_filters() {
        let mut engines = default_engines();
        engines[1].enabled = false; // 百度
        let mut state = PanelState::default();
        state.reset(&engines);
        assert_eq!(state.visible.len(), 23);
        assert!(!state.visible.contains(&1));

        state.set_query("hello @GG");
        assert!(state.filter_pending);
        state.apply_filter(&engines);
        assert!(!state.filter_pending);
        assert!(state.filtered);
        assert_eq!(state.visible, vec![0, 6]);

        // Filtering by a disabled engine's alias yields no rows (百度 is the
        // only engine matching its own name, and it is disabled here).
        state.set_query("@百度");
        state.apply_filter(&engines);
        assert!(state.visible.is_empty());

        // Removing the @ restores every enabled engine.
        state.set_query("hello");
        state.apply_filter(&engines);
        assert!(!state.filtered);
        assert_eq!(state.visible.len(), 23);
        assert_eq!(state.current, 0);
    }

    #[test]
    fn trailing_at_keeps_everything_visible_and_multiselect_survives_plain_edits() {
        let engines = default_engines();
        let mut state = PanelState::default();
        state.reset(&engines);
        assert!(state.toggle_multi(2));
        state.set_query("rust");
        state.apply_filter(&engines);
        // No @: a plain edit must not clear the in-progress multi-selection.
        assert_eq!(state.selected, vec![2]);
        state.set_query("rust @");
        state.apply_filter(&engines);
        assert_eq!(state.visible.len(), 24);
        assert_eq!(state.selected, vec![2]);
        // A real filter clears multi-selection.
        state.set_query("rust @gg");
        state.apply_filter(&engines);
        assert!(state.selected.is_empty());
        assert_eq!(state.visible, vec![0, 6]);
    }

    #[test]
    fn navigation_wraps_and_scrolls_the_current_tile_into_view() {
        let settings = SearchSettings::default();
        let engines = default_engines();
        let wide = layout_at(0, 0, 1096, 728, 1.0, &settings);
        assert_eq!(wide.columns, 1, "legacy search window uses a single column list");
        assert_eq!(wide.tile_h, 70);
        assert_eq!(wide.divider_y, 70);
        assert_eq!(wide.grid.top, 71);
        let layout = layout_at(0, 0, 620, 420, 1.0, &settings);
        assert_eq!(layout.columns, 1);
        assert_eq!(layout.edit.left, 50);
        assert_eq!(layout.edit.top, 20);
        assert_eq!(layout.edit.right, 600);
        let mut state = PanelState::default();
        state.reset(&engines);
        assert_eq!(state.current, 0);
        state.move_selection(MoveDir::Prev, &layout);
        assert_eq!(state.current, 23);
        assert!(state.scroll > 0, "last tile scrolls into view");
        let last = layout.tile_rect(23, state.scroll);
        assert!(last.bottom <= layout.grid.bottom + 1);
        assert!(last.top >= layout.grid.top);
        state.move_selection(MoveDir::Next, &layout);
        assert_eq!(state.current, 0);
        assert_eq!(state.scroll, 0);
        // Mouse hit testing agrees with the drawn rows.
        let tile = layout.tile_rect(3, state.scroll);
        let (x, y) = ((tile.left + tile.right) / 2, (tile.top + tile.bottom) / 2);
        assert_eq!(state.hit_test(x, y, &layout), Some(3));
        assert_eq!(state.hit_test(layout.grid.left - 1, y, &layout), None);
    }

    #[test]
    fn submit_resolves_alias_email_and_multi_selection() {
        let engines = default_engines();
        let mut state = PanelState::default();
        state.reset(&engines);

        state.set_query("rust @gg");
        state.apply_filter(&engines);
        match state.submit(&engines) {
            SubmitOutcome::Open(urls) => {
                assert_eq!(urls, vec!["https://www.google.com/search?q=rust"]);
            }
            SubmitOutcome::KeepOpen => panic!("expected google url"),
        }

        // E-mail style text keeps the full query and restores all engines.
        state.set_query("a@b.com");
        state.apply_filter(&engines);
        match state.submit(&engines) {
            SubmitOutcome::Open(urls) => {
                assert_eq!(urls, vec!["https://www.google.com/search?q=a%40b.com"]);
            }
            SubmitOutcome::KeepOpen => panic!("expected url"),
        }
        assert!(!state.filtered);
        assert_eq!(state.visible.len(), 24);

        // Only an alias without keyword keeps the panel open.
        state.set_query("@gg");
        assert_eq!(state.submit(&engines), SubmitOutcome::KeepOpen);
        state.set_query("   ");
        assert_eq!(state.submit(&engines), SubmitOutcome::KeepOpen);

        // Multi-selection opens every selected engine in visible order.
        state.set_query("wind");
        state.apply_filter(&engines);
        state.toggle_multi(0);
        state.toggle_multi(2);
        match state.submit(&engines) {
            SubmitOutcome::Open(urls) => {
                assert_eq!(urls.len(), 2);
                assert!(urls[0].starts_with("https://www.google.com/"));
                assert!(urls[1].starts_with("https://search.bilibili.com/"));
            }
            SubmitOutcome::KeepOpen => panic!("expected two urls"),
        }
        // Clicking a tile opens just that engine.
        match state.open_at(1, &engines) {
            SubmitOutcome::Open(urls) => {
                assert_eq!(urls, vec!["https://www.baidu.com/s?wd=wind"]);
            }
            SubmitOutcome::KeepOpen => panic!("expected baidu url"),
        }
    }

    #[test]
    fn navigation_and_select_all_drive_highlight_state() {
        let engines = default_engines();
        let mut state = PanelState::default();
        state.reset(&engines);
        let layout = layout_at(0, 0, 620, 420, 1.0, &SearchSettings::default());
        // The first row is the submit target but is not highlighted initially.
        assert_eq!(state.current, 0);
        assert!(!state.nav_active);
        assert!(state.move_selection(MoveDir::Next, &layout));
        assert!(state.nav_active, "arrow keys activate the highlight");
        assert_eq!(state.current, 1);
        // Filtering rebuilds the list and drops the keyboard highlight.
        state.set_query("wind @gg");
        state.apply_filter(&engines);
        assert!(!state.nav_active);
        assert_eq!(state.current, 0);
        // Ctrl+A selects every visible engine; a second call is a no-op.
        // selected stores indices into visible (here: Google, 谷歌图片),
        // not into the full engine list.
        assert_eq!(state.visible, vec![0, 6]);
        assert!(state.select_all());
        assert_eq!(state.selected, vec![0, 1]);
        assert!(state.nav_active);
        assert!(!state.select_all(), "already fully selected");
    }

    #[test]
    fn layout_stays_inside_content_bounds_at_multiple_sizes_and_dpi() {
        let settings = SearchSettings::default();
        for scale in [1.0f32, 1.5, 2.0] {
            for (logical_w, logical_h) in [(420, 300), (820, 560), (1096, 728), (1600, 900)] {
                let width = px(scale, logical_w);
                let height = px(scale, logical_h);
                let layout = layout_at(20, 20, width, height, scale, &settings);
                assert!(layout.bar.left >= 20 && layout.bar.right <= 20 + width);
                assert!(layout.edit.left >= layout.bar.left && layout.edit.right <= layout.bar.right);
                assert!(layout.edit.top >= layout.bar.top && layout.edit.bottom <= layout.bar.bottom);
                assert!(layout.grid.top > layout.divider_y);
                assert!(layout.grid.bottom > layout.grid.top, "grid keeps a positive viewport");
                assert_eq!(layout.columns, 1);
                assert_eq!(layout.tile_w, width);
                assert_eq!(layout.grid.bottom, 20 + height);
                let row = layout.tile_rect(layout.columns - 1, 0);
                assert!(row.right <= layout.grid.right + 1);
                assert!(row.left >= layout.grid.left);
            }
        }
    }

    #[test]
    fn content_size_follows_wallpaper_and_clamps_to_work_area() {
        let settings = SearchSettings::default();
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let (w, h, scale) = content_size(&settings, Some((1096, 728)), work, 96);
        assert_eq!((w, h), (1096, 728));
        assert_eq!(scale, 1.0);

        let (w, h, _) = content_size(&settings, Some((4000, 2000)), work, 96);
        assert!(w <= 1920 && h <= 1040);
        assert!((w as f32 / h as f32 - 2.0).abs() < 0.02);

        let mut fixed = settings.clone();
        fixed.panel.size_mode = "fixed".into();
        fixed.panel.width = 800;
        fixed.panel.height = 500;
        let (w, h, scale) = content_size(&fixed, Some((1096, 728)), work, 144);
        assert_eq!(scale, 1.5);
        assert_eq!((w, h), (800, 500), "fixed size is in physical pixels");

        fixed.panel.width = 1080;
        fixed.panel.height = 607;
        let (w, h, _) = content_size(&fixed, None, work, 120);
        assert_eq!((w, h), (1080, 607), "125% DPI must not enlarge the panel");
    }

    #[test]
    fn shadow_padding_follows_configuration() {
        let mut settings = SearchSettings::default();
        let pad = shadow_padding(1.0, &settings);
        assert!(pad >= 22, "default shadow needs room to fade, saw {pad}");

        settings.panel.shadow = false;
        assert_eq!(shadow_padding(1.5, &settings), 0);
        settings.panel.shadow = true;
        settings.panel.shadow_opacity = 0;
        assert_eq!(shadow_padding(1.0, &settings), 0);
        settings.panel.shadow_opacity = 50;
        settings.panel.shadow_blur = 0;
        assert_eq!(shadow_padding(1.0, &settings), 0);
        settings.panel.shadow_blur = 4;
        settings.panel.shadow_y = 0;
        assert_eq!(shadow_padding(2.0, &settings), 21);
    }
}
