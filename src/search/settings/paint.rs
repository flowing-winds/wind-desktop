use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::GdiPlus::{
    CombineModeIntersect, GdipCreateBitmapFromFile, GdipDisposeImage, GdipDrawImageRectI,
    GdipDrawImageRectRectI, GdipGetImageHeight, GdipGetImageWidth, GdipRestoreGraphics,
    GdipSaveGraphics, GdipSetClipRectI, GpBitmap, GpGraphics, GpImage, RectF,
    StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
};

use crate::search::panel::{self, px, PanelLayout};
use crate::search::render::{self, PanelPaintData};
use crate::search::settings::layout::{
    self, ButtonId, Layout, Target, Widget, WidgetKind, FIT_OPTIONS, ICON_SOURCE_LABELS,
    NAV_LABELS, PAGE_COUNT, PAGE_HINTS, PAGE_TITLES,
};
use crate::search::icons::EngineIcons;
use crate::search::settings::model::{PreviewCache, SettingsState, Thumb};
use crate::ui;
use crate::web_icons::WebIconSource;

struct SettingsPalette {
    paper: u32,
    surface: u32,
    ink: u32,
    muted: u32,
    line: u32,
    accent: u32,
    accent_wash: u32,
    accent_solid: u32,
    on_accent: u32,
    stage: u32,
    danger: u32,
}

impl SettingsPalette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                paper: 0xFF0F_141E,
                surface: 0xFF17_1F2E,
                ink: 0xFFE9_EEF8,
                muted: 0xFF93_A1B6,
                line: 0xFF26_3145,
                accent: 0xFFA5_B4FC,
                accent_wash: 0xFF22_2B42,
                accent_solid: 0xFF81_8CF8,
                on_accent: 0xFF0F_141E,
                stage: 0xFF19_2130,
                danger: 0xFFF8_7171,
            }
        } else {
            Self {
                paper: 0xFFF5_F6F8,
                surface: 0xFFFF_FFFF,
                ink: 0xFF12_1826,
                muted: 0xFF66_7085,
                line: 0xFFE3_E7EE,
                accent: 0xFF4F_46E5,
                accent_wash: 0xFFEE_F1FF,
                accent_solid: 0xFF63_66F1,
                on_accent: 0xFFFF_FFFF,
                stage: 0xFFEC_EFF6,
                danger: 0xFFDC_2626,
            }
        }
    }
}

/// Surface colour (opaque) used for text fields and native EDIT backgrounds.
pub fn surface_color(dark: bool) -> u32 {
    SettingsPalette::new(dark).surface
}

pub fn ink_color(dark: bool) -> u32 {
    SettingsPalette::new(dark).ink
}

pub fn face_ui() -> Vec<u16> {
    ui::wide("Microsoft YaHei UI")
}

pub fn face_mono() -> Vec<u16> {
    ui::wide("Consolas")
}

#[allow(clippy::too_many_arguments)]
fn text(
    graphics: *mut GpGraphics,
    face: &[u16],
    size: i32,
    bold: bool,
    value: &str,
    rect: RECT,
    color: u32,
    align: i32,
    line_align: i32,
    ellipsis: bool,
) {
    let rect_f = RectF {
        X: rect.left as f32,
        Y: rect.top as f32,
        Width: (rect.right - rect.left).max(1) as f32,
        Height: (rect.bottom - rect.top).max(1) as f32,
    };
    ui::draw_text_cached(
        graphics, face, size.max(1), bold, value, rect_f, color, align, line_align, ellipsis,
    );
}

