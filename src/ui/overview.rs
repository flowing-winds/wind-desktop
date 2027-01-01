//! Screen picker and page indicators. Previews share one wallpaper bitmap.
//! They never enumerate, decode or draw application icons.
use super::*;
use windows_sys::Win32::Graphics::GdiPlus::GdipSetClipPath;

const PER_PAGE: usize = 6;
const BLUE: u32 = 0xff0a84ff;
const SWATCHES: [u32; 5] = [0xff55aaff, 0xffffb64b, 0xffb194ed, 0xff61cfad, 0xfffa8591];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverviewAction {
    None,
    Close,
    Create,
    Select(String),
    Page(usize),
}

struct Thumbnail {
    image: *mut GpImage,
    size: (i32, i32),
}

impl Drop for Thumbnail {
    fn drop(&mut self) { unsafe { GdipDisposeImage(self.image); } }
}

pub(super) struct Overview {
    page: usize,
    wheel: i32,
    panel: Option<RECT>,
    hits: Vec<(RECT, OverviewAction)>,
    hovered: OverviewAction,
    preview: Option<Thumbnail>,
}

impl Overview {
    pub(super) fn clear_hover(&mut self) -> bool {
        let changed = self.hovered != OverviewAction::None;
        self.hovered = OverviewAction::None;
        changed
    }

    fn hit(&self, x: i32, y: i32) -> OverviewAction {
        self.hits.iter().find(|(r, _)| point_in_rect(x, y, *r))
            .map(|(_, action)| action.clone()).unwrap_or(OverviewAction::None)
    }

    fn turn(&mut self, page: usize) -> bool {
        if self.page == page { return false; }
        self.page = page;
        self.clear_hover();
        self.hits.clear();
        true
    }
}

struct Layout {
    panel: RECT,
    close: RECT,
    add: RECT,
    cards: Vec<RECT>,
    pages: Vec<RECT>,
    inset: i32,
    label: i32,
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> RECT {
    RECT { left: x, top: y, right: x + width, bottom: y + height }
}

fn bounds(r: RECT) -> RectF {
    RectF { X: r.left as f32, Y: r.top as f32,
        Width: (r.right-r.left) as f32, Height: (r.bottom-r.top) as f32 }
}

fn center(r: RECT) -> (i32, i32) { ((r.left+r.right)/2, (r.top+r.bottom)/2) }

fn rounded(g: *mut GpGraphics, r: RECT, radius: i32, color: u32) {
    fill_round_rect(g, r.left, r.top, r.right, r.bottom, radius, color);
}

fn ring(g: *mut GpGraphics, r: RECT, radius: i32, color: u32, width: f32) {
    stroke_round_rect(g, r.left, r.top, r.right, r.bottom, radius, color, width);
}

fn circle(g: *mut GpGraphics, x: i32, y: i32, d: i32, color: u32) {
    rounded(g, rect(x - d/2, y - d/2, d, d), d/2, color);
}

impl Layout {
    fn new(client: RECT, dpi: u32, count: usize, page: usize) -> Self {
        let px = |v| scale_px(v, dpi);
        let width = client.right - client.left;
        let height = client.bottom - client.top;
        let columns = count.clamp(1, 3) as i32;
        let rows = if count > 3 { 2 } else { 1 };
        let pages = count.div_ceil(PER_PAGE);
        let pad = px(22);
        let gap = px(14);
        let header = px(66);
        let footer = if pages > 1 { px(43) } else { pad };
        let inset = px(10);
        let label = px(40);
        let available = (width - 4*pad - (columns-1)*gap) / columns;
        let max_height = (height - 2*pad - header - footer - (rows-1)*gap) / rows;
        let card_w = available.min(px(248)).max(1);
        let card_h = ((card_w-2*inset)*9/16 + inset + label).min(max_height).max(1);
        let panel_w = columns*card_w + 2*pad + (columns-1)*gap;
        let panel_h = header + rows*card_h + (rows-1)*gap + footer;
        let (cx, cy) = center(client);
        let panel = rect(cx-panel_w/2, cy-panel_h/2, panel_w, panel_h);
        let button = px(32);
        let y = panel.top + (header-button)/2;
        let add = rect(panel.left + pad, y, button, button);
        let close = rect(panel.right - pad - button, y, button, button);
        let visible = count.saturating_sub(page*PER_PAGE).min(PER_PAGE);
        let cards = (0..visible as i32).map(|i| {
            rect(panel.left + pad + (i%columns)*(card_w+gap),
                panel.top + header + (i/columns)*(card_h+gap), card_w, card_h)
        }).collect();
        let step = px(24).min((panel_w - 2*pad) / pages.max(1) as i32).max(1);
        let pages = if pages <= 1 { Vec::new() } else {
            (0..pages as i32).map(|i| rect(cx - pages as i32 * step/2 + i*step,
                panel.bottom - footer, step, footer)).collect()
        };
        Self { panel, close, add, cards, pages, inset, label }
    }

