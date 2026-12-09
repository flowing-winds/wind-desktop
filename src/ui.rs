use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use chrono::Local;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipClosePathFigure, GdipCreateBitmapFromFile, GdipCreateFont,
    GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreateLineBrushFromRectI, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDisposeImage, GdipDrawImageRectRectI, GdipDrawLine, GdipDrawPath,
    GdipDrawString, GdipFillPath, GdipFillRectangleI, GdipGetImageHeight, GdipGetImageWidth,
    GdipCreateBitmapFromScan0, GdipGetImageGraphicsContext, GdipDrawImageRectI,
    GdipResetClip, GdipSetClipRectI, GdipSetCompositingQuality, GdipSetInterpolationMode,
    GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdipSetStringFormatAlign,
    GdipSetStringFormatFlags, GdipSetStringFormatLineAlign, GdipSetStringFormatTrimming,
    GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput,
    GdiplusStartupOutput, GpBrush, GpFont, GpFontFamily, GpGraphics, GpImage, GpPath, GpPen,
    GpSolidFill, GpStringFormat, Rect as GpRect, RectF, CombineModeReplace,
    CompositingQualityHighQuality, FillModeWinding, FontStyleBold, FontStyleRegular,
    InterpolationModeHighQualityBicubic, LinearGradientModeForwardDiagonal,
    PixelOffsetModeHighQuality, SmoothingModeAntiAlias, StringAlignmentCenter,
    StringAlignmentNear, StringFormatFlagsNoWrap, StringTrimmingEllipsisCharacter,
    TextRenderingHintAntiAliasGridFit, UnitPixel, WrapModeClamp,
};

use crate::models::{Item, Library, Theme};
use crate::shell_icons::{ShellIcon, ShellIconCache};
use crate::storage::AppData;

const SIDEBAR_WIDTH: i32 = 112;
const SIDEBAR_BUTTON: i32 = 80;
const SIDEBAR_MARGIN: i32 = 16;
const SIDEBAR_TOP: i32 = 28;
const SIDEBAR_GAP: i32 = 14;
const CONTENT_MARGIN: i32 = 24;
const CONTENT_TOP: i32 = 36;
const CACHE_ICON_PIXELS: i32 = 256;
const TRANSPARENT: u32 = 0x00000000;

#[derive(Clone)]
struct CardHit {
    item_id: String,
    rect: RECT,
}

#[derive(Clone)]
struct CategoryHit {
    category_id: String,
    rect: RECT,
}

pub struct LauncherUi {
    current_category: String,
    selected_item: Option<String>,
    hovered_item: Option<String>,
    hovered_category: Option<String>,
    scroll_offset: i32,
    max_scroll: i32,
    card_hits: Vec<CardHit>,
    category_hits: Vec<CategoryHit>,
    gdiplus_token: usize,
    background_image: *mut GpImage,
    background_key: String,
    background_size: (i32, i32),
    ui_face: Vec<u16>,
    clock_face: Vec<u16>,
    text_face: Vec<u16>,
    last_clock_minute: i32,
    grid_top: i32,
    grid_bottom: i32,
    scrollbar_x: i32,
    shell_icons: ShellIconCache,
    dpi: u32,
}

impl LauncherUi {
    pub fn new(app_data: &AppData, dpi: u32) -> Self {
        let current_category = if app_data.library.categories.iter().any(|category| category.id == "General") {
            "General".to_string()
        } else {
            app_data.library.categories.first().map(|category| category.id.clone()).unwrap_or_else(|| "General".to_string())
        };

        let mut token = 0usize;
        let startup = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut output: GdiplusStartupOutput = unsafe { std::mem::zeroed() };
        if unsafe { GdiplusStartup(&mut token, &startup, &mut output) } != 0 {
            token = 0;
        }

        Self {
            current_category,
            selected_item: None,
            hovered_item: None,
            hovered_category: None,
            scroll_offset: 0,
            max_scroll: 0,
            card_hits: Vec::new(),
            category_hits: Vec::new(),
            gdiplus_token: token,
            background_image: null_mut(),
            background_key: String::new(),
            background_size: (0, 0),
            ui_face: wide("Microsoft YaHei UI"),
            clock_face: wide("Consolas"),
            text_face: wide("Segoe UI"),
            last_clock_minute: -1,
            grid_top: 0,
            grid_bottom: 0,
            scrollbar_x: 0,
            shell_icons: ShellIconCache::new(),
            dpi: dpi.max(96),
        }
    }

    fn px(&self, value: i32) -> i32 {
        scale_px(value, self.dpi)
    }