fn draw_nav_glyph(graphics: *mut GpGraphics, index: usize, rect: RECT, color: u32, scale: f32) {
    let stroke = (1.6 * scale).max(1.0);
    let inset = px(scale, 2);
    let left = rect.left + inset;
    let top = rect.top + inset;
    let right = rect.right - inset;
    let bottom = rect.bottom - inset;
    let width = (right - left).max(1);
    let height = (bottom - top).max(1);
    match index {
        0 => {
            // Wallpaper: framed picture with a small sun.
            ui::stroke_round_rect(graphics, left, top, right, bottom, px(scale, 4), color, stroke);
            let dot = (width / 5).max(2);
            ui::fill_round_rect(graphics, left + width / 4, top + height / 5, left + width / 4 + dot, top + height / 5 + dot, dot / 2, color);
            ui::draw_line(graphics, left + width / 5, bottom - height / 4, left + width / 2, top + height / 2, color, stroke);
            ui::draw_line(graphics, left + width / 2, top + height / 2, right - width / 5, bottom - height / 4, color, stroke);
        }
        1 => {
            // Search engine: magnifier.
            let radius = (width * 9 / 20).max(2);
            let cx = left + width / 2 - radius / 3;
            let cy = top + height / 2 - radius / 3;
            ui::stroke_round_rect(graphics, cx - radius, cy - radius, cx + radius, cy + radius, radius, color, stroke);
            ui::draw_line(graphics, cx + radius * 7 / 10, cy + radius * 7 / 10, right, bottom, color, stroke);
        }
        2 => {
            // Icons: rounded tile with an inner dot.
            ui::stroke_round_rect(graphics, left, top, right, bottom, px(scale, 5), color, stroke);
            let inner = (width / 3).max(2);
            ui::fill_round_rect(
                graphics, left + width / 2 - inner / 2, top + height / 2 - inner / 2,
                left + width / 2 + (inner - inner / 2), top + height / 2 + (inner - inner / 2),
                inner / 3, color,
            );
        }
        3 => {
            // Hotkey: keycap with two dots.
            ui::stroke_round_rect(graphics, left, top + height / 6, right, bottom - height / 6, px(scale, 4), color, stroke);
            let dot = (width / 7).max(2);
            let cy = top + height / 2;
            for offset in [width / 3, width * 2 / 3] {
                ui::fill_round_rect(
                    graphics, left + offset - dot / 2, cy - dot / 2, left + offset + (dot - dot / 2),
                    cy + (dot - dot / 2), dot / 2, color,
                );
            }
        }
        _ => {
            // Data: three bars of different widths.
            let bar = px(scale, 2).max(2);
            for (row, fraction) in [1.0f32, 0.7, 0.85].into_iter().enumerate() {
                let y = top + (height as f32 * (0.15 + row as f32 * 0.32)) as i32;
                ui::fill_round_rect(
                    graphics, left, y, left + (width as f32 * fraction) as i32, y + bar, bar / 2, color,
                );
            }
        }
    }
}

fn draw_button(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    label: &str,
    primary: bool,
    hovered: bool,
) {
    let radius = px(scale, 8);
    if primary {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.accent_solid);
    } else if hovered {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.accent_wash);
        ui::stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.accent, scale.max(1.0));
    } else {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.surface);
        ui::stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.line, scale.max(1.0));
    }
    let color = if primary { palette.on_accent } else { palette.accent };
    text(graphics, face, px(scale, 12), true, label, rect, color, StringAlignmentCenter, StringAlignmentCenter, true);
}

fn ensure_thumb(state: &mut SettingsState, reference: &str) {
    if state.thumbs.contains_key(reference) {
        return;
    }
    let path = state.assets_dir.join(reference);
    if !path.is_file() {
        return;
    }
    let wide_path = ui::wide(&path.to_string_lossy());
    let mut image: *mut GpBitmap = null_mut();
    if unsafe { GdipCreateBitmapFromFile(wide_path.as_ptr(), &mut image) } != 0 || image.is_null() {
        return;
    }
    let mut width = 0u32;
    let mut height = 0u32;
    unsafe {
        GdipGetImageWidth(image as *mut GpImage, &mut width);
        GdipGetImageHeight(image as *mut GpImage, &mut height);
    }
    if width == 0 || height == 0 {
        unsafe { GdipDisposeImage(image as *mut GpImage) };
        return;
    }
    state.thumbs.insert(
        reference.to_string(),
        Thumb::new(image as *mut GpImage, width as i32, height as i32),
    );
}

fn draw_icon_or_placeholder(
    graphics: *mut GpGraphics,
    icons: &mut EngineIcons,
    assets_dir: &Path,
    face: &[u16],
    reference: Option<&str>,
    name: &str,
    rect: RECT,
    radius: i32,
) {
    let size = (rect.right - rect.left).min(rect.bottom - rect.top).max(1);
    let drawn = reference.and_then(|value| icons.get(assets_dir, value, size, radius));
    if let Some(icon) = drawn {
        unsafe {
            GdipDrawImageRectI(graphics, (*icon).image(), rect.left, rect.top, size, size);
        }
        return;
    }
    ui::fill_round_rect(
        graphics, rect.left, rect.top, rect.left + size, rect.top + size, radius,
        render::placeholder_color(name),
    );
    let letter = name
        .chars()
        .find(|character| !character.is_whitespace())
        .and_then(|character| character.to_uppercase().next())
        .map(|character| character.to_string())
        .unwrap_or_else(|| "?".to_string());
    let font = ((size as f32) * 0.46).round().max(9.0) as i32;
    text(
        graphics, face, font, true, &letter,
        RECT { left: rect.left, top: rect.top, right: rect.left + size, bottom: rect.top + size },
        0xFFFF_FFFF, StringAlignmentCenter, StringAlignmentCenter, false,
    );
}