    fn image(&self, card: RECT) -> RECT {
        RECT { left: card.left+self.inset, top: card.top+self.inset,
            right: card.right-self.inset, bottom: card.bottom-self.label }
    }
}

impl LauncherUi {
    pub fn clock_at(&self, x: i32, y: i32, client: RECT, theme: &Theme) -> bool {
        if !theme.clock.show || self.modal_active() { return false; }
        let size = self.px(theme.clock.size_px());
        let half = size * 3/2 + self.px(12);
        point_in_rect(x, y, rect(center(client).0 - half, client.top + self.px(CONTENT_TOP),
            half*2, size + self.px(18)))
    }

    pub fn overview_active(&self) -> bool { self.overview.is_some() }

    pub fn open_overview(&mut self, library: &Library) {
        self.cancel_group_transition();
        self.cancel_pointer();
        self.reset_hover();
        self.wheel_remainder = 0;
        let index = library.categories.iter().position(|c| c.id == self.current_category).unwrap_or(0);
        self.overview = Some(Overview { page: index / PER_PAGE, wheel: 0, panel: None, hits: Vec::new(),
            hovered: OverviewAction::None, preview: None });
    }

    pub fn close_overview(&mut self) { self.overview = None; }

    pub fn overview_action(&self, x: i32, y: i32) -> OverviewAction {
        let Some(view) = &self.overview else { return OverviewAction::None; };
        if view.panel.is_some_and(|r| !point_in_rect(x, y, r)) { return OverviewAction::Close; }
        view.hit(x, y)
    }

    pub fn overview_mouse_move(&mut self, x: i32, y: i32) -> bool {
        let Some(view) = &mut self.overview else { return false; };
        let next = view.hit(x, y);
        if view.hovered == next { return false; }
        view.hovered = next;
        true
    }

    pub fn overview_page(&mut self, page: usize) {
        if let Some(view) = self.overview.as_mut() { view.turn(page); }
    }

    pub fn overview_wheel(&mut self, delta: i32, library: &Library) -> bool {
        let Some(view) = &mut self.overview else { return false; };
        let pages = library.categories.len().div_ceil(PER_PAGE);
        if pages < 2 { return false; }
        view.wheel += delta;
        let steps = view.wheel / 120;
        view.wheel %= 120;
        view.turn((view.page as i64 - steps as i64).rem_euclid(pages as i64) as usize)
    }

