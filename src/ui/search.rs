use std::collections::HashMap;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipClosePathFigure, GdipCreatePath, GdipCreatePen1, GdipDeletePath, GdipDeletePen,
    GdipDrawPath, GdipRestoreGraphics, GdipSaveGraphics, GdipSetClipRectI, CombineModeIntersect,
    FillModeWinding, GpGraphics, GpPath, GpPen, RectF, StringAlignmentCenter, StringAlignmentFar,
    StringAlignmentNear, UnitPixel,
};

use super::{
    argb, draw_item_letter_opacity, draw_line, draw_text_cached, fill_rect, fill_round_rect, item_icon_text,
    item_tile_color, parse_hex_argb, point_in_rect, pop_text_clip, push_text_clip, stroke_round_rect,
    CACHE_ICON_PIXELS, ImageOpacity, LauncherUi,
};
use crate::models::{Item, Library};
use crate::storage::AppData;

pub const SEARCH_MAX_RESULTS: usize = 50;
const SEARCH_VISIBLE_ROWS: usize = 7;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub item_id: String,
    pub category_id: String,
    pub score: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchAction {
    None,
    Open(String),
    Close,
}

#[derive(Clone, Debug)]
pub(super) struct SearchState {
    query: String,
    results: Vec<SearchResult>,
    total: usize,
    selected: usize,
    scroll: usize,
    hover: Option<usize>,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            query: String::new(),
            results: Vec::new(),
            total: 0,
            selected: 0,
            scroll: 0,
            hover: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct SearchLayout {
    pub panel: RECT,
    pub input: RECT,
    pub edit: RECT,
    pub list: RECT,
    pub list_view: RECT,
    pub footer: RECT,
    pub row_height: i32,
    pub visible_rows: usize,
    pub scale: f32,
}

struct SearchPalette {
    backdrop: u32,
    shadow: u32,
    panel: u32,
    border: u32,
    fg: u32,
    muted: u32,
    field: u32,
    field_border: u32,
    accent: u32,
    line: u32,
    selected: u32,
    hover: u32,
    pill_bg: u32,
    pill_text: u32,
    warning: u32,
}

impl SearchPalette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                backdrop: argb(2, 6, 23, 150),
                shadow: argb(0, 0, 0, 72),
                panel: 0xff181e2a,
                border: 0xff323c4e,
                fg: 0xffeef2ff,
                muted: 0xffa4b0c4,
                field: 0xff252e40,
                field_border: 0xff323c4e,
                accent: 0xffa5b4fc,
                line: 0xff323c4e,
                selected: argb(129, 140, 248, 46),
                hover: argb(129, 140, 248, 24),
                pill_bg: argb(129, 140, 248, 36),
                pill_text: 0xffa5b4fc,
                warning: 0xfff59e0b,
            }
        } else {
            Self {
                backdrop: argb(15, 23, 42, 104),
                shadow: argb(15, 23, 42, 28),
                panel: 0xffffffff,
                border: 0xffe2e8f0,
                fg: 0xff0f172a,
                muted: 0xff64748b,
                field: 0xfff1f5f9,
                field_border: 0xffe2e8f0,
                accent: 0xff4f46e5,
                line: 0xffe2e8f0,
                selected: argb(99, 102, 241, 34),
                hover: argb(99, 102, 241, 16),
                pill_bg: argb(99, 102, 241, 26),
                pill_text: 0xff4f46e5,
                warning: 0xfff59e0b,
            }
        }
    }
}

fn is_boundary(character: Option<char>) -> bool {
    match character {
        None => true,
        Some(value) => matches!(value, ' ' | '/' | '\\' | '-' | '_' | '.' | ':' | '：' | '·'),
    }
}

pub(super) fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    fuzzy_score_lower(&query.to_lowercase(), &text.to_lowercase())
}