fn paint_engine_row(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    index: usize,
    selected: bool,
    enabled: bool,
    rect: RECT,
    hovered: bool,
) {
    // Split the borrow so the row can reuse cached icons without cloning the
    // name/icon strings on every repaint.
    let SettingsState { draft, icons, assets_dir, .. } = state;
    let Some(engine) = draft.engines.get(index) else {
        return;
    };
    let engine_name = engine.name.as_str();
    let engine_icon = engine.icon.as_deref();
    let aliases = render::alias_line(engine);
    if selected {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 8), palette.accent_wash);
        ui::fill_round_rect(
            graphics, rect.left, rect.top + px(scale, 8), rect.left + px(scale, 3), rect.bottom - px(scale, 8),
            px(scale, 1), palette.accent,
        );
    } else if hovered {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 8), palette.surface);
    }
    let size = px(scale, 26);
    let top = rect.top + ((rect.bottom - rect.top) - size) / 2;
    let tile = RECT { left: rect.left + px(scale, 12), top, right: rect.left + px(scale, 12) + size, bottom: top + size };
    draw_icon_or_placeholder(
        graphics, icons, assets_dir.as_path(), face, engine_icon, engine_name, tile, px(scale, 6),
    );
    let name_color = if enabled { palette.ink } else { palette.muted };
    text(
        graphics, face, px(scale, 13), selected, engine_name,
        RECT { left: tile.right + px(scale, 10), top: rect.top, right: rect.right - px(scale, 168), bottom: rect.bottom },
        name_color, StringAlignmentNear, StringAlignmentCenter, true,
    );
    text(
        graphics, face, px(scale, 11), false, &aliases,
        RECT { left: rect.right - px(scale, 160), top: rect.top, right: rect.right - px(scale, 30), bottom: rect.bottom },
        palette.muted, StringAlignmentFar, StringAlignmentCenter, true,
    );
    let dot = px(scale, 4).max(2);
    let cy = (rect.top + rect.bottom) / 2;
    let cx = rect.right - px(scale, 16);
    ui::fill_round_rect(
        graphics, cx - dot, cy - dot, cx + dot, cy + dot, dot,
        if enabled { palette.accent_solid } else { palette.line },
    );
}