    pub fn release_resources(&mut self) {
        if !self.background_image.is_null() {
            unsafe { GdipDisposeImage(self.background_image) };
            self.background_image = null_mut();
        }
        self.background_key.clear();
        self.background_size = (0, 0);
        self.shell_icons.clear();
    }

    pub fn paint(&mut self, hdc: *mut c_void, client: RECT, app_data: &AppData) {
        if self.gdiplus_token == 0 {
            return;
        }
        self.sync_background(app_data, client);
        self.last_clock_minute = Local::now().format("%H%M").to_string().parse().unwrap_or(0);

        let mut graphics: *mut GpGraphics = null_mut();
        if unsafe { GdipCreateFromHDC(hdc, &mut graphics) } != 0 || graphics.is_null() {
            return;
        }
        unsafe {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);
            GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        }

        self.paint_background(graphics, client, app_data);
        self.paint_sidebar(graphics, client, app_data);
        self.paint_clock(graphics, client, app_data);
        let items = visible_items(&app_data.library, &self.current_category);
        self.paint_cards(graphics, client, &app_data.settings.theme, &items);

        unsafe { GdipDeleteGraphics(graphics); }
    }

    fn sync_background(&mut self, app_data: &AppData, client: RECT) {
        let target_w = (client.right - client.left).max(1);
        let target_h = (client.bottom - client.top).max(1);
        let path = background_path(app_data);
        let key = path.as_ref().map(|value| value.to_string_lossy().into_owned()).unwrap_or_default();
        if key == self.background_key && self.background_size == (target_w, target_h) {
            return;
        }
        if !self.background_image.is_null() {
            unsafe { GdipDisposeImage(self.background_image); }
            self.background_image = null_mut();
        }
        self.background_key = key;
        self.background_size = (target_w, target_h);
        let Some(path) = path else { return; };

        let path_wide = wide(&path.to_string_lossy());
        let mut source = null_mut();
        if unsafe { GdipCreateBitmapFromFile(path_wide.as_ptr(), &mut source) } != 0 || source.is_null() {
            return;
        }

        let mut source_w = 0u32;
        let mut source_h = 0u32;
        if unsafe { GdipGetImageWidth(source as *mut GpImage, &mut source_w) } != 0
            || unsafe { GdipGetImageHeight(source as *mut GpImage, &mut source_h) } != 0
            || source_w == 0
            || source_h == 0
        {
            unsafe { GdipDisposeImage(source as *mut GpImage); }
            return;
        }

        let mut scaled = null_mut();
        // PixelFormat32bppPARGB keeps the cached wallpaper at window size.
        if unsafe { GdipCreateBitmapFromScan0(target_w, target_h, 0, 0x000E200B, null_mut(), &mut scaled) } != 0
            || scaled.is_null()
        {
            unsafe { GdipDisposeImage(source as *mut GpImage); }
            return;
        }

        let mut image_graphics: *mut GpGraphics = null_mut();
        if unsafe { GdipGetImageGraphicsContext(scaled as *mut GpImage, &mut image_graphics) } == 0
            && !image_graphics.is_null()
        {
            unsafe {
                GdipSetInterpolationMode(image_graphics, InterpolationModeHighQualityBicubic);
                let (sx, sy, sw, sh) = cover_source(source_w, source_h, target_w, target_h);
                GdipDrawImageRectRectI(
                    image_graphics,
                    source as *mut GpImage,
                    0,
                    0,
                    target_w,
                    target_h,
                    sx,
                    sy,
                    sw,
                    sh,
                    UnitPixel,
                    null_mut(),
                    0,
                    null_mut(),
                );
                GdipDeleteGraphics(image_graphics);
            }
        }

        unsafe { GdipDisposeImage(source as *mut GpImage); }
        self.background_image = scaled as *mut GpImage;
    }

    fn paint_background(&self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData) {
        let dark = app_data.settings.theme.mode == "dark";
        if !self.background_image.is_null() {
            unsafe {
                GdipDrawImageRectI(
                    graphics,
                    self.background_image,
                    client.left,
                    client.top,
                    client.right - client.left,
                    client.bottom - client.top,
                );
            }
            return;
        }
        fill_rect(graphics, client.left, client.top, client.right, client.bottom,
            if dark { argb(15, 23, 42, 255) } else { argb(248, 250, 252, 255) });
        fill_gradient(graphics, client,
            if dark { argb(88, 28, 135, 50) } else { argb(88, 28, 135, 28) },
            TRANSPARENT, LinearGradientModeForwardDiagonal);
    }

    fn paint_sidebar(&mut self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData) {
        let sidebar_width = self.px(SIDEBAR_WIDTH);
        let button_size = self.px(SIDEBAR_BUTTON);
        let margin = self.px(SIDEBAR_MARGIN);
        let top_base = self.px(SIDEBAR_TOP);
        let gap = self.px(SIDEBAR_GAP);
        let line_width = self.dpi as f32 / 96.0;
        fill_rect(graphics, 0, 0, sidebar_width, client.bottom, argb(0, 0, 0, 150));
        draw_line(graphics, sidebar_width - 1, 0, sidebar_width - 1, client.bottom,
            argb(255, 255, 255, 26), line_width);

        self.category_hits.clear();
        let available = (client.bottom - top_base - self.px(24)).max(button_size);
        let visible_count = ((available + gap) / (button_size + gap)).max(1) as usize;
        for (index, category) in app_data.library.categories.iter().take(visible_count).enumerate() {
            let top = top_base + index as i32 * (button_size + gap);
            let rect = RECT { left: margin, top, right: margin + button_size, bottom: top + button_size };
            let selected = category.id == self.current_category;
            let hovered = self.hovered_category.as_deref() == Some(category.id.as_str());
            if selected {
                fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, self.px(20), argb(14, 165, 233, 255));
            } else if hovered {
                fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, self.px(20), argb(255, 255, 255, 24));
            }
            let icon_color = if selected { argb(255,255,255,255) } else if hovered { argb(241,245,249,255) } else { argb(148,163,184,255) };
            draw_category_icon(graphics, &category.icon, rect, icon_color, selected, self.dpi);
            draw_text_cached(graphics, &self.ui_face, self.px(12), selected, &category.label,
                RectF { X: rect.left as f32 + self.px(4) as f32, Y: rect.top as f32 + self.px(47) as f32,
                    Width: (rect.right - rect.left) as f32 - self.px(8) as f32, Height: self.px(25) as f32 },
                if selected { argb(255,255,255,255) } else { argb(148,163,184,255) },
                StringAlignmentCenter, StringAlignmentCenter, true);
            self.category_hits.push(CategoryHit { category_id: category.id.clone(), rect });
        }
    }

    fn paint_clock(&self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData) {
        let theme = &app_data.settings.theme;
        if !theme.clock.show { return; }
        let content_left = self.px(SIDEBAR_WIDTH) + self.px(CONTENT_MARGIN);
        let content_right = client.right - self.px(CONTENT_MARGIN);
        let now = Local::now();
        let time = now.format("%H:%M").to_string();
        let date = now.format("%Y年%m月%d日").to_string();
        let logical_clock_size = ((theme.clock.size * 16.0) as i32).clamp(32, 150);
        let clock_size = self.px(logical_clock_size);
        let clock_color = parse_hex_argb(&theme.clock.color).unwrap_or_else(|| argb(255,255,255,255));
        let shadow_color = if theme.clock.shadow && theme.clock.shadow_opacity > 0 {
            argb(0, 0, 0, theme.clock.shadow_opacity.clamp(0,100) as u8)
        } else { TRANSPARENT };
        let clock_rect = RectF { X: content_left as f32, Y: self.px(CONTENT_TOP) as f32,
            Width: (content_right - content_left).max(1) as f32, Height: clock_size as f32 + self.px(18) as f32 };
        if theme.clock.shadow && theme.clock.shadow_opacity > 0 {
            draw_text_cached(graphics, &self.clock_face, clock_size, true, &time,
                RectF { Y: clock_rect.Y + self.px(theme.clock.shadow_y.max(1)) as f32, ..clock_rect },
                shadow_color, StringAlignmentCenter, StringAlignmentCenter, false);
        }
        draw_text_cached(graphics, &self.clock_face, clock_size, true, &time, clock_rect,
            clock_color, StringAlignmentCenter, StringAlignmentCenter, false);
        draw_text_cached(graphics, &self.ui_face, self.px(13), false, &date,
            RectF { X: content_left as f32, Y: self.px(CONTENT_TOP) as f32 + clock_size as f32 + self.px(14) as f32,
                Width: (content_right - content_left).max(1) as f32, Height: self.px(24) as f32 },
            argb(255,255,255,185), StringAlignmentCenter, StringAlignmentCenter, false);
    }

    fn paint_cards(&mut self, graphics: *mut GpGraphics, client: RECT, theme: &Theme, items: &[&Item]) {
        let content_left = self.px(SIDEBAR_WIDTH) + self.px(CONTENT_MARGIN);
        let content_right = (client.right - self.px(CONTENT_MARGIN)).max(content_left + 1);
        let content_width = content_right - content_left;
        let usable_width = (content_width * theme.icon.max_width.clamp(40,100) / 100)
            .max(self.px(320))
            .min(content_width);
        let usable_left = content_left + (content_width - usable_width) / 2;
        let usable_right = usable_left + usable_width;
        let clock_size = if theme.clock.show {
            self.px(((theme.clock.size * 16.0) as i32).clamp(32, 150))
        } else {
            0
        };
        let grid_top = if theme.clock.show {
            self.px(CONTENT_TOP) + clock_size + self.px(62)
        } else {
            self.px(CONTENT_TOP)
        };
        let grid_bottom = client.bottom - self.px(CONTENT_MARGIN);
        let viewport_height = (grid_bottom - grid_top).max(1);
        self.grid_top = grid_top;
        self.grid_bottom = grid_bottom;
        self.scrollbar_x = usable_right + self.px(4);

        let icon_size = self.px(theme.icon.size.clamp(20, 160));
        let name_size = self.px(theme.icon.name_size.clamp(8, 32));
        let show_name = theme.icon.show_name;
        let card_width = icon_size + self.px(32);
        let card_height = icon_size + self.px(16)
            + if show_name { name_size + self.px(14) } else { 0 };
        let gap = self.px(theme.icon.gap.clamp(0, 240));
        let columns = (((usable_width + gap) / (card_width + gap)).max(1)) as usize;
        let rows = (items.len() + columns - 1) / columns.max(1);
        let total_height = if items.is_empty() { 0 } else {
            rows as i32 * card_height + rows.saturating_sub(1) as i32 * gap
        };
        self.max_scroll = (total_height - viewport_height).max(0);
        self.scroll_offset = self.scroll_offset.clamp(0, self.max_scroll);
        let grid_width = columns as i32 * card_width + columns.saturating_sub(1) as i32 * gap;
        let start_x = usable_left + ((usable_width - grid_width) / 2).max(0);
        let name_color = parse_hex_argb(&theme.icon.name_color).unwrap_or_else(||
            if theme.mode == "dark" { argb(255,255,255,255) } else { argb(15,23,42,255) });

        self.card_hits.clear();
        let viewport = RECT { left: usable_left, top: grid_top, right: usable_right, bottom: grid_bottom };
        unsafe { GdipSetClipRectI(graphics, usable_left, grid_top, usable_width, viewport_height, CombineModeReplace); }

        for (index, item) in items.iter().enumerate() {
            let row = index / columns;
            let column = index % columns;
            let left = start_x + column as i32 * (card_width + gap);
            let top = grid_top + row as i32 * (card_height + gap) - self.scroll_offset;
            let card = RECT { left, top, right: left + card_width, bottom: top + card_height };
            let Some(visible_card) = intersect_rect(card, viewport) else { continue; };
            let selected = self.selected_item.as_deref() == Some(item.id.as_str());
            let hovered = self.hovered_item.as_deref() == Some(item.id.as_str());
            let hover_extra = self.px(6);
            let tile_size = icon_size + if hovered && !selected { hover_extra } else { 0 };
            let tile_top = card.top + self.px(8) - if hovered && !selected { self.px(3) } else { 0 };
            let tile = RECT { left: card.left + (card_width - tile_size)/2, top: tile_top,
                right: card.left + (card_width + tile_size)/2, bottom: tile_top + tile_size };
            let radius = self.px(theme.icon.radius.clamp(0,100));
            let edge = self.px(5);

            if selected {
                fill_round_rect(graphics, tile.left-edge, tile.top-edge, tile.right+edge, tile.bottom+edge,
                    radius+edge, argb(99,102,241,46));
                stroke_round_rect(graphics, tile.left-self.px(3), tile.top-self.px(3),
                    tile.right+self.px(3), tile.bottom+self.px(3), radius+self.px(3),
                    argb(129,140,248,255), 2.0 * self.dpi as f32 / 96.0);
            } else if hovered {
                fill_round_rect(graphics, tile.left, tile.top, tile.right, tile.bottom,
                    radius, argb(255,255,255,20));
            }

            if let Some(icon) = self.shell_icons.icon_for(item, CACHE_ICON_PIXELS) {
                draw_shell_icon(graphics, icon, tile, item.icon_scale);
            } else {
                fill_round_rect(graphics, tile.left, tile.top+self.px(3), tile.right,
                    tile.bottom+self.px(3), radius, argb(0,0,0,70));
                fill_round_rect(graphics, tile.left, tile.top, tile.right, tile.bottom, radius, item_tile_color(item));

                let letter = item.icon_text.as_deref()
                    .or_else(|| item.name.chars().next().map(|_| item.name.as_str()))
                    .unwrap_or("?").chars().next().unwrap_or('?').to_uppercase().to_string();
                let letter_size = ((tile_size as f32 * 0.7) as i32).max(self.px(10));
                draw_text_cached(graphics, &self.text_face, letter_size, true, &letter,
                    RectF { X: tile.left as f32, Y: tile.top as f32,
                        Width: (tile.right-tile.left) as f32, Height: (tile.bottom-tile.top) as f32 },
                    argb(255,255,255,255), StringAlignmentCenter, StringAlignmentCenter, false);
            }

            if show_name {
                draw_text_cached(graphics, &self.text_face, name_size, true, &item.name,
                    RectF { X: card.left as f32 + self.px(2) as f32,
                        Y: tile.bottom as f32 + self.px(8) as f32,
                        Width: card_width as f32 - self.px(4) as f32,
                        Height: self.px(24) as f32 },
                    name_color, StringAlignmentCenter, StringAlignmentNear, true);
            }
            if item.kind != "url" && !Path::new(&item.path).exists() {
                let inset = self.px(2);
                stroke_round_rect(graphics, tile.left+inset, tile.top+inset, tile.right-inset, tile.bottom-inset,
                    (radius-inset).max(self.px(2)), argb(245,158,11,255), 2.0 * self.dpi as f32 / 96.0);
            }
            self.card_hits.push(CardHit { item_id: item.id.clone(), rect: visible_card });
        }

        if items.is_empty() {
            draw_text_cached(graphics, &self.ui_face, self.px(14), false, "把文件拖到这里，或右键添加",
                RectF { X: usable_left as f32, Y: grid_top as f32 + self.px(40) as f32,
                    Width: usable_width as f32, Height: self.px(40) as f32 },
                argb(148,163,184,255), StringAlignmentCenter, StringAlignmentCenter, false);
        }
        unsafe { GdipResetClip(graphics); }

        if self.max_scroll > 0 {
            let track_top = grid_top + self.px(8);
            let min_thumb = self.px(24);
            let track_height = (viewport_height - self.px(16)).max(min_thumb);
            let thumb_height = ((track_height as f32 * viewport_height as f32 / total_height as f32) as i32)
                .clamp(min_thumb, track_height);
            let travel = (track_height - thumb_height).max(0);
            let thumb_top = track_top + (self.scroll_offset as f32 / self.max_scroll as f32 * travel as f32) as i32;
            fill_round_rect(graphics, self.scrollbar_x, thumb_top, self.scrollbar_x+self.px(8),
                thumb_top+thumb_height, self.px(4), argb(148,163,184,150));
        }
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) -> bool {
        let hovered_item = if y >= self.grid_top && y < self.grid_bottom {
            self.card_hits.iter().rev().find(|hit| point_in_rect(x,y,hit.rect)).map(|hit| hit.item_id.clone())
        } else { None };
        let hovered_category = self.category_hits.iter().find(|hit| point_in_rect(x,y,hit.rect))
            .map(|hit| hit.category_id.clone());
        let changed = hovered_item != self.hovered_item || hovered_category != self.hovered_category;
        self.hovered_item = hovered_item;
        self.hovered_category = hovered_category;
        changed
    }

    pub fn click(&mut self, x: i32, y: i32) -> bool {
        if let Some(category) = self.category_hits.iter().find(|hit| point_in_rect(x,y,hit.rect)).cloned() {
            if category.category_id != self.current_category {
                self.current_category = category.category_id;
                self.selected_item = None;
                self.hovered_item = None;
                self.scroll_offset = 0;
                self.max_scroll = 0;
                return true;
            }
            return false;
        }
        let selected = if y >= self.grid_top && y < self.grid_bottom {
            self.card_hits.iter().rev().find(|hit| point_in_rect(x,y,hit.rect)).map(|hit| hit.item_id.clone())
        } else { None };
        if selected != self.selected_item { self.selected_item = selected; true } else { false }
    }

    pub fn double_click(&self, x: i32, y: i32) -> Option<String> {
        if y < self.grid_top || y >= self.grid_bottom { return None; }
        self.card_hits.iter().rev().find(|hit| point_in_rect(x,y,hit.rect)).map(|hit| hit.item_id.clone())
    }

    pub fn wheel(&mut self, delta: i32) -> bool {
        if self.max_scroll <= 0 || delta == 0 { return false; }
        let steps = delta / 120;
        let next = (self.scroll_offset - steps * self.px(72)).clamp(0, self.max_scroll);
        if next == self.scroll_offset { false } else { self.scroll_offset = next; true }
    }

    pub fn clock_minute_changed(&self) -> bool {
        let current = Local::now().format("%H%M").to_string().parse().unwrap_or(0);
        current != self.last_clock_minute
    }

    pub fn selected_item(&self) -> Option<&str> { self.selected_item.as_deref() }
}