    pub(super) fn paint_page_dots(&mut self, g: *mut GpGraphics, library: &Library, theme: &Theme) {
        self.category_hits.clear();
        let Some(grid) = self.grid else { return; };
        let count = library.categories.len() as i32;
        if count < 1 { return; }
        let width = grid.viewport.right - grid.viewport.left;
        let step = self.px(34).min(width/count).max(1);
        let left = grid.viewport.left + (width - step*count)/2;
        let dragging = self.item_drag_cursor().is_some();
        let dot_color = parse_hex_argb(&theme.page_dot_color).unwrap_or(0xffffffff);
        let dot_red = ((dot_color >> 16) & 0xff) as u8;
        let dot_green = ((dot_color >> 8) & 0xff) as u8;
        let dot_blue = (dot_color & 0xff) as u8;
        for (index, category) in library.categories.iter().enumerate() {
            let hit = rect(left+index as i32*step, grid.dots_top, step, grid.fixed_top-grid.dots_top);
            let (x, y) = center(hit);
            let current = category.id == self.current_category;
            let hover = self.hovered_category.as_ref() == Some(&category.id);
            let diameter = self.px(if hover && dragging && !current { 17 }
                else if hover { 11 } else if current { 9 } else { 7 });
            circle(g, x, y+self.px(1), diameter+self.px(3), argb(15,23,42,45));
            if current || hover { circle(g, x, y, diameter+self.px(5), argb(dot_red, dot_green, dot_blue, 42)); }
            circle(g, x, y, diameter, if hover && dragging { argb(dot_red, dot_green, dot_blue, 220) }
                else if current || hover { argb(dot_red, dot_green, dot_blue, 255) }
                else { argb(dot_red, dot_green, dot_blue, 148) });
            self.category_hits.push(CategoryHit { category_id: category.id.clone(), rect: hit });
        }
    }

    fn make_preview(&self, width: i32, height: i32, data: &AppData) -> Option<Thumbnail> {
        if width < 1 || height < 1 { return None; }
        let mut bitmap = null_mut();
        let mut g = null_mut();
        unsafe {
            if GdipCreateBitmapFromScan0(width, height, 0, 0x000e200b, null_mut(), &mut bitmap) != 0
                || bitmap.is_null() { return None; }
            let preview = Thumbnail { image: bitmap as *mut GpImage, size: (width, height) };
            if GdipGetImageGraphicsContext(preview.image, &mut g) != 0 || g.is_null() { return None; }
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
            let path = rounded_rect_path(0, 0, width, height, self.px(8));
            if !path.is_null() {
                GdipSetClipPath(g, path, CombineModeReplace);
                GdipDeletePath(path);
            }
            if self.background_image.is_null() {
                self.paint_background(g, rect(0, 0, width, height), data);
            } else {
                // Centre crop instead of stretching an ultrawide or portrait wallpaper.
                let (w, h) = self.background_size;
                let scale = (width as f64 / w as f64).max(height as f64 / h as f64);
                let sw = (width as f64 / scale).round() as i32;
                let sh = (height as f64 / scale).round() as i32;
                GdipDrawImageRectRectI(g, self.background_image, 0, 0, width, height,
                    (w-sw)/2, (h-sh)/2, sw, sh, UnitPixel, null_mut(), 0, null_mut());
            }
            let gap = self.px(3);
            let side = self.px(12).min((width-8*gap)/5).min(height/5).max(1);
            let strip_w = 5*side + 6*gap;
            let strip_h = side + 2*gap;
            let x = (width-strip_w)/2;
            let y = height - strip_h - self.px(9);
            let strip = rect(x, y, strip_w, strip_h);
            rounded(g, strip, self.px(6), argb(30,32,44,132));
            ring(g, strip, self.px(6), argb(255,255,255,104), 1.0);
            for (i, color) in SWATCHES.iter().enumerate() {
                rounded(g, rect(x + gap + i as i32*(side+gap), y+gap, side, side), self.px(3), *color);
            }
            GdipDeleteGraphics(g);
            Some(preview)
        }
    }