fn paint_widget(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    mono: &[u16],
    layout: &Layout,
    widget: &Widget,
) {
    let scale = layout.scale;
    let rect = widget.rect;
    let control = widget.control;
    // Derive from this widget's own column so right-hand columns (engine
    // editor) label correctly instead of snapping back to the left column.
    let label_rect = RECT {
        left: rect.left + px(scale, 4),
        top: rect.top,
        right: control.left - px(scale, 10),
        bottom: rect.bottom,
    };
    let hovered = |target: Target, state: &SettingsState| state.hover == Some(target);
    match &widget.kind {
        WidgetKind::Subheading { text: value } => {
            text(
                graphics, face, px(scale, 14), true, value,
                RECT { left: rect.left + px(scale, 4), top: rect.top + px(scale, 6), right: rect.right, bottom: rect.bottom - px(scale, 4) },
                palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
            );
        }
        WidgetKind::Note { text: value } => {
            text(
                graphics, face, px(scale, 12), false, value,
                RECT { left: rect.left + px(scale, 4), top: rect.top, right: rect.right, bottom: rect.bottom },
                palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
            );
        }
        WidgetKind::Toggle { on, .. } => {
            text(graphics, face, px(scale, 13), false, &widget.label, label_rect, palette.ink, StringAlignmentNear, StringAlignmentCenter, true);
            let top = control.top + px(scale, 6);
            let bottom = control.bottom - px(scale, 6);
            let radius = ((bottom - top) / 2).max(1);
            ui::fill_round_rect(
                graphics, control.left, top, control.right, bottom, radius,
                if *on { palette.accent_solid } else { palette.line },
            );
            let knob = px(scale, 9).min(radius - px(scale, 2)).max(2);
            let cx = if *on { control.right - px(scale, 14) } else { control.left + px(scale, 14) };
            let cy = (top + bottom) / 2;
            ui::fill_round_rect(graphics, cx - knob, cy - knob, cx + knob, cy + knob, knob, 0xFFFF_FFFF);
        }
        WidgetKind::Slider { target, value, min, max, display } => {
            text(graphics, face, px(scale, 13), false, &widget.label, label_rect, palette.ink, StringAlignmentNear, StringAlignmentCenter, true);
            let track = layout::slider_track(control, scale);
            let mid = (track.top + track.bottom) / 2;
            let fraction = if max > min {
                ((*value - min) as f32 / (max - min) as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let x = track.left + ((track.right - track.left) as f32 * fraction).round() as i32;
            let thickness = px(scale, 4).max(2) as f32;
            ui::draw_line(graphics, track.left, mid, track.right, mid, palette.line, thickness);
            if x > track.left {
                ui::draw_line(graphics, track.left, mid, x, mid, palette.accent, thickness);
            }
            let knob = px(scale, 6).max(3);
            ui::fill_round_rect(graphics, x - knob, mid - knob, x + knob, mid + knob, knob, palette.accent);
            if state.drag.as_ref().is_some_and(|(drag_target, _)| drag_target == target) || hovered(*target, state) {
                ui::stroke_round_rect(graphics, x - knob - px(scale, 3), mid - knob - px(scale, 3), x + knob + px(scale, 3), mid + knob + px(scale, 3), knob + px(scale, 3), palette.accent, scale.max(1.0));
            }
            text(
                graphics, mono, px(scale, 12), false, display,
                RECT { left: track.right + px(scale, 4), top: control.top, right: control.right, bottom: control.bottom },
                palette.ink, StringAlignmentFar, StringAlignmentCenter, false,
            );
        }
        WidgetKind::Segment { segment, options, selected } => {
            text(graphics, face, px(scale, 13), false, &widget.label, label_rect, palette.ink, StringAlignmentNear, StringAlignmentCenter, true);
            let radius = px(scale, 8);
            ui::fill_round_rect(graphics, control.left, control.top, control.right, control.bottom, radius, palette.surface);
            ui::stroke_round_rect(graphics, control.left, control.top, control.right, control.bottom, radius, palette.line, scale.max(1.0));
            let count = options.len().max(1) as i32;
            let width = (control.right - control.left) / count;
            for (index, option) in options.iter().enumerate() {
                let left = control.left + index as i32 * width;
                let right = if index + 1 == options.len() { control.right } else { control.left + (index as i32 + 1) * width };
                let option_rect = RECT { left, top: control.top + px(scale, 3), right, bottom: control.bottom - px(scale, 3) };
                let active = index == *selected;
                let option_hover = state.hover == Some(Target::Segment(*segment, index));
                if active {
                    ui::fill_round_rect(graphics, option_rect.left, option_rect.top, option_rect.right, option_rect.bottom, px(scale, 6), palette.accent_wash);
                }
                let color = if active { palette.accent } else if option_hover { palette.ink } else { palette.muted };
                text(
                    graphics, face, px(scale, 11), active, *option,
                    RECT { left: option_rect.left + px(scale, 2), top: option_rect.top, right: option_rect.right - px(scale, 2), bottom: option_rect.bottom },
                    color, StringAlignmentCenter, StringAlignmentCenter, true,
                );
            }
        }
        WidgetKind::Button { target, label, primary } => {
            if !widget.label.is_empty() {
                text(graphics, face, px(scale, 13), false, &widget.label, label_rect, palette.ink, StringAlignmentNear, StringAlignmentCenter, true);
            }
            draw_button(graphics, palette, face, scale, control, label, *primary, hovered(*target, state));
        }
        WidgetKind::Buttons { items } => {
            let count = items.len().max(1) as i32;
            let gap = px(scale, 8);
            let total = control.right - control.left;
            let button_w = ((total - gap * (count - 1)) / count).min(px(scale, 160)).max(1);
            let mut left = control.left;
            for (target, label) in items {
                let button = RECT { left, top: control.top, right: left + button_w, bottom: control.bottom };
                draw_button(graphics, palette, face, scale, button, label, false, hovered(*target, state));
                left += button_w + gap;
            }
        }
        WidgetKind::Field { .. } => {
            text(graphics, face, px(scale, 13), false, &widget.label, label_rect, palette.ink, StringAlignmentNear, StringAlignmentCenter, true);
            ui::fill_round_rect(graphics, control.left, control.top, control.right, control.bottom, px(scale, 8), palette.surface);
            ui::stroke_round_rect(graphics, control.left, control.top, control.right, control.bottom, px(scale, 8), palette.line, scale.max(1.0));
        }
        WidgetKind::EngineRow { index, selected, enabled } => {
            let is_hover = state.hover == Some(Target::EngineRow(*index));
            paint_engine_row(graphics, state, palette, face, scale, *index, *selected, *enabled, rect, is_hover);
        }
        WidgetKind::IconPicker { icon, busy } => {
            let (tile, buttons) = layout::icon_picker_rects(control, scale);
            let selected = state.selected_engine;
            let SettingsState { draft, icons, assets_dir, .. } = state;
            let preview_name = selected
                .and_then(|index| draft.engines.get(index))
                .map(|engine| engine.name.as_str())
                .unwrap_or("");
            // Label sits to the left of the preview tile.
            text(
                graphics, face, px(scale, 13), false, "图标",
                RECT { left: rect.left + px(scale, 4), top: rect.top, right: tile.left - px(scale, 8), bottom: rect.bottom },
                palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
            );
            draw_icon_or_placeholder(
                graphics, icons, assets_dir.as_path(), face, icon.as_deref(), preview_name, tile, px(scale, 8),
            );
            let labels = [
                if *busy { "获取中…" } else { "自动获取" },
                "选择文件",
                "清除",
            ];
            let targets = [ButtonId::FetchIcon, ButtonId::PickIcon, ButtonId::ClearIcon];
            for (index, button) in buttons.iter().enumerate() {
                let target = Target::Button(targets[index]);
                draw_button(
                    graphics, palette, face, scale, *button, labels[index], false,
                    state.hover == Some(target) && !(*busy && index == 0),
                );
            }
        }
        WidgetKind::WallpaperGrid { items } => {
            let gap = px(scale, 8);
            let inner_w = rect.right - rect.left;
            let cell_w = ((inner_w - gap * 2) / 3).max(1);
            let cell_h = px(scale, 58);
            for (index, item) in items.iter().enumerate() {
                let row = (index / 3) as i32;
                let column = (index % 3) as i32;
                let left = rect.left + column * (cell_w + gap);
                let top = rect.top + row * (cell_h + gap);
                let cell = RECT { left, top, right: left + cell_w, bottom: top + cell_h };
                let hover = state.hover == Some(Target::WallpaperThumb(index));
                ui::fill_round_rect(graphics, cell.left, cell.top, cell.right, cell.bottom, px(scale, 8), palette.surface);
                ensure_thumb(state, &item.reference);
                let inset = px(scale, 4);
                let inner = RECT { left: cell.left + inset, top: cell.top + inset, right: cell.right - inset, bottom: cell.bottom - inset };
                if let Some(thumb) = state.thumbs.get(&item.reference) {
                    let target_w = (inner.right - inner.left).max(1);
                    let target_h = (inner.bottom - inner.top).max(1);
                    // Contain, never crop: keep the wallpaper's aspect ratio.
                    let factor = (target_w as f32 / thumb.width.max(1) as f32)
                        .min(target_h as f32 / thumb.height.max(1) as f32);
                    let draw_w = ((thumb.width.max(1) as f32 * factor).round() as i32)
                        .clamp(1, target_w);
                    let draw_h = ((thumb.height.max(1) as f32 * factor).round() as i32)
                        .clamp(1, target_h);
                    let draw_x = inner.left + (target_w - draw_w) / 2;
                    let draw_y = inner.top + (target_h - draw_h) / 2;
                    unsafe {
                        GdipDrawImageRectRectI(
                            graphics, thumb.image(), draw_x, draw_y, draw_w, draw_h,
                            0, 0, thumb.width, thumb.height, 2, null(), 0, null_mut(),
                        );
                    }
                } else {
                    ui::fill_round_rect(graphics, inner.left, inner.top, inner.right, inner.bottom, px(scale, 6), palette.accent_wash);
                }
                if item.selected {
                    ui::stroke_round_rect(graphics, cell.left, cell.top, cell.right, cell.bottom, px(scale, 8), palette.accent, (2.0 * scale).max(1.0));
                } else if hover {
                    ui::stroke_round_rect(graphics, cell.left, cell.top, cell.right, cell.bottom, px(scale, 8), palette.accent, scale.max(1.0));
                } else {
                    ui::stroke_round_rect(graphics, cell.left, cell.top, cell.right, cell.bottom, px(scale, 8), palette.line, scale.max(1.0));
                }
            }
        }
        WidgetKind::IconSamples => {
            text(
                graphics, face, px(scale, 12), false, &widget.label,
                RECT { left: rect.left + px(scale, 4), top: rect.top, right: rect.right, bottom: rect.top + px(scale, 24) },
                palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
            );
            let SettingsState { draft, icons, assets_dir, .. } = state;
            let samples: Vec<(Option<&str>, &str)> = draft
                .engines
                .iter()
                .filter(|engine| engine.enabled)
                .take(6)
                .map(|engine| (engine.icon.as_deref(), engine.name.as_str()))
                .collect();
            let icon_size = ((draft.icon.size.max(12) as f32) * scale).round().clamp(12.0, px(scale, 46) as f32) as i32;
            let icon_radius = ((draft.icon.radius.max(0) as f32) * scale).round() as i32;
            let slot_w = ((control.right - control.left) / 6).max(1);
            for (slot, (icon, name)) in samples.iter().enumerate() {
                let center_x = control.left + slot_w * slot as i32 + slot_w / 2;
                let center_y = (control.top + control.bottom) / 2;
                let left = center_x - icon_size / 2;
                let top = center_y - icon_size / 2;
                let tile = RECT { left, top, right: left + icon_size, bottom: top + icon_size };
                draw_icon_or_placeholder(
                    graphics, icons, assets_dir.as_path(), face, *icon, name, tile, icon_radius,
                );
            }
        }
    }
}

fn paint_card(graphics: *mut GpGraphics, palette: &SettingsPalette, rect: RECT, scale: f32) {
    let radius = px(scale, 14);
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.surface);
    ui::stroke_round_rect(
        graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
        palette.line, 1.0,
    );
}

/// Paints the whole settings window into `graphics` (a GDI+ context on the
/// double-buffer memory DC).
pub fn paint_settings(graphics: *mut GpGraphics, state: &mut SettingsState) {
    let scale = state.scale;
    let layout = layout::compute(state.client_w, state.client_h, scale);
    let page = layout::build_page(state, &layout);
    let palette = SettingsPalette::new(state.dark);
    let face = face_ui();
    let mono = face_mono();

    ui::fill_rect(graphics, 0, 0, layout.client_w, layout.client_h, palette.paper);

    // Navigation column
    text(
        graphics, &face, px(scale, 16), true, "搜索面板设置", layout.nav_header,
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );
    for index in 0..PAGE_COUNT {
        let rect = layout.nav[index];
        if state.page == index {
            ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 10), palette.accent_wash);
            ui::fill_round_rect(
                graphics, rect.left, rect.top + px(scale, 9), rect.left + px(scale, 3), rect.bottom - px(scale, 9),
                px(scale, 1), palette.accent,
            );
        }
        let color = if state.page == index {
            palette.accent
        } else if state.hover == Some(Target::Page(index)) {
            palette.ink
        } else {
            palette.muted
        };
        let glyph_size = px(scale, 18);
        let glyph_top = (rect.top + rect.bottom - glyph_size) / 2;
        let glyph = RECT {
            left: rect.left + px(scale, 14),
            top: glyph_top,
            right: rect.left + px(scale, 14) + glyph_size,
            bottom: glyph_top + glyph_size,
        };
        draw_nav_glyph(graphics, index, glyph, color, scale);
        text(
            graphics, &face, px(scale, 13), state.page == index, NAV_LABELS[index],
            RECT { left: glyph.right + px(scale, 10), top: rect.top, right: rect.right - px(scale, 8), bottom: rect.bottom },
            color, StringAlignmentNear, StringAlignmentCenter, true,
        );
    }
    ui::draw_line(
        graphics, layout.form.left - layout.px(9), layout.px(24),
        layout.form.left - layout.px(9), layout.footer_top - layout.px(8),
        palette.line, 1.0,
    );

    // Header
    text(
        graphics, &face, px(scale, 22), true, PAGE_TITLES[state.page], layout.title,
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );
    text(
        graphics, &face, px(scale, 12), false, PAGE_HINTS[state.page], layout.hint,
        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
    );

    // Content cards. The engine page gets one card per column; the other
    // no-preview pages use a centered column so labels stay close to controls.
    if state.page == 1 {
        paint_card(graphics, &palette, layout.form, scale);
        paint_card(graphics, &palette, layout.engine_editor, scale);
    } else if state.page == 0 {
        paint_card(graphics, &palette, layout.form, scale);
    } else {
        paint_card(graphics, &palette, layout.simple_form, scale);
    }

    // Scrollable form. Clip to the whole content area: the engine page's
    // editor lives in a second column to the right of the scrolling list.
    let mut saved: u32 = 0;
    unsafe {
        GdipSaveGraphics(graphics, &mut saved);
        GdipSetClipRectI(
            graphics, layout.content.left, layout.content.top,
            (layout.content.right - layout.content.left).max(1),
            (layout.content.bottom - layout.content.top).max(1),
            CombineModeIntersect,
        );
    }
    let saved_clip = ui::push_text_clip(layout.content);
    for widget in &page.widgets {
        paint_widget(graphics, state, &palette, &face, &mono, &layout, widget);
    }
    ui::pop_text_clip(saved_clip);
    unsafe { GdipRestoreGraphics(graphics, saved); }

    if page.max_scroll > 0 {
        let scroll_body = if state.page == 0 || state.page == 1 {
            layout.form
        } else {
            layout.simple_form
        };
        let view_height = (scroll_body.bottom - scroll_body.top).max(1);
        let thumb_height = ((view_height * view_height) / (view_height + page.max_scroll))
            .max(px(scale, 24))
            .min(view_height);
        let progress = (state.scroll.clamp(0, page.max_scroll) as f32) / (page.max_scroll as f32);
        let top = scroll_body.top + ((view_height - thumb_height) as f32 * progress).round() as i32;
        let x_right = scroll_body.right - px(scale, 2);
        let x_left = x_right - px(scale, 4);
        ui::fill_round_rect(graphics, x_left, top, x_right, top + thumb_height, px(scale, 2), palette.line);
    }

    // Preview stage: only the wallpaper page needs it. The stage uses a soft
    // neutral card (no dark backdrop / dot grid / black shadow).
    if state.page == 0 {
        let stage_radius = px(scale, 16);
        ui::fill_round_rect(
            graphics, layout.stage.left, layout.stage.top, layout.stage.right, layout.stage.bottom,
            stage_radius, palette.stage,
        );
        ui::stroke_round_rect(
            graphics, layout.stage.left, layout.stage.top, layout.stage.right, layout.stage.bottom,
            stage_radius, palette.line, 1.0,
        );

        let (preview, preview_scale, _logical_w, _logical_h) =
            layout::preview_rect(&layout, &state.draft, state.wallpaper_dims);
        let preview_w = (preview.right - preview.left).max(1);
        let preview_h = (preview.bottom - preview.top).max(1);
        let preview_radius = ((state.draft.panel.corner_radius.max(0) as f32) * preview_scale).round() as i32;
        let dark = state.dark;
        let key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            preview_w,
            preview_h,
            preview_scale.to_bits(),
            dark,
            state.draft.wallpaper.image.as_deref().unwrap_or(""),
            state.draft.wallpaper.fit,
            state.draft.panel.dim,
            state.draft.panel.corner_radius,
            state.draft.panel.size_mode,
            state.draft.panel.width,
            state.draft.panel.height,
        );
        if state
            .preview_cache
            .as_ref()
            .map_or(true, |cache| cache.key != key)
        {
            // Decoding and scaling the wallpaper every hover is expensive.
            // Rebuild only when one of the key inputs actually changed.
            let canvas = render::render_wallpaper_canvas(
                preview_w, preview_h, preview_scale, &state.draft, &state.assets_dir, dark,
            );
            state.preview_cache = Some(PreviewCache { key, pixels: canvas });
        }
        if let Some(cache) = state.preview_cache.as_ref() {
            render::draw_pixel_image(
                graphics, &cache.pixels, preview_w, preview_h,
                preview.left, preview.top, preview_w, preview_h,
            );
        }
        ui::stroke_round_rect(
            graphics, preview.left, preview.top, preview.right, preview.bottom,
            preview_radius, palette.line, 1.0,
        );
        let panel_layout: PanelLayout =
            panel::layout_at(preview.left, preview.top, preview_w, preview_h, preview_scale, &state.draft);
        let visible: Vec<usize> = state
            .draft
            .engines
            .iter()
            .enumerate()
            .filter(|(_, engine)| engine.enabled)
            .map(|(index, _)| index)
            .collect();
        let selected: Vec<usize> = if visible.len() > 2 { vec![2] } else { Vec::new() };
        {
            let SettingsState { draft, assets_dir, icons, .. } = state;
            let mut data = PanelPaintData {
                dark,
                engines: draft.engines.as_slice(),
                icons,
                assets_dir: assets_dir.as_path(),
                query: "",
                visible: &visible,
                current: 0,
                selected: &selected,
                hover: None,
                scroll: 0,
                draw_input_text: true,
            };
            render::paint_panel(graphics, &panel_layout, &mut data);
        }

        // Spec strip
        let draft = &state.draft;
        let size_text = if draft.panel.size_mode == "fixed" {
            format!("{}×{}", draft.panel.width, draft.panel.height)
        } else {
            "跟随壁纸".to_string()
        };
        let fit_index = layout::FIT_KEYS
            .iter()
            .position(|key| *key == draft.wallpaper.fit)
            .unwrap_or(0);
        let source_index = WebIconSource::ALL
            .iter()
            .position(|source| *source == draft.icon.source())
            .unwrap_or(0);
        let spec_mid = layout.spec.top + (layout.spec.bottom - layout.spec.top) / 2;
        let line1 = format!(
            "{}  ·  圆角 {} px  ·  压暗 {}%",
            size_text, draft.panel.corner_radius, draft.panel.dim
        );
        let line2 = format!(
            "图标 {} / {} px  ·  {}  ·  {}  ·  {} 个启用引擎",
            draft.icon.size,
            draft.icon.radius,
            FIT_OPTIONS[fit_index],
            ICON_SOURCE_LABELS[source_index],
            visible.len()
        );
        text(
            graphics, &face, px(scale, 11), false, &line1,
            RECT { left: layout.spec.left + px(scale, 4), top: layout.spec.top, right: layout.spec.right, bottom: spec_mid },
            palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
        );
        text(
            graphics, &face, px(scale, 11), false, &line2,
            RECT { left: layout.spec.left + px(scale, 4), top: spec_mid, right: layout.spec.right, bottom: layout.spec.bottom },
            palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
        );
    }

    // Footer
    ui::draw_line(graphics, 0, layout.footer_top, layout.client_w, layout.footer_top, palette.line, 1.0);
    if !state.message.is_empty() {
        let color = if state.message_error { palette.danger } else { palette.accent };
        text(
            graphics, &face, px(scale, 12), false, &state.message, layout.message,
            color, StringAlignmentNear, StringAlignmentCenter, true,
        );
    }
    let cancel_hover = state.hover == Some(Target::Button(ButtonId::Cancel));
    let save_hover = state.hover == Some(Target::Button(ButtonId::Save));
    draw_button(graphics, &palette, &face, scale, layout.cancel, "取消", false, cancel_hover);
    draw_button(graphics, &palette, &face, scale, layout.save, "保存设置", true, save_hover);

    // Focus ring
    let ring = |rect: RECT| {
        ui::stroke_round_rect(
            graphics, rect.left - px(scale, 2), rect.top - px(scale, 2),
            rect.right + px(scale, 2), rect.bottom + px(scale, 2), px(scale, 8),
            palette.accent, (1.5 * scale).max(1.0),
        );
    };
    if state.capturing {
        if let Some((_, rect)) = page
            .hits
            .iter()
            .find(|(target, _)| *target == Target::Button(ButtonId::CaptureHotkey))
        {
            ring(*rect);
        }
    } else if let Some(target) = state.focus {
        match target {
            Target::Button(ButtonId::Cancel) => ring(layout.cancel),
            Target::Button(ButtonId::Save) => ring(layout.save),
            Target::Page(index) if index < PAGE_COUNT => ring(layout.nav[index]),
            _ => {
                if let Some((_, rect)) = page.hits.iter().find(|(hit, _)| *hit == target) {
                    ring(*rect);
                }
            }
        }
    }
}
