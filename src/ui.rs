use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;

use chrono::Local;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, IntersectClipRect, RestoreDC,
    SaveDC, SelectObject, SetBkMode,
    SetTextColor, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
};

use crate::models::{Item, Library, Theme};
use crate::storage::AppData;

const SIDEBAR_WIDTH: i32 = 156;
const SIDEBAR_TOP: i32 = 84;
const SIDEBAR_ENTRY_HEIGHT: i32 = 44;
const CONTENT_LEFT: i32 = SIDEBAR_WIDTH + 28;
const CONTENT_RIGHT_MARGIN: i32 = 24;
const CONTENT_BOTTOM_MARGIN: i32 = 24;
const TRANSPARENT: i32 = 1;

#[derive(Debug, Clone)]
struct CardHit {
    item_id: String,
    rect: RECT,
}

#[derive(Debug, Clone)]
struct CategoryHit {
    category_id: String,
    rect: RECT,
}

#[derive(Debug)]
pub struct LauncherUi {
    current_category: String,
    selected_item: Option<String>,
    hovered_item: Option<String>,
    scroll_offset: i32,
    max_scroll: i32,
    card_hits: Vec<CardHit>,
    category_hits: Vec<CategoryHit>,
}

impl LauncherUi {
    pub fn new(app_data: &AppData) -> Self {
        let current_category = if app_data
            .library
            .categories
            .iter()
            .any(|category| category.id == "General")
        {
            "General".to_string()
        } else {
            app_data
                .library
                .categories
                .first()
                .map(|category| category.id.clone())
                .unwrap_or_else(|| "General".to_string())
        };

        Self {
            current_category,
            selected_item: None,
            hovered_item: None,
            scroll_offset: 0,
            max_scroll: 0,
            card_hits: Vec::new(),
            category_hits: Vec::new(),
        }
    }