    pub(super) fn paint_overview(&mut self, g: *mut GpGraphics, client: RECT, data: &AppData) {
        let Some(mut view) = self.overview.take() else { return; };
        let px = |v| self.px(v);
        let categories = &data.library.categories;
        let layout = Layout::new(client, self.dpi, categories.len(), view.page);
        let panel = layout.panel;
        let dark = data.settings.theme.mode == "dark";
        let ink = if dark { 0xfff4f5f9 } else { 0xff22232a };
        let line = if dark { 0x32ffffff } else { 0x1f101426 };
        let accent = if dark { 0xff409cff } else { BLUE };
        let unit = self.dpi as f32 / 96.0;
        fill_rect(g, client.left, client.top, client.right, client.bottom, argb(10,14,25,100));
        for (spread, alpha) in [(20, 6), (12, 10), (6, 14), (2, 24)] {
            let s = px(spread);
            let dy = px(7);
            rounded(g, RECT { left: panel.left-s, top: panel.top-s+dy,
                right: panel.right+s, bottom: panel.bottom+s+dy }, px(24)+s, argb(0,0,0,alpha));
        }
        rounded(g, panel, px(24), if dark { 0xfa27282e } else { 0xfbf6f6f8 });
        ring(g, panel, px(24), if dark { 0x48ffffff } else { 0xc0ffffff }, unit);
        view.panel = Some(panel);
        view.hits.clear();
        draw_text_cached(g, &self.ui_face, px(18), true, "屏幕总览",
            bounds(RECT { left: layout.close.right, right: layout.add.left,
                top: layout.close.top, bottom: layout.close.bottom }), ink,
            StringAlignmentCenter, StringAlignmentCenter, false);

        for (r, action) in [(layout.close, OverviewAction::Close), (layout.add, OverviewAction::Create)] {
            let hover = view.hovered == action;
            let add = action == OverviewAction::Create;
            let (cx, cy) = center(r);
            let bg = if hover && add { BLUE } else if hover { 0xffff6059 }
                else if dark { 0x20ffffff } else { 0x10111828 };
            rounded(g, r, px(16), bg);
            let color = if hover { 0xffffffff } else if add { accent } else { ink };
            let size = px(if add { 7 } else { 5 });
            let dx = if add { 0 } else { size };
            draw_line(g, cx-size, cy-dx, cx+size, cy+dx, color, 1.8*unit);
            draw_line(g, cx+dx, cy-size, cx-dx, cy+size, color, 1.8*unit);
            view.hits.push((r, action));
        }

        for (index, &card) in layout.cards.iter().enumerate() {
            let category = &categories[view.page*PER_PAGE+index];
            let action = OverviewAction::Select(category.id.clone());
            let active = category.id == self.current_category;
            let hover = view.hovered == action;
            let bg = match (dark, active, hover) {
                (true, true, _) => 0xff203f61,
                (true, false, true) => 0xff41434b,
                (true, false, false) => 0xff33353b,
                (false, true, _) => 0xffe7f3ff,
                (false, false, true) => 0xffffffff,
                (false, false, false) => 0xfffcfcfd,
            };
            rounded(g, card, px(14), bg);
            ring(g, card, px(14), if active { accent } else if hover { 0x800a84ff } else { line },
                if active { 2.2*unit } else { unit });
            let image = layout.image(card);
            let size = (image.right-image.left, image.bottom-image.top);
            if view.preview.as_ref().map(|thumb| thumb.size) != Some(size) {
                view.preview = self.make_preview(size.0, size.1, data);
            }
            if let Some(thumb) = &view.preview {
                unsafe { GdipDrawImageRectI(g, thumb.image, image.left, image.top, size.0, size.1); }
            }
            ring(g, image, px(8), line, unit);
            let label = RECT { top: image.bottom, bottom: card.bottom, ..image };
            draw_text_cached(g, &self.ui_face, px(15), active, &category.label, bounds(label),
                ink, StringAlignmentCenter, StringAlignmentCenter, true);
            if active {
                let (x, y) = (card.right-px(5), card.top+px(5));
                circle(g, x, y+px(1), px(25), 0x22000000);
                circle(g, x, y, px(22), BLUE);
                draw_line(g, x-px(5), y, x-px(1), y+px(4), 0xffffffff, 2.0*unit);
                draw_line(g, x-px(2), y+px(4), x+px(5), y-px(4), 0xffffffff, 2.0*unit);
            }
            view.hits.push((card, action));
        }
        let dot_color = parse_hex_argb(&data.settings.theme.page_dot_color).unwrap_or(accent);
        let dot_red = ((dot_color >> 16) & 0xff) as u8;
        let dot_green = ((dot_color >> 8) & 0xff) as u8;
        let dot_blue = (dot_color & 0xff) as u8;
        for (index, &r) in layout.pages.iter().enumerate() {
            let (x, y) = center(r);
            let action = OverviewAction::Page(index);
            circle(g, x, y, px(if view.page == index { 8 } else { 6 }),
                if view.page == index || view.hovered == action { argb(dot_red, dot_green, dot_blue, 255) }
                else { argb(dot_red, dot_green, dot_blue, 148) });
            view.hits.push((r, action));
        }
        self.overview = Some(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_opens_picker_and_all_actions_use_the_rendered_bounds() {
        let mut data = AppData { settings: crate::models::Settings::default(), library: Library::default(),
            paths: crate::storage::StoragePaths::discover().unwrap() };
        data.settings.theme.clock.show = true;
        for index in 1..8 {
            data.library.categories.push(Category { id: format!("group-{index}"),
                label: format!("分组 {index}"), ..Category::default() });
        }
        let mut ui = LauncherUi::new(&data, 96);
        let client = rect(0, 0, 1200, 800);
        assert!(ui.clock_at(600, 65, client, &data.settings.theme));
        assert!(!ui.clock_at(20, 65, client, &data.settings.theme));
        ui.open_overview(&data.library);
        assert!(!ui.pointer_down(300, 350, false, false));
        let paint = |ui: &mut LauncherUi| {
            super::super::name_labels::tests::render(1200, 800, 0xff535370,
                |g| ui.paint_overview(g, client, &data));
        };
        paint(&mut ui);
        let layout = Layout::new(client, 96, 8, 0);
        let action = |ui: &LauncherUi, r| {
            let (x, y) = center(r);
            ui.overview_action(x, y)
        };
        assert_eq!(action(&ui, layout.close), OverviewAction::Close);
        assert_eq!(action(&ui, layout.add), OverviewAction::Create);
        assert_eq!(action(&ui, layout.cards[1]), OverviewAction::Select("group-1".into()));
        assert_eq!(action(&ui, layout.pages[1]), OverviewAction::Page(1));
        assert_eq!(ui.overview_action(0, 0), OverviewAction::Close);
        let preview = ui.overview.as_ref().unwrap().preview.as_ref().unwrap().image;
        assert!(ui.overview_wheel(-120, &data.library));
        paint(&mut ui);
        assert_eq!(ui.overview.as_ref().unwrap().preview.as_ref().unwrap().image, preview);
        assert_eq!(action(&ui, layout.cards[0]), OverviewAction::Select("group-6".into()));
        ui.close_overview();
        assert!(!ui.modal_active());
    }

    #[test]
    fn picker_has_three_columns_and_a_separate_header_at_each_scale() {
        for dpi in [96, 120, 144, 192] {
            let client = rect(0, 0, 1920, 1080);
            let layout = Layout::new(client, dpi, 7, 0);
            assert_eq!(layout.cards.len(), 6);
            assert_eq!(layout.pages.len(), 2);
            assert!(layout.panel.left >= 0 && layout.panel.top >= 0);
            assert!(layout.close.bottom < layout.cards[0].top);
            assert!(layout.close.left > layout.add.right);
            assert_eq!(layout.cards[0].top, layout.cards[2].top);
            assert!(layout.cards[3].top > layout.cards[0].bottom);
            assert!(layout.cards[5].bottom <= layout.pages[0].top);
            assert_eq!(Layout::new(client, dpi, 7, 1).cards.len(), 1);
        }
    }
}