impl Drop for LauncherUi {
    fn drop(&mut self) {
        self.shell_icons.clear();
        unsafe {
            if !self.background_image.is_null() { GdipDisposeImage(self.background_image); self.background_image = null_mut(); }
            if self.gdiplus_token != 0 { GdiplusShutdown(self.gdiplus_token); self.gdiplus_token = 0; }
        }
    }
}

fn visible_items<'a>(library: &'a Library, category: &str) -> Vec<&'a Item> {
    let by_id: HashMap<&str, &Item> = library.items.iter().map(|item| (item.id.as_str(), item)).collect();
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for item_id in &library.item_order {
        if let Some(item) = by_id.get(item_id.as_str()) {
            seen.insert(item.id.as_str());
            if item.category == category { items.push(*item); }
        }
    }
    for item in &library.items {
        if !seen.contains(item.id.as_str()) && item.category == category { items.push(item); }
    }
    items
}

fn background_path(app_data: &AppData) -> Option<PathBuf> {
    let value = app_data.settings.theme.background_image.as_deref()?;
    let path = Path::new(value);
    let resolved = if path.is_absolute() { path.to_path_buf() } else { app_data.paths.assets_dir.join(path) };
    resolved.is_file().then_some(resolved)
}

fn cover_source(source_w: u32, source_h: u32, target_w: i32, target_h: i32) -> (i32, i32, i32, i32) {
    let scale = (target_w as f32 / source_w as f32).max(target_h as f32 / source_h as f32);
    let source_width = (target_w as f32 / scale).round().max(1.0) as u32;
    let source_height = (target_h as f32 / scale).round().max(1.0) as u32;
    (
        source_w.saturating_sub(source_width) as i32 / 2,
        source_h.saturating_sub(source_height) as i32 / 2,
        source_width as i32,
        source_height as i32,
    )
}
fn fill_gradient(graphics: *mut GpGraphics, rect: RECT, color1: u32, color2: u32, mode: i32) {
    let mut brush = null_mut();
    let gp_rect = GpRect { X: rect.left, Y: rect.top, Width: rect.right-rect.left, Height: rect.bottom-rect.top };
    if unsafe { GdipCreateLineBrushFromRectI(&gp_rect, color1, color2, mode, WrapModeClamp, &mut brush) } != 0 || brush.is_null() { return; }
    unsafe {
        GdipFillRectangleI(graphics, brush as *mut GpBrush, rect.left, rect.top, rect.right-rect.left, rect.bottom-rect.top);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
}

fn fill_rect(graphics: *mut GpGraphics, left: i32, top: i32, right: i32, bottom: i32, color: u32) {
    unsafe {
        let brush = solid_brush(color);
        if brush.is_null() { return; }
        GdipFillRectangleI(graphics, brush as *mut GpBrush, left, top, right-left, bottom-top);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
}

fn draw_shell_icon(graphics: *mut GpGraphics, icon: ShellIcon, tile: RECT, scale_percent: i32) {
    if icon.image.is_null() || icon.width <= 0 || icon.height <= 0 {
        return;
    }
    let tile_width = (tile.right - tile.left).max(1);
    let tile_height = (tile.bottom - tile.top).max(1);
    let available = (tile_width.min(tile_height) as f32 * scale_percent.clamp(20, 100) as f32 / 100.0)
        .round() as i32;
    let available = available.clamp(1, tile_width.min(tile_height));
    let ratio = available as f32 / icon.width.max(icon.height) as f32;
    let width = (icon.width as f32 * ratio).round().max(1.0) as i32;
    let height = (icon.height as f32 * ratio).round().max(1.0) as i32;
    let left = tile.left + (tile_width - width) / 2;
    let top = tile.top + (tile_height - height) / 2;
    unsafe {
        GdipDrawImageRectI(graphics, icon.image, left, top, width, height);
    }
}

fn fill_round_rect(graphics: *mut GpGraphics, left: i32, top: i32, right: i32, bottom: i32, radius: i32, color: u32) {
    unsafe {
        let path = rounded_rect_path(left, top, right, bottom, radius);
        if path.is_null() { return; }
        let brush = solid_brush(color);
        if !brush.is_null() {
            GdipFillPath(graphics, brush as *mut GpBrush, path);
            GdipDeleteBrush(brush as *mut GpBrush);
        }
        GdipDeletePath(path);
    }
}

fn stroke_round_rect(graphics: *mut GpGraphics, left: i32, top: i32, right: i32, bottom: i32, radius: i32, color: u32, width: f32) {
    unsafe {
        let path = rounded_rect_path(left, top, right, bottom, radius);
        if path.is_null() { return; }
        let mut pen: *mut GpPen = null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen) == 0 && !pen.is_null() {
            GdipDrawPath(graphics, pen, path);
            GdipDeletePen(pen);
        }
        GdipDeletePath(path);
    }
}

fn draw_line(graphics: *mut GpGraphics, x1: i32, y1: i32, x2: i32, y2: i32, color: u32, width: f32) {
    unsafe {
        let mut pen: *mut GpPen = null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen) != 0 || pen.is_null() { return; }
        GdipDrawLine(graphics, pen, x1 as f32, y1 as f32, x2 as f32, y2 as f32);
        GdipDeletePen(pen);
    }
}