    pub fn paint(&mut self, hdc: *mut c_void, client: RECT, app_data: &AppData) {
        let theme = &app_data.settings.theme;
        let dark = theme.mode == "dark";
        let background = if dark {
            rgb(15, 23, 42)
        } else {
            rgb(248, 250, 252)
        };
        let sidebar_background = if dark {
            rgb(17, 24, 39)
        } else {
            rgb(15, 23, 42)
        };
        let muted = if dark {
            rgb(148, 163, 184)
        } else {
            rgb(100, 116, 139)
        };
        let primary_text = if dark {
            rgb(226, 232, 240)
        } else {
            rgb(15, 23, 42)
        };
        let sidebar_text = rgb(203, 213, 225);
        let accent = rgb(79, 70, 229);

        unsafe {
            fill_rect(hdc, client, background);
            fill_rect(
                hdc,
                RECT {
                    left: 0,
                    top: 0,
                    right: SIDEBAR_WIDTH,
                    bottom: client.bottom,
                },
                sidebar_background,
            );
        }

        let ui_face = wide("Microsoft YaHei UI");
        let clock_face = wide("Segoe UI");
        let sidebar_font = unsafe { create_font(15, 600, &ui_face) };
        let title_font = unsafe { create_font(22, 700, &ui_face) };
        let clock_font = unsafe {
            create_font(
                ((theme.clock.size * 9.0) as i32).clamp(30, 88),
                700,
                &clock_face,
            )
        };
        let date_font = unsafe { create_font(16, 400, &ui_face) };
        let card_font = unsafe { create_font(theme.icon.name_size.clamp(10, 24), 600, &ui_face) };

        unsafe {
            draw_text(
                hdc,
                title_font,
                "Wind",
                RECT {
                    left: 22,
                    top: 20,
                    right: SIDEBAR_WIDTH - 16,
                    bottom: 54,
                },
                rgb(255, 255, 255),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        self.category_hits.clear();
        for (index, category) in app_data.library.categories.iter().enumerate() {
            let top = SIDEBAR_TOP + index as i32 * SIDEBAR_ENTRY_HEIGHT;
            if top + 38 > client.bottom {
                break;
            }
            let rect = RECT {
                left: 12,
                top,
                right: SIDEBAR_WIDTH - 12,
                bottom: top + 38,
            };
            let selected = category.id == self.current_category;
            unsafe {
                if selected {
                    fill_rect(hdc, rect, accent);
                    fill_rect(
                        hdc,
                        RECT {
                            left: rect.left,
                            top: rect.top + 12,
                            right: rect.left + 4,
                            bottom: rect.bottom - 12,
                        },
                        rgb(196, 181, 253),
                    );
                }
                draw_text(
                    hdc,
                    sidebar_font,
                    &category.label,
                    RECT {
                        left: rect.left + 18,
                        top: rect.top,
                        right: rect.right - 10,
                        bottom: rect.bottom,
                    },
                    if selected {
                        rgb(255, 255, 255)
                    } else {
                        sidebar_text
                    },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            self.category_hits.push(CategoryHit {
                category_id: category.id.clone(),
                rect,
            });
        }

        if theme.clock.show {
            let now = Local::now();
            let clock = now.format("%H:%M:%S").to_string();
            let date = now.format("%Y-%m-%d").to_string();
            let clock_color = parse_hex_color(&theme.clock.color).unwrap_or(primary_text);
            unsafe {
                draw_text(
                    hdc,
                    clock_font,
                    &clock,
                    RECT {
                        left: CONTENT_LEFT,
                        top: 14,
                        right: client.right - CONTENT_RIGHT_MARGIN,
                        bottom: 80,
                    },
                    clock_color,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                draw_text(
                    hdc,
                    date_font,
                    &date,
                    RECT {
                        left: CONTENT_LEFT,
                        top: 76,
                        right: client.right - CONTENT_RIGHT_MARGIN,
                        bottom: 102,
                    },
                    muted,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
        }

        let category_top = if theme.clock.show { 102 } else { 18 };
        let category_label = app_data
            .library
            .categories
            .iter()
            .find(|category| category.id == self.current_category)
            .map(|category| category.label.as_str())
            .unwrap_or("Wind Desktop");
        unsafe {
            draw_text(
                hdc,
                title_font,
                category_label,
                RECT {
                    left: CONTENT_LEFT,
                    top: category_top,
                    right: client.right - CONTENT_RIGHT_MARGIN,
                    bottom: category_top + 30,
                },
                primary_text,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }

        let items = visible_items(&app_data.library, &self.current_category);
        self.paint_cards(
            hdc,
            client,
            theme,
            &items,
            dark,
            muted,
            primary_text,
            card_font,
            if theme.clock.show { 140 } else { 66 },
        );

        unsafe {
            DeleteObject(sidebar_font);
            DeleteObject(title_font);
            DeleteObject(clock_font);
            DeleteObject(date_font);
            DeleteObject(card_font);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_cards(
        &mut self,
        hdc: *mut c_void,
        client: RECT,
        theme: &Theme,
        items: &[&Item],
        dark: bool,
        muted: u32,
        primary_text: u32,
        card_font: *mut c_void,
        grid_top: i32,
    ) {
        let content_left = CONTENT_LEFT;
        let content_right = (client.right - CONTENT_RIGHT_MARGIN).max(content_left + 1);
        let content_width = content_right - content_left;
        let viewport_height = (client.bottom - CONTENT_BOTTOM_MARGIN - grid_top).max(1);
        let icon_size = theme.icon.size.clamp(20, 160);
        let card_width = (icon_size + 44).max(96);
        let show_name = theme.icon.show_name;
        let name_size = theme.icon.name_size.clamp(8, 32);
        let card_height = icon_size + 28 + if show_name { name_size + 18 } else { 0 };
        let gap_x = ((theme.icon.gap as f32 * 0.38) as i32).clamp(12, 40);
        let gap_y = ((theme.icon.gap as f32 * 0.24) as i32).clamp(10, 32);
        let columns = (((content_width + gap_x) / (card_width + gap_x)).max(1)) as usize;
        let rows = (items.len() + columns - 1) / columns;
        let total_height = if items.is_empty() {
            0
        } else {
            rows as i32 * card_height + (rows.saturating_sub(1)) as i32 * gap_y
        };
        self.max_scroll = (total_height - viewport_height).max(0);
        self.scroll_offset = self.scroll_offset.clamp(0, self.max_scroll);

        let grid_width = columns as i32 * card_width + (columns.saturating_sub(1)) as i32 * gap_x;
        let start_x = content_left + ((content_width - grid_width) / 2).max(0);
        let name_color = parse_hex_color(&theme.icon.name_color).unwrap_or(primary_text);
        let selected_background = if dark {
            rgb(30, 41, 59)
        } else {
            rgb(238, 242, 255)
        };
        let hover_background = if dark {
            rgb(30, 41, 59)
        } else {
            rgb(241, 245, 249)
        };

        self.card_hits.clear();
        let saved_dc = unsafe { SaveDC(hdc) };
        unsafe {
            IntersectClipRect(
                hdc,
                content_left,
                grid_top,
                content_right,
                client.bottom - CONTENT_BOTTOM_MARGIN,
            );
        }

        for (index, item) in items.iter().enumerate() {
            let row = index / columns;
            let column = index % columns;
            let left = start_x + column as i32 * (card_width + gap_x);
            let top = grid_top + row as i32 * (card_height + gap_y) - self.scroll_offset;
            let card = RECT {
                left,
                top,
                right: left + card_width,
                bottom: top + card_height,
            };
            if !rect_intersects(card, client) || card.bottom <= grid_top {
                continue;
            }

            let selected = self.selected_item.as_deref() == Some(item.id.as_str());
            let hovered = self.hovered_item.as_deref() == Some(item.id.as_str());
            unsafe {
                if selected || hovered {
                    fill_rect(
                        hdc,
                        card,
                        if selected {
                            selected_background
                        } else {
                            hover_background
                        },
                    );
                }

                let tile = RECT {
                    left: card.left + (card_width - icon_size) / 2,
                    top: card.top + 8,
                    right: card.left + (card_width + icon_size) / 2,
                    bottom: card.top + 8 + icon_size,
                };
                fill_rect(hdc, tile, item_tile_color(item));
                let letter = item
                    .icon_text
                    .as_deref()
                    .or_else(|| item.name.chars().next().map(|_| item.name.as_str()))
                    .unwrap_or("?")
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string();
                draw_text(
                    hdc,
                    card_font,
                    &letter,
                    tile,
                    rgb(255, 255, 255),
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                if show_name {
                    draw_text(
                        hdc,
                        card_font,
                        &item.name,
                        RECT {
                            left: card.left + 4,
                            top: tile.bottom + 6,
                            right: card.right - 4,
                            bottom: card.bottom - 2,
                        },
                        name_color,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                } else if item.kind != "url" && !Path::new(&item.path).exists() {
                    fill_rect(
                        hdc,
                        RECT {
                            left: tile.right - 10,
                            top: tile.top,
                            right: tile.right,
                            bottom: tile.top + 10,
                        },
                        rgb(245, 158, 11),
                    );
                }
            }

            self.card_hits.push(CardHit {
                item_id: item.id.clone(),
                rect: card,
            });
        }

        if items.is_empty() {
            let empty_font = unsafe { create_font(15, 400, &wide("Microsoft YaHei UI")) };
            unsafe {
                draw_text(
                    hdc,
                    empty_font,
                    "这个分组还没有项目",
                    RECT {
                        left: content_left,
                        top: grid_top + 40,
                        right: content_right,
                        bottom: grid_top + 80,
                    },
                    muted,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                DeleteObject(empty_font);
            }
        }

        if saved_dc != 0 {
            unsafe {
                RestoreDC(hdc, saved_dc);
            }
        }
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) -> bool {
        let hovered = self
            .card_hits
            .iter()
            .rev()
            .find(|hit| point_in_rect(x, y, hit.rect))
            .map(|hit| hit.item_id.clone());
        if hovered == self.hovered_item {
            false
        } else {
            self.hovered_item = hovered;
            true
        }
    }

    pub fn click(&mut self, x: i32, y: i32) -> bool {
        if let Some(category) = self
            .category_hits
            .iter()
            .find(|hit| point_in_rect(x, y, hit.rect))
            .cloned()
        {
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

        let selected = self
            .card_hits
            .iter()
            .rev()
            .find(|hit| point_in_rect(x, y, hit.rect))
            .map(|hit| hit.item_id.clone());
        if selected != self.selected_item {
            self.selected_item = selected;
            true
        } else {
            false
        }
    }

    pub fn double_click(&self, x: i32, y: i32) -> Option<String> {
        self.card_hits
            .iter()
            .rev()
            .find(|hit| point_in_rect(x, y, hit.rect))
            .map(|hit| hit.item_id.clone())
    }

    pub fn wheel(&mut self, delta: i32) -> bool {
        if self.max_scroll <= 0 || delta == 0 {
            return false;
        }
        let steps = delta / 120;
        let next = (self.scroll_offset - steps * 72).clamp(0, self.max_scroll);
        if next == self.scroll_offset {
            false
        } else {
            self.scroll_offset = next;
            true
        }
    }

    pub fn selected_item(&self) -> Option<&str> {
        self.selected_item.as_deref()
    }
}

fn visible_items<'a>(library: &'a Library, category: &str) -> Vec<&'a Item> {
    let by_id: HashMap<&str, &Item> = library
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    let mut seen = HashSet::new();
    let mut items = Vec::new();

    for item_id in &library.item_order {
        if let Some(item) = by_id.get(item_id.as_str()) {
            seen.insert(item.id.as_str());
            if item.category == category {
                items.push(*item);
            }
        }
    }
    for item in &library.items {
        if !seen.contains(item.id.as_str()) && item.category == category {
            items.push(item);
        }
    }
    items
}

unsafe fn create_font(height: i32, weight: i32, face: &[u16]) -> *mut c_void {
    CreateFontW(
        -height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    )
}

unsafe fn fill_rect(hdc: *mut c_void, rect: RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    if brush.is_null() {
        return;
    }
    FillRect(hdc, &rect, brush);
    DeleteObject(brush);
}

unsafe fn draw_text(
    hdc: *mut c_void,
    font: *mut c_void,
    text: &str,
    mut rect: RECT,
    color: u32,
    flags: u32,
) {
    if font.is_null() {
        return;
    }
    let previous = SelectObject(hdc, font);
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, color);
    let mut buffer: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    DrawTextW(hdc, buffer.as_mut_ptr(), -1, &mut rect, flags);
    SelectObject(hdc, previous);
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | ((green as u32) << 8) | ((blue as u32) << 16)
}

fn parse_hex_color(value: &str) -> Option<u32> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 {
        return None;
    }
    let number = u32::from_str_radix(value, 16).ok()?;
    let red = ((number >> 16) & 0xFF) as u8;
    let green = ((number >> 8) & 0xFF) as u8;
    let blue = (number & 0xFF) as u8;
    Some(rgb(red, green, blue))
}

fn item_tile_color(item: &Item) -> u32 {
    if let Some(color) = item.color.as_deref().and_then(parse_hex_color) {
        return color;
    }
    const PALETTE: [(u8, u8, u8); 10] = [
        (79, 70, 229),
        (8, 145, 178),
        (5, 150, 105),
        (217, 119, 6),
        (225, 29, 72),
        (147, 51, 234),
        (37, 99, 235),
        (13, 148, 136),
        (190, 24, 93),
        (71, 85, 105),
    ];
    let hash = item
        .id
        .bytes()
        .chain(item.name.bytes())
        .fold(0usize, |value, byte| value.wrapping_mul(33) ^ byte as usize);
    let (red, green, blue) = PALETTE[hash % PALETTE.len()];
    rgb(red, green, blue)
}

fn point_in_rect(x: i32, y: i32, rect: RECT) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

fn rect_intersects(left: RECT, right: RECT) -> bool {
    left.left < right.right
        && left.right > right.left
        && left.top < right.bottom
        && left.bottom > right.top
}