fn fuzzy_score_lower(query: &str, text: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    if let Some(index) = text.find(query) {
        let mut score = 100 - index.min(30) as i32;
        if index == 0 {
            score += 30;
        } else if is_boundary(text[..index].chars().next_back()) {
            score += 15;
        }
        return Some(score);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut cursor = 0usize;
    let mut previous: Option<usize> = None;
    let mut score = 0i32;
    for ch in query.chars() {
        let offset = chars.get(cursor..)?.iter().position(|candidate| *candidate == ch)?;
        let hit = cursor + offset;
        match previous {
            Some(last) if hit == last + 1 => score += 6,
            Some(last) => score -= ((hit - last - 1) / 4).min(8) as i32,
            None if hit == 0 => score += 8,
            None => {}
        }
        if hit == 0 && previous.is_some() {
            score += 8;
        }
        previous = Some(hit);
        cursor = hit + 1;
    }
    Some(score.max(1))
}

fn token_score(token: &str, name: &str, path: &str, category: &str) -> Option<i32> {
    let mut best: Option<i32> = None;
    for (text, weight) in [(name, 3), (category, 2), (path, 1)] {
        if let Some(score) = fuzzy_score_lower(token, text) {
            let weighted = score * weight;
            if best.map_or(true, |current| weighted > current) {
                best = Some(weighted);
            }
        }
    }
    best
}

pub(super) fn search_library(library: &Library, query: &str) -> (Vec<SearchResult>, usize) {
    let tokens: Vec<String> = query.split_whitespace().map(|token| token.to_lowercase()).collect();
    if tokens.is_empty() {
        return (Vec::new(), 0);
    }
    let phrase = query.trim().to_lowercase();
    let labels: HashMap<&str, &str> = library
        .categories
        .iter()
        .map(|category| (category.id.as_str(), category.label.as_str()))
        .collect();
    let mut matches: Vec<SearchResult> = Vec::new();
    for item in &library.items {
        let label = labels.get(item.category.as_str()).copied().unwrap_or(item.category.as_str());
        let name = item.name.to_lowercase();
        let path = item.path.to_lowercase();
        let category = label.to_lowercase();
        let mut total = 0i32;
        let mut matched = true;
        for token in &tokens {
            match token_score(token, &name, &path, &category) {
                Some(score) => total += score,
                None => {
                    matched = false;
                    break;
                }
            }
        }
        if !matched {
            continue;
        }
        if tokens.len() > 1 {
            if let Some(score) = fuzzy_score_lower(&phrase, &name) {
                total += score;
            }
        }
        matches.push(SearchResult {
            item_id: item.id.clone(),
            category_id: item.category.clone(),
            score: total,
        });
    }
    let total = matches.len();
    matches.sort_by(|left, right| right.score.cmp(&left.score));
    matches.truncate(SEARCH_MAX_RESULTS);
    (matches, total)
}

fn draw_search_glyph(graphics: *mut GpGraphics, center_x: i32, center_y: i32, radius: i32, color: u32, width: f32) {
    let radius = radius.max(2);
    let diameter = (radius * 2) as f32;
    let left = (center_x - radius) as f32;
    let top = (center_y - radius) as f32;
    unsafe {
        let mut path: *mut GpPath = null_mut();
        if GdipCreatePath(FillModeWinding, &mut path) == 0 && !path.is_null() {
            GdipAddPathArc(path, left, top, diameter, diameter, 180.0, 90.0);
            GdipAddPathArc(path, left, top, diameter, diameter, 270.0, 90.0);
            GdipAddPathArc(path, left, top, diameter, diameter, 0.0, 90.0);
            GdipAddPathArc(path, left, top, diameter, diameter, 90.0, 90.0);
            GdipClosePathFigure(path);
            let mut pen: *mut GpPen = null_mut();
            if GdipCreatePen1(color, width, UnitPixel, &mut pen) == 0 && !pen.is_null() {
                GdipDrawPath(graphics, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }
    let start_x = center_x + radius * 7 / 10;
    let start_y = center_y + radius * 7 / 10;
    let end_x = center_x + radius * 17 / 10;
    let end_y = center_y + radius * 17 / 10;
    draw_line(graphics, start_x, start_y, end_x, end_y, color, width);
}

impl LauncherUi {
    pub fn search_active(&self) -> bool {
        self.search.is_some()
    }

    pub fn open_search(&mut self) {
        self.cancel_group_transition();
        self.cancel_pointer();
        self.card_motions.clear();
        self.reset_hover();
        self.hide_sidebar();
        self.search = Some(SearchState::default());
    }

    pub fn close_search(&mut self) {
        self.search = None;
    }

    pub fn set_search_query(&mut self, query: &str, library: &Library) -> bool {
        let Some(state) = self.search.as_mut() else { return false; };
        if state.query == query {
            return false;
        }
        let (results, total) = search_library(library, query);
        state.query = query.to_string();
        state.results = results;
        state.total = total;
        state.selected = 0;
        state.scroll = 0;
        state.hover = None;
        true
    }

    pub fn search_activate(&self) -> Option<String> {
        let state = self.search.as_ref()?;
        state.results.get(state.selected).map(|result| result.item_id.clone())
    }

    pub fn search_move(&mut self, delta: i32, client: RECT) -> bool {
        let layout = self.search_layout(client);
        let visible = layout.visible_rows.max(1);
        let Some(state) = self.search.as_mut() else { return false; };
        if state.results.is_empty() {
            return false;
        }
        let previous_selected = state.selected;
        let previous_scroll = state.scroll;
        let last = state.results.len() as i32 - 1;
        let selected = (state.selected as i32 + delta).clamp(0, last) as usize;
        let max_scroll = state.results.len().saturating_sub(visible);
        let mut scroll = state.scroll.min(max_scroll);
        if selected < scroll {
            scroll = selected;
        } else if selected >= scroll + visible {
            scroll = selected + 1 - visible;
        }
        state.selected = selected;
        state.scroll = scroll.min(max_scroll);
        previous_selected != state.selected || previous_scroll != state.scroll
    }

    pub fn search_scroll(&mut self, delta: i32, client: RECT) -> bool {
        let steps = delta / 120;
        if steps == 0 {
            return false;
        }
        let layout = self.search_layout(client);
        let visible = layout.visible_rows.max(1);
        let Some(state) = self.search.as_mut() else { return false; };
        if state.results.is_empty() {
            return false;
        }
        let max_scroll = state.results.len().saturating_sub(visible);
        let next = (state.scroll as i32 - steps).clamp(0, max_scroll as i32) as usize;
        if next == state.scroll {
            return false;
        }
        state.scroll = next;
        state.hover = None;
        true
    }

    fn search_row_at(&self, layout: &SearchLayout, x: i32, y: i32) -> Option<usize> {
        let state = self.search.as_ref()?;
        if state.results.is_empty() || layout.visible_rows == 0 || !point_in_rect(x, y, layout.list) {
            return None;
        }
        let row = ((y - layout.list.top) / layout.row_height.max(1)) as usize;
        if row >= layout.visible_rows {
            return None;
        }
        let index = state.scroll + row;
        (index < state.results.len()).then_some(index)
    }

    pub fn search_mouse_move(&mut self, x: i32, y: i32, client: RECT) -> bool {
        let layout = self.search_layout(client);
        let hovered = self.search_row_at(&layout, x, y);
        let Some(state) = self.search.as_mut() else { return false; };
        if state.hover == hovered {
            return false;
        }
        state.hover = hovered;
        true
    }

    pub fn search_mouse_leave(&mut self) -> bool {
        let Some(state) = self.search.as_mut() else { return false; };
        if state.hover.is_none() {
            return false;
        }
        state.hover = None;
        true
    }

    pub fn search_click(&mut self, x: i32, y: i32, client: RECT) -> SearchAction {
        let layout = self.search_layout(client);
        if !point_in_rect(x, y, layout.panel) {
            return SearchAction::Close;
        }
        let Some(index) = self.search_row_at(&layout, x, y) else { return SearchAction::None; };
        let Some(state) = self.search.as_mut() else { return SearchAction::None; };
        state.selected = index;
        state
            .results
            .get(index)
            .map(|result| SearchAction::Open(result.item_id.clone()))
            .unwrap_or(SearchAction::None)
    }

    pub fn search_layout(&self, client: RECT) -> SearchLayout {
        let client_w = (client.right - client.left).max(1);
        let client_h = (client.bottom - client.top).max(1);
        let dpi_scale = self.dpi as f32 / 96.0;
        let fit = (client_w as f32 / 360.0).min(client_h as f32 / 360.0);
        let scale = dpi_scale.min(fit).max(0.3);
        let px = |value: i32| (value as f32 * scale).round() as i32;
        let panel_w = px(660)
            .min((client_w - px(32)).max(px(240)))
            .min(client_w)
            .max(1);
        let left = client.left + (client_w - panel_w) / 2;
        let header_h = px(78);
        let footer_h = px(38);
        let row_height = px(60).max(1);
        let list_pad = px(8);
        let top_margin = px(40).max(client_h * 12 / 100);
        let bottom_margin = px(16);
        let available_h = (client_h - top_margin - bottom_margin).max(px(140));
        let list_space = (available_h - header_h - footer_h - list_pad * 2).max(0);
        let max_rows = ((list_space / row_height).max(1) as usize).min(SEARCH_VISIBLE_ROWS);
        let results_len = self.search.as_ref().map(|state| state.results.len()).unwrap_or(0);
        let (visible_rows, list_h) = if results_len > 0 {
            let visible = results_len.min(max_rows);
            (visible, list_pad * 2 + visible as i32 * row_height)
        } else {
            (0, px(108).min(list_space.max(px(44))))
        };
        let panel_h = header_h + list_h + footer_h;
        let desired_top = client.top + top_margin;
        let max_top = (client.bottom - panel_h - bottom_margin).max(client.top + px(8));
        let top = desired_top.min(max_top).max(client.top + px(8));
        let panel = RECT { left, top, right: left + panel_w, bottom: top + panel_h };
        let input = RECT {
            left: panel.left + px(16),
            top: panel.top + px(16),
            right: panel.right - px(16),
            bottom: panel.top + px(16) + px(46),
        };
        let edit = RECT {
            left: input.left + px(42),
            top: input.top + px(8),
            right: input.right - px(12),
            bottom: input.bottom - px(8),
        };
        let list_view = RECT {
            left: panel.left,
            top: panel.top + header_h,
            right: panel.right,
            bottom: panel.top + header_h + list_h,
        };
        let list = RECT {
            left: panel.left + px(8),
            top: list_view.top + list_pad,
            right: panel.right - px(8),
            bottom: list_view.top + list_pad + visible_rows as i32 * row_height,
        };
        let footer = RECT {
            left: panel.left,
            top: list_view.bottom,
            right: panel.right,
            bottom: list_view.bottom + footer_h,
        };
        SearchLayout { panel, input, edit, list, list_view, footer, row_height, visible_rows, scale }
    }

    pub(super) fn paint_search(&mut self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData) {
        let layout = self.search_layout(client);
        let Some(state) = self.search.as_ref() else { return; };
        let query_empty = state.query.trim().is_empty();
        let total = state.total;
        let results = state.results.clone();
        let hover = state.hover;
        let visible = layout.visible_rows.max(1);
        let max_scroll = results.len().saturating_sub(visible);
        let selected = if results.is_empty() { 0 } else { state.selected.min(results.len() - 1) };
        let mut scroll = state.scroll.min(max_scroll);
        if !results.is_empty() {
            if selected < scroll {
                scroll = selected;
            } else if selected >= scroll + visible {
                scroll = selected + 1 - visible;
            }
            scroll = scroll.min(max_scroll);
        }
        if let Some(state) = self.search.as_mut() {
            state.scroll = scroll;
            state.selected = selected;
        }
        let px = |value: i32| (value as f32 * layout.scale).round() as i32;
        let dark = app_data.settings.theme.mode == "dark";
        let palette = SearchPalette::new(dark);
        let line_width = layout.scale.max(0.5);

        fill_rect(graphics, client.left, client.top, client.right, client.bottom, palette.backdrop);
        let radius = px(18);
        fill_round_rect(graphics, layout.panel.left + px(4), layout.panel.top + px(10),
            layout.panel.right + px(4), layout.panel.bottom + px(10), radius, palette.shadow);
        fill_round_rect(graphics, layout.panel.left, layout.panel.top, layout.panel.right,
            layout.panel.bottom, radius, palette.panel);
        stroke_round_rect(graphics, layout.panel.left, layout.panel.top, layout.panel.right,
            layout.panel.bottom, radius, palette.border, line_width);
        fill_round_rect(graphics, layout.input.left, layout.input.top, layout.input.right,
            layout.input.bottom, px(12), palette.field);
        stroke_round_rect(graphics, layout.input.left, layout.input.top, layout.input.right,
            layout.input.bottom, px(12), palette.field_border, line_width);
        let glyph_cx = layout.input.left + px(24);
        let glyph_cy = (layout.input.top + layout.input.bottom) / 2;
        draw_search_glyph(graphics, glyph_cx, glyph_cy, px(6).max(3), palette.accent, px(2).max(1) as f32);
        draw_line(graphics, layout.panel.left, layout.list_view.top, layout.panel.right,
            layout.list_view.top, palette.line, line_width);

        if results.is_empty() {
            let (title, subtitle) = if query_empty {
                ("搜索名称、路径或分组", "输入关键词，搜索全部项目，支持模糊匹配")
            } else {
                ("没有匹配的结果", "换个关键词试试")
            };
            let title_h = px(22);
            let subtitle_h = px(18);
            let block = title_h + px(6) + subtitle_h;
            let top = (layout.list_view.top + layout.list_view.bottom) / 2 - block / 2;
            let width = (layout.list_view.right - layout.list_view.left) as f32;
            draw_text_cached(graphics, &self.ui_face, px(13).max(9), true, title,
                RectF { X: layout.list_view.left as f32, Y: top as f32, Width: width, Height: title_h as f32 },
                palette.muted, StringAlignmentCenter, StringAlignmentCenter, false);
            draw_text_cached(graphics, &self.ui_face, px(11).max(8), false, subtitle,
                RectF { X: layout.list_view.left as f32, Y: (top + title_h + px(6)) as f32,
                    Width: width, Height: subtitle_h as f32 },
                palette.muted, StringAlignmentCenter, StringAlignmentCenter, false);
        } else {
            let items_by_id: HashMap<&str, &Item> = app_data.library.items.iter()
                .map(|item| (item.id.as_str(), item)).collect();
            let labels: HashMap<&str, &str> = app_data.library.categories.iter()
                .map(|category| (category.id.as_str(), category.label.as_str())).collect();
            let tile_dpi = (layout.scale * 96.0).round().max(1.0) as u32;
            let mut state = 0;
            unsafe {
                GdipSaveGraphics(graphics, &mut state);
                GdipSetClipRectI(graphics, layout.list_view.left, layout.list_view.top,
                    (layout.list_view.right - layout.list_view.left).max(1),
                    (layout.list_view.bottom - layout.list_view.top).max(1), CombineModeIntersect);
            }
            let saved_text_clip = push_text_clip(layout.list_view);
            let opacity = ImageOpacity::new(1.0);
            let end = (scroll + layout.visible_rows).min(results.len());
            for index in scroll..end {
                let Some(result) = results.get(index) else { continue; };
                let Some(item) = items_by_id.get(result.item_id.as_str()).copied() else { continue; };
                let row_top = layout.list.top + (index - scroll) as i32 * layout.row_height;
                let row = RECT {
                    left: layout.list.left,
                    top: row_top,
                    right: layout.list.right,
                    bottom: row_top + layout.row_height,
                };
                if index == selected {
                    fill_round_rect(graphics, row.left, row.top + px(2), row.right, row.bottom - px(2),
                        px(10), palette.selected);
                    let bar = RECT {
                        left: row.left + px(4),
                        top: row.top + px(14),
                        right: row.left + px(7),
                        bottom: row.bottom - px(14),
                    };
                    if bar.right > bar.left && bar.bottom > bar.top {
                        fill_round_rect(graphics, bar.left, bar.top, bar.right, bar.bottom, px(2), palette.accent);
                    }
                } else if hover == Some(index) {
                    fill_round_rect(graphics, row.left, row.top + px(2), row.right, row.bottom - px(2),
                        px(10), palette.hover);
                }
                let tile_size = px(38);
                let tile_left = row.left + px(14);
                let tile_top = row_top + (layout.row_height - tile_size) / 2;
                let tile = RECT {
                    left: tile_left,
                    top: tile_top,
                    right: tile_left + tile_size,
                    bottom: tile_top + tile_size,
                };
                let icon_background = item.color.as_deref().and_then(parse_hex_argb);
                let icon = self.shell_icons.icon_for(item, CACHE_ICON_PIXELS, &app_data.paths.assets_dir);
                if let Some(icon) = icon {
                    if let Some(color) = icon_background {
                        fill_round_rect(graphics, tile.left, tile.top, tile.right, tile.bottom, px(8), color);
                    }
                    self.paint_icon(graphics, item, icon, tile, px(8), &opacity, 1.0,
                        &app_data.paths.assets_dir);
                } else {
                    fill_round_rect(graphics, tile.left, tile.top, tile.right, tile.bottom, px(8),
                        item_tile_color(item));
                    let letter = item_icon_text(item);
                    draw_item_letter_opacity(graphics, &self.text_face, tile, &letter, tile_dpi, 1.0);
                }
                if item.kind != "url" && !Path::new(&item.path).exists() {
                    let inset = px(2);
                    stroke_round_rect(graphics, tile.left + inset, tile.top + inset, tile.right - inset,
                        tile.bottom - inset, px(6), palette.warning, px(2).max(1) as f32);
                }
                let label = labels.get(result.category_id.as_str()).copied().unwrap_or(item.category.as_str());
                let pill_font = px(11).max(8);
                let text_width: i32 = label.chars()
                    .map(|ch| if ch.is_ascii() { pill_font * 6 / 10 } else { pill_font })
                    .sum();
                let pill_w = (text_width + px(18)).clamp(px(42), px(132));
                let pill_h = px(22);
                let pill_right = row.right - px(12);
                let pill_left = pill_right - pill_w;
                let pill_top = row_top + (layout.row_height - pill_h) / 2;
                let pill = RECT { left: pill_left, top: pill_top, right: pill_right, bottom: pill_top + pill_h };
                fill_round_rect(graphics, pill.left, pill.top, pill.right, pill.bottom, pill_h / 2, palette.pill_bg);
                draw_text_cached(graphics, &self.ui_face, pill_font, true, label,
                    RectF { X: pill.left as f32, Y: pill.top as f32,
                        Width: (pill.right - pill.left) as f32, Height: (pill.bottom - pill.top) as f32 },
                    palette.pill_text, StringAlignmentCenter, StringAlignmentCenter, true);
                let text_left = tile.right + px(12);
                let text_right = (pill_left - px(10)).max(text_left + px(20));
                draw_text_cached(graphics, &self.text_face, px(14).max(9), true, &item.name,
                    RectF { X: text_left as f32, Y: (row_top + px(8)) as f32,
                        Width: (text_right - text_left) as f32, Height: px(22) as f32 },
                    palette.fg, StringAlignmentNear, StringAlignmentCenter, true);
                draw_text_cached(graphics, &self.text_face, px(11).max(8), false, &item.path,
                    RectF { X: text_left as f32, Y: (row_top + px(31)) as f32,
                        Width: (text_right - text_left) as f32, Height: px(18) as f32 },
                    palette.muted, StringAlignmentNear, StringAlignmentCenter, true);
            }
            pop_text_clip(saved_text_clip);
            unsafe { GdipRestoreGraphics(graphics, state); }
        }

        draw_line(graphics, layout.footer.left, layout.footer.top, layout.footer.right,
            layout.footer.top, palette.line, line_width);
        let footer_h = (layout.footer.bottom - layout.footer.top).max(1);
        let footer_width = (layout.footer.right - layout.footer.left - px(40)).max(1) as f32;
        draw_text_cached(graphics, &self.ui_face, px(11).max(8), false, "↑↓ 选择   Enter 打开   Esc 关闭",
            RectF { X: (layout.footer.left + px(20)) as f32, Y: layout.footer.top as f32,
                Width: footer_width, Height: footer_h as f32 },
            palette.muted, StringAlignmentNear, StringAlignmentCenter, false);
        let count = if total == 0 {
            String::new()
        } else if total > results.len() {
            format!("{} 个结果 · 前 {}", total, results.len())
        } else {
            format!("{} 个结果", total)
        };
        if !count.is_empty() {
            draw_text_cached(graphics, &self.ui_face, px(11).max(8), false, &count,
                RectF { X: (layout.footer.left + px(20)) as f32, Y: layout.footer.top as f32,
                    Width: footer_width, Height: footer_h as f32 },
                palette.muted, StringAlignmentFar, StringAlignmentCenter, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Category, Item, Library, Settings};
    use crate::storage::StoragePaths;
    use std::time::Instant;
    use windows_sys::Win32::Graphics::Gdi::GdiFlush;
    use windows_sys::Win32::Graphics::GdiPlus::{GdipCreateFromHDC, GdipDeleteGraphics};

    fn launcher_with(library: Library, dpi: u32) -> LauncherUi {
        let data = AppData {
            settings: Settings::default(),
            library,
            paths: StoragePaths::discover().expect("storage locations"),
        };
        LauncherUi::new(&data, dpi)
    }

    fn scroll_of(ui: &LauncherUi) -> usize {
        ui.search.as_ref().map(|state| state.scroll).unwrap_or(0)
    }

    fn sample_library() -> Library {
        let mut library = Library::default();
        library.categories.push(Category { id: "work".into(), label: "工作".into(), ..Category::default() });
        library.items.push(Item {
            id: "a".into(), name: "Visual Studio Code".into(), path: r"C:\Tools\code.exe".into(),
            kind: "file".into(), category: "General".into(), ..Item::default()
        });
        library.items.push(Item {
            id: "b".into(), name: "Code Notes".into(), path: r"D:\docs\notes.md".into(),
            kind: "file".into(), category: "work".into(), ..Item::default()
        });
        library.items.push(Item {
            id: "c".into(), name: "DeepSeek".into(), path: "https://chat.deepseek.com".into(),
            kind: "url".into(), category: "work".into(), ..Item::default()
        });
        library.items.push(Item {
            id: "d".into(), name: "Notes".into(), path: r"C:\Users\me\code\readme.txt".into(),
            kind: "file".into(), category: "General".into(), ..Item::default()
        });
        library
    }

    #[test]
    fn fuzzy_score_prefers_substring_prefix_and_boundaries() {
        assert_eq!(fuzzy_score("", "anything"), Some(0));
        let prefix = fuzzy_score("visual", "Visual Studio Code").unwrap();
        let boundary = fuzzy_score("studio", "Visual Studio Code").unwrap();
        let middle = fuzzy_score("isual", "Visual Studio Code").unwrap();
        assert!(prefix > boundary && boundary > middle);
        assert_eq!(fuzzy_score("DEEP", "deepseek"), fuzzy_score("deep", "deepseek"));
        assert!(fuzzy_score("vsc", "Visual Studio Code").is_some());
        assert!(fuzzy_score("zzz", "Visual Studio Code").is_none());
    }

    #[test]
    fn search_matches_name_path_and_category_with_ranking() {
        let library = sample_library();
        let (results, total) = search_library(&library, "code");
        assert_eq!(total, 3);
        let ids: Vec<&str> = results.iter().map(|result| result.item_id.as_str()).collect();
        assert_eq!(ids, vec!["b", "a", "d"]);
        let (results, total) = search_library(&library, "工作");
        assert_eq!(total, 2);
        assert!(results.iter().all(|result| result.category_id == "work"));
        let (results, total) = search_library(&library, "deepseek.com");
        assert_eq!(total, 1);
        assert_eq!(results[0].item_id, "c");
        let (results, total) = search_library(&library, "readme");
        assert_eq!(total, 1);
        assert_eq!(results[0].item_id, "d");
        let (results, total) = search_library(&library, "code 工作");
        assert_eq!(total, 1);
        assert_eq!(results[0].item_id, "b");
        assert_eq!(search_library(&library, "   "), (Vec::new(), 0));
    }

    #[test]
    fn search_results_are_limited_and_large_library_stays_fast() {
        let mut library = Library::default();
        library.categories.push(Category { id: "work".into(), label: "工作".into(), ..Category::default() });
        for index in 0..4000 {
            library.items.push(Item {
                id: format!("item-{index}"),
                name: format!("Project {index} Alpha"),
                path: format!(r"C:\Projects\project-{index}\main.rs"),
                kind: "file".into(),
                category: if index % 2 == 0 { "General".into() } else { "work".into() },
                ..Item::default()
            });
        }
        let before = Instant::now();
        let (results, total) = search_library(&library, "project");
        let elapsed = before.elapsed();
        assert_eq!(total, 4000);
        assert_eq!(results.len(), SEARCH_MAX_RESULTS);
        assert!(elapsed.as_millis() < 2000, "search took {elapsed:?}");
        let (results, total) = search_library(&library, "alpha 3999");
        assert_eq!(total, 1);
        assert_eq!(results[0].item_id, "item-3999");
    }

    #[test]
    fn search_keyboard_selection_scrolls_and_click_activates() {
        let mut library = Library::default();
        for index in 0..12 {
            library.items.push(Item {
                id: format!("item-{index:02}"),
                name: format!("Item {index:02}"),
                path: format!("https://example.com/{index}"),
                kind: "url".into(),
                category: "General".into(),
                ..Item::default()
            });
        }
        let client = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        let mut ui = launcher_with(library.clone(), 96);
        ui.open_search();
        assert!(ui.set_search_query("item", &library));
        let layout = ui.search_layout(client);
        assert!(layout.visible_rows >= 2 && layout.visible_rows < 12);
        assert_eq!(ui.search_activate().as_deref(), Some("item-00"));
        assert!(!ui.search_move(-1, client));
        assert!(ui.search_move(1, client));
        assert_eq!(ui.search_activate().as_deref(), Some("item-01"));
        for _ in 0..20 {
            ui.search_move(1, client);
        }
        assert_eq!(ui.search_activate().as_deref(), Some("item-11"));
        let layout = ui.search_layout(client);
        assert_eq!(scroll_of(&ui), 12 - layout.visible_rows);
        assert!(!ui.search_move(1, client));
        assert!(ui.search_move(-1, client));
        assert_eq!(ui.search_activate().as_deref(), Some("item-10"));
        let first_visible = scroll_of(&ui);
        let expected_id = format!("item-{:02}", first_visible);
        let click_x = layout.list.left + 20;
        let click_y = layout.list.top + layout.row_height / 2;
        assert_eq!(ui.search_click(click_x, click_y, client), SearchAction::Open(expected_id));
        assert_eq!(ui.search_click(5, 5, client), SearchAction::Close);
        assert_eq!(ui.search_click(layout.panel.left + 8, layout.panel.top + 40, client), SearchAction::None);
        let hover_y = layout.list.top + layout.row_height + layout.row_height / 2;
        assert!(ui.search_mouse_move(click_x, hover_y, client));
        assert!(!ui.search_mouse_move(click_x, hover_y, client));
        assert!(ui.search_mouse_leave());
        assert!(!ui.search_mouse_leave());
    }

    #[test]
    fn search_layout_fits_client_at_each_dpi_and_size() {
        for dpi in [96, 144, 192] {
            for (width, height) in [(620, 420), (800, 600), (1280, 720), (3840, 2160)] {
                let mut library = sample_library();
                for index in 0..30 {
                    library.items.push(Item {
                        id: format!("extra-{index}"),
                        name: format!("Code Extra {index}"),
                        path: format!("https://example.com/{index}"),
                        kind: "url".into(),
                        category: "General".into(),
                        ..Item::default()
                    });
                }
                let client = RECT { left: 0, top: 0, right: width, bottom: height };
                let mut ui = launcher_with(library.clone(), dpi);
                ui.open_search();
                let empty = ui.search_layout(client);
                assert!(empty.panel.left >= 0 && empty.panel.top >= 0);
                assert!(empty.panel.right <= width && empty.panel.bottom <= height);
                assert!(empty.edit.left > empty.input.left && empty.edit.right < empty.input.right);
                assert!(empty.edit.top > empty.input.top && empty.edit.bottom < empty.input.bottom);
                assert!(ui.set_search_query("code", &library));
                let layout = ui.search_layout(client);
                assert!(layout.panel.left >= 0 && layout.panel.top >= 0);
                assert!(layout.panel.right <= width && layout.panel.bottom <= height);
                assert!(layout.visible_rows >= 1 && layout.visible_rows <= SEARCH_VISIBLE_ROWS);
                assert!(layout.list.top >= layout.list_view.top && layout.list.bottom <= layout.list_view.bottom);
                assert!(layout.list.left >= layout.panel.left && layout.list.right <= layout.panel.right);
                assert!(layout.footer.bottom == layout.panel.bottom);
                assert!(layout.input.bottom < layout.list_view.top);
            }
        }
    }

    #[test]
    fn search_modal_blocks_desktop_gestures_and_closes_cleanly() {
        let library = sample_library();
        let mut ui = launcher_with(library.clone(), 96);
        assert!(!ui.search_active());
        ui.open_search();
        assert!(ui.search_active());
        assert!(ui.modal_active());
        assert!(!ui.pointer_down(100, 250, false, false));
        assert!(!ui.pointer_active());
        assert!(!ui.click(100, 250));
        assert!(!ui.mouse_move(100, 250));
        assert!(!ui.move_selection(super::super::SelectionMove::Right));
        assert!(!ui.sidebar_settings_at(20, 20));
        ui.set_search_query("code", &library);
        ui.close_search();
        assert!(!ui.search_active());
        assert!(!ui.modal_active());
        ui.open_search();
        assert_eq!(ui.search_layout(RECT { left: 0, top: 0, right: 800, bottom: 600 }).visible_rows, 0);
    }

    #[test]
    fn search_paint_draws_panel_surface_in_both_themes() {
        use super::super::bitmap::Bitmap;
        let mut library = Library::default();
        for (id, name, path) in [
            ("a", "Visual Studio Code", "https://code.visualstudio.com"),
            ("b", "Code Notes", "https://example.com/notes"),
            ("c", "DeepSeek", "https://chat.deepseek.com"),
        ] {
            library.items.push(Item {
                id: id.into(), name: name.into(), path: path.into(), kind: "url".into(),
                category: "General".into(), ..Item::default()
            });
        }
        let client = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        for (dark, expected) in [(false, 0x00ff_ffffu32), (true, 0x0018_1e2au32)] {
            let mut settings = Settings::default();
            settings.theme.mode = if dark { "dark".into() } else { "light".into() };
            let data = AppData {
                settings,
                library: library.clone(),
                paths: StoragePaths::discover().expect("storage locations"),
            };
            let mut ui = LauncherUi::new(&data, 96);
            ui.open_search();
            for query in ["", "code", "no-match-zzz"] {
                ui.set_search_query(query, &library);
                let target = Bitmap::new(800, 600).expect("test bitmap");
                let mut graphics = null_mut();
                assert_eq!(unsafe { GdipCreateFromHDC(target.hdc, &mut graphics) }, 0);
                ui.paint_search(graphics, client, &data);
                unsafe { GdipDeleteGraphics(graphics); GdiFlush(); }
                if query == "code" {
                    let layout = ui.search_layout(client);
                    let x = layout.panel.right - 20;
                    let y = layout.panel.top + 10;
                    let offset = ((y * target.width + x) * 4) as usize;
                    let pixel = unsafe {
                        let bits = target.bits.add(offset);
                        ((*bits.add(2) as u32) << 16) | ((*bits.add(1) as u32) << 8) | *bits as u32
                    };
                    assert_eq!(pixel, expected, "panel surface for dark={dark}");
                }
            }
        }
    }

    #[test]
    #[ignore = "release-mode search measurements run separately in Windows CI"]
    fn measure_search_latency() {
        let mut library = Library::default();
        library.categories.push(Category { id: "work".into(), label: "工作".into(), ..Category::default() });
        for index in 0..20000 {
            library.items.push(Item {
                id: format!("item-{index}"),
                name: format!("Project {index} Alpha"),
                path: format!(r"C:\Projects\project-{index}\main.rs"),
                kind: "file".into(),
                category: if index % 2 == 0 { "General".into() } else { "work".into() },
                ..Item::default()
            });
        }
        for query in ["proj", "alpha 19999", "工作", "zzzz"] {
            let before = Instant::now();
            let mut total = 0usize;
            for _ in 0..20 {
                total = search_library(&library, query).1;
            }
            let per_query = before.elapsed().as_secs_f64() * 1000.0 / 20.0;
            println!("search_latency items={} query={query:?}: {:.2} ms per query ({total} matches)",
                library.items.len(), per_query);
            assert!(per_query < 500.0);
        }
    }
}