fn rounded_rect_path(left: i32, top: i32, right: i32, bottom: i32, radius: i32) -> *mut GpPath {
    unsafe {
        let width = (right - left).max(1);
        let height = (bottom - top).max(1);
        let radius = radius.clamp(0, width.min(height)/2).max(0);
        let mut path: *mut GpPath = null_mut();
        if GdipCreatePath(FillModeWinding, &mut path) != 0 || path.is_null() { return null_mut(); }
        if radius == 0 {
            GdipAddPathArc(path, left as f32, top as f32, 0.0, 0.0, 0.0, 0.0);
            GdipClosePathFigure(path);
            return path;
        }
        let d = (radius * 2) as f32;
        let left = left as f32;
        let top = top as f32;
        let right = right as f32;
        let bottom = bottom as f32;
        GdipAddPathArc(path, left, top, d, d, 180.0, 90.0);
        GdipAddPathArc(path, right - d, top, d, d, 270.0, 90.0);
        GdipAddPathArc(path, right - d, bottom - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, left, bottom - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        path
    }
}
fn solid_brush(color: u32) -> *mut GpSolidFill {
    let mut brush: *mut GpSolidFill = null_mut();
    if unsafe { GdipCreateSolidFill(color, &mut brush) } == 0 { brush } else { null_mut() }
}

#[allow(clippy::too_many_arguments)]
fn draw_text_cached(graphics: *mut GpGraphics, face_wide: &[u16], size: i32, bold: bool, text: &str,
    rect: RectF, color: u32, align: i32, line_align: i32, ellipsis: bool) {
    unsafe {
        draw_text_face(graphics, face_wide, size, bold, text, rect, color, align, line_align, ellipsis);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text_face(graphics: *mut GpGraphics, face_wide: &[u16], size: i32, bold: bool, text: &str,
    rect: RectF, color: u32, align: i32, line_align: i32, ellipsis: bool) {
    let mut family: *mut GpFontFamily = null_mut();
    if GdipCreateFontFamilyFromName(face_wide.as_ptr(), null_mut(), &mut family) != 0 || family.is_null() { return; }
    let mut font: *mut GpFont = null_mut();
    let style = if bold { FontStyleBold } else { FontStyleRegular };
    if GdipCreateFont(family, size.max(1) as f32, style, UnitPixel, &mut font) != 0 || font.is_null() {
        GdipDeleteFontFamily(family); return;
    }
    let mut format: *mut GpStringFormat = null_mut();
    if GdipCreateStringFormat(0, 0, &mut format) != 0 || format.is_null() {
        GdipDeleteFont(font); GdipDeleteFontFamily(family); return;
    }
    GdipSetStringFormatAlign(format, align);
    GdipSetStringFormatLineAlign(format, line_align);
    GdipSetStringFormatFlags(format, StringFormatFlagsNoWrap);
    if ellipsis { GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter); }
    let brush = solid_brush(color);
    if !brush.is_null() {
        let buffer: Vec<u16> = text.encode_utf16().collect();
        GdipDrawString(graphics, buffer.as_ptr(), buffer.len() as i32, font, &rect, format, brush as *const GpBrush);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
    GdipDeleteStringFormat(format);
    GdipDeleteFont(font);
    GdipDeleteFontFamily(family);
}
fn draw_category_icon(
    graphics: *mut GpGraphics,
    kind: &str,
    rect: RECT,
    color: u32,
    selected: bool,
    dpi: u32,
) {
    let scale = dpi as f32 / 96.0;
    let p = |value: i32| (value as f32 * scale).round() as i32;
    let center_x = (rect.left + rect.right) / 2;
    let top = rect.top + p(15);
    let width = if selected { 2.5 * scale } else { 2.0 * scale };
    let left = center_x - p(15);
    let right = center_x + p(15);
    match kind {
        "home" => {
            draw_line(graphics, left+p(2), top+p(14), center_x, top+p(3), color, width);
            draw_line(graphics, center_x, top+p(3), right-p(2), top+p(14), color, width);
            draw_line(graphics, left+p(5), top+p(13), left+p(5), top+p(27), color, width);
            draw_line(graphics, right-p(5), top+p(13), right-p(5), top+p(27), color, width);
            draw_line(graphics, left+p(5), top+p(27), right-p(5), top+p(27), color, width);
            draw_line(graphics, center_x-p(3), top+p(27), center_x-p(3), top+p(18), color, width);
            draw_line(graphics, center_x-p(3), top+p(18), center_x+p(4), top+p(18), color, width);
            draw_line(graphics, center_x+p(4), top+p(18), center_x+p(4), top+p(27), color, width);
        }
        "globe" => {
            stroke_round_rect(graphics, left+p(2), top+p(2), right-p(2), top+p(28), p(13), color, width);
            draw_line(graphics, left+p(2), top+p(15), right-p(2), top+p(15), color, width);
            draw_line(graphics, center_x, top+p(2), center_x, top+p(28), color, width);
            draw_line(graphics, left+p(8), top+p(8), right-p(8), top+p(8), color, width);
            draw_line(graphics, left+p(8), top+p(22), right-p(8), top+p(22), color, width);
        }
        _ => {
            let points = [
                (center_x, top+p(2)),
                (right-p(3), top+p(10)),
                (center_x, top+p(18)),
                (left+p(3), top+p(10)),
            ];
            for index in 0..4 {
                let (x1,y1)=points[index]; let (x2,y2)=points[(index+1)%4];
                draw_line(graphics,x1,y1,x2,y2,color,width);
            }
            draw_line(graphics,left+p(8),top+p(17),right-p(8),top+p(25),color,width);
            draw_line(graphics,right-p(8),top+p(25),center_x,top+p(31),color,width);
            draw_line(graphics,center_x,top+p(31),left+p(8),top+p(25),color,width);
        }
    }
}

fn item_tile_color(item: &Item) -> u32 {
    if let Some(color) = item.color.as_deref().and_then(parse_hex_argb) { return color; }
    let mut value = 0i64;
    for ch in item.id.chars().chain(item.name.chars()) {
        value = (ch as i64).wrapping_add((value << 5).wrapping_sub(value));
    }
    hsl_to_argb((value.abs() % 360) as f32, 178.0/255.0, 128.0/255.0)
}

fn hsl_to_argb(hue: f32, saturation: f32, lightness: f32) -> u32 {
    let chroma = (1.0 - (2.0*lightness - 1.0).abs()) * saturation;
    let segment = hue / 60.0;
    let x = chroma * (1.0 - (segment % 2.0 - 1.0).abs());
    let (r,g,b) = match segment as i32 {
        0 => (chroma,x,0.0), 1 => (x,chroma,0.0), 2 => (0.0,chroma,x),
        3 => (0.0,x,chroma), 4 => (x,0.0,chroma), _ => (chroma,0.0,x),
    };
    let m = lightness - chroma/2.0;
    argb(((r+m)*255.0).round() as u8, ((g+m)*255.0).round() as u8, ((b+m)*255.0).round() as u8, 255)
}

fn argb(red: u8, green: u8, blue: u8, alpha: u8) -> u32 {
    (alpha as u32) << 24 | (red as u32) << 16 | (green as u32) << 8 | blue as u32
}

fn parse_hex_argb(value: &str) -> Option<u32> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 { return None; }
    let number = u32::from_str_radix(value,16).ok()?;
    Some(argb(((number>>16)&0xFF) as u8, ((number>>8)&0xFF) as u8, (number&0xFF) as u8, 255))
}

fn scale_px(value: i32, dpi: u32) -> i32 {
    (value as f64 * dpi as f64 / 96.0).round() as i32
}

fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() }
fn point_in_rect(x:i32,y:i32,rect:RECT)->bool { x>=rect.left && x<rect.right && y>=rect.top && y<rect.bottom }
fn rect_intersects(left:RECT,right:RECT)->bool { left.left<right.right && left.right>right.left && left.top<right.bottom && left.bottom>right.top }
fn intersect_rect(left:RECT,right:RECT)->Option<RECT> {
    if !rect_intersects(left,right) { return None; }
    Some(RECT { left:left.left.max(right.left), top:left.top.max(right.top), right:left.right.min(right.right), bottom:left.bottom.min(right.bottom) })
}
