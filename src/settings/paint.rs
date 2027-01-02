use std::path::Path;
use std::ptr::{null, null_mut};

use chrono::Local;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{BitBlt, GdiFlush, SRCCOPY};
use windows_sys::Win32::Graphics::GdiPlus::{
    CombineModeIntersect, GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0, GdipCreateFromHDC, GdipDeleteGraphics,
    GdipDeletePath, GdipDisposeImage, GdipDrawImageRectI, GdipDrawImageRectRectI,
    GdipGetImageGraphicsContext, GdipGetImageHeight, GdipGetImageWidth, GdipGetInterpolationMode,
    GdipGetVisibleClipBoundsI, GdipRestoreGraphics,
    GdipSaveGraphics, GdipSetClipPath, GdipSetClipRectI, GdipSetSmoothingMode, GdipSetTextRenderingHint,
    GdipGraphicsClear, GdipSetInterpolationMode, InterpolationModeNearestNeighbor, TextRenderingHintClearTypeGridFit,
    GpBitmap, GpGraphics, GpImage, Rect as ImageRect, RectF, SmoothingModeNone,
    LinearGradientModeForwardDiagonal,
    StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
};

use crate::search::icons::EngineIcons;
use crate::search::panel::{self, px, PanelLayout};
use crate::search::render::{self, PanelPaintData};
use crate::settings::layout::{
    self, BetweenControl, ButtonId, ButtonStyle, Glyph, Layout, PillTone, Section, Target, Widget,
    WidgetKind, DESKTOP_NAV_LABELS, NAV_LABELS, SYSTEM_NAV_LABELS,
};
use crate::settings::model::{AppearanceCache, PreviewCache, SettingsState, Thumb, WallpaperPreview};
use crate::ui;

const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;
const MAX_APPEARANCE_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_WALLPAPER_PREVIEW_PIXELS: usize = 4 * 1024 * 1024;
const WALLPAPER_TILE_SIZE: i32 = 1024;

struct SettingsPalette {
    paper: u32,
    sidebar: u32,
    surface: u32,
    ink: u32,
    secondary: u32,
    muted: u32,
    line: u32,
    line_strong: u32,
    accent: u32,
    accent_dark: u32,
    accent_wash: u32,
    accent_solid: u32,
    accent_solid_hover: u32,
    on_accent: u32,
    stage: u32,
    green: u32,
    green_wash: u32,
    red: u32,
    red_line: u32,
    red_wash: u32,
    field_bg: u32,
    segment_bg: u32,
    segment_active: u32,
    hover_bg: u32,
    info_bg: u32,
    info_ink: u32,
    shadow: u32,
}

impl SettingsPalette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                paper: 0xFF1C_1C1E,
                sidebar: 0xFF27_2729,
                surface: 0xFF2C_2C2E,
                ink: 0xFFF5_F5F7,
                secondary: 0xFFBB_BBC1,
                muted: 0xFF8E_8E93,
                line: 0xFF3A_3A3E,
                line_strong: 0xFF54_545A,
                accent: 0xFF40_9CFF,
                accent_dark: 0xFF70_B5FF,
                accent_wash: 0xFF1D_3550,
                accent_solid: 0xFF0A_84FF,
                accent_solid_hover: 0xFF40_9CFF,
                on_accent: 0xFFFF_FFFF,
                stage: 0xFF23_2326,
                green: 0xFF30_D158,
                green_wash: 0xFF17_352C,
                red: 0xFFF8_7171,
                red_line: 0xFF4A_2A33,
                red_wash: 0xFF2A_1C24,
                field_bg: 0xFF23_2326,
                segment_bg: 0xFF44_444A,
                segment_active: 0xFF54_545A,
                hover_bg: 0xFF34_3438,
                info_bg: 0xFF26_2630,
                info_ink: 0xFFBB_BBC1,
                shadow: 0x1800_0000,
            }
        } else {
            Self {
                paper: 0xFFF9_F9FA,
                sidebar: 0xFFEB_ECEE,
                surface: 0xFFFF_FFFF,
                ink: 0xFF1D_1D1F,
                secondary: 0xFF61_6166,
                muted: 0xFF80_8085,
                line: 0xFFE5_E5E9,
                line_strong: 0xFFCC_CCD2,
                accent: 0xFF0A_84FF,
                accent_dark: 0xFF00_6DEB,
                accent_wash: 0xFFEA_F4FF,
                accent_solid: 0xFF0A_84FF,
                accent_solid_hover: 0xFF00_6DEB,
                on_accent: 0xFFFF_FFFF,
                stage: 0xFFEF_EFF2,
                green: 0xFF28_C653,
                green_wash: 0xFFEC_F8F3,
                red: 0xFFDC_5260,
                red_line: 0xFFF4_D6DA,
                red_wash: 0xFFFF_F4F5,
                field_bg: 0xFFF5_F5F7,
                segment_bg: 0xFFDF_DFE4,
                segment_active: 0xFFFF_FFFF,
                hover_bg: 0xFFE1_E2E5,
                info_bg: 0xFFF1_F5FA,
                info_ink: 0xFF61_6166,
                shadow: 0x0900_0000,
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

fn estimate_text_width(value: &str, size: i32) -> i32 {
    let mut width = 0.0f32;
    for character in value.chars() {
        if character.is_ascii() {
            width += size as f32 * 0.56;
        } else {
            width += size as f32;
        }
    }
    width.round().max(1.0) as i32
}

fn fill_circle(graphics: *mut GpGraphics, cx: i32, cy: i32, radius: i32, color: u32) {
    let radius = radius.max(1);
    ui::fill_round_rect(graphics, cx - radius, cy - radius, cx + radius, cy + radius, radius, color);
}

fn stroke_circle(graphics: *mut GpGraphics, cx: i32, cy: i32, radius: i32, color: u32, width: f32) {
    let radius = radius.max(1);
    ui::stroke_round_rect(graphics, cx - radius, cy - radius, cx + radius, cy + radius, radius, color, width);
}

/// Draws a circular arc as short segments. Screen coordinates: 0° points
/// right and angles grow clockwise. Used by the circular-arrow glyphs so the
/// ring has a visible gap for the arrow head (matching the reference design).
fn stroke_arc(
    graphics: *mut GpGraphics,
    cx: i32,
    cy: i32,
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    color: u32,
    width: f32,
) {
    let steps = ((end_deg - start_deg).abs() / 12.0).ceil().max(2.0) as usize;
    let mut prev_x = (cx as f32 + radius * start_deg.to_radians().cos()).round() as i32;
    let mut prev_y = (cy as f32 + radius * start_deg.to_radians().sin()).round() as i32;
    for step in 1..=steps {
        let angle = (start_deg + (end_deg - start_deg) * step as f32 / steps as f32).to_radians();
        let x = (cx as f32 + radius * angle.cos()).round() as i32;
        let y = (cy as f32 + radius * angle.sin()).round() as i32;
        ui::draw_line(graphics, prev_x, prev_y, x, y, color, width);
        prev_x = x;
        prev_y = y;
    }
}

/// Draws a filled-looking arrow head at `tip`, pointing along `(dir_x, dir_y)`.
fn draw_arrow_head(
    graphics: *mut GpGraphics,
    tip_x: f32,
    tip_y: f32,
    dir_x: f32,
    dir_y: f32,
    size: f32,
    color: u32,
    width: f32,
) {
    let perp_x = -dir_y;
    let perp_y = dir_x;
    let back_x = tip_x - dir_x * size;
    let back_y = tip_y - dir_y * size;
    let wing = size * 0.62;
    ui::draw_line(
        graphics,
        tip_x.round() as i32, tip_y.round() as i32,
        (back_x + perp_x * wing).round() as i32, (back_y + perp_y * wing).round() as i32,
        color, width,
    );
    ui::draw_line(
        graphics,
        tip_x.round() as i32, tip_y.round() as i32,
        (back_x - perp_x * wing).round() as i32, (back_y - perp_y * wing).round() as i32,
        color, width,
    );
}

fn draw_glyph(graphics: *mut GpGraphics, glyph: Glyph, rect: RECT, color: u32, scale: f32) {
    let stroke = (1.6 * scale).max(1.0);
    let l = rect.left;
    let t = rect.top;
    let r = rect.right;
    let b = rect.bottom;
    let w = (r - l).max(1);
    let h = (b - t).max(1);
    let cx = l + w / 2;
    let cy = t + h / 2;
    match glyph {
        Glyph::Contrast => {
            let radius = w.min(h) * 36 / 100;
            let mut saved = 0;
            unsafe {
                GdipSaveGraphics(graphics, &mut saved);
                GdipSetClipRectI(graphics, cx - radius, cy - radius, radius, radius * 2, CombineModeIntersect);
            }
            fill_circle(graphics, cx, cy, radius, color);
            unsafe { GdipRestoreGraphics(graphics, saved); }
            stroke_circle(graphics, cx, cy, radius, color, stroke);
        }
        Glyph::Monitor => {
            ui::stroke_round_rect(graphics, l + w / 10, t + h / 8, r - w / 10, b - h * 30 / 100, px(scale, 3), color, stroke);
            ui::draw_line(graphics, cx, b - h * 30 / 100, cx, b - h / 12, color, stroke);
            ui::draw_line(graphics, l + w * 28 / 100, b - h / 12, r - w * 28 / 100, b - h / 12, color, stroke);
        }
        Glyph::Clock => {
            stroke_circle(graphics, cx, cy, w * 34 / 100, color, stroke);
            ui::draw_line(graphics, cx, cy, cx, t + h * 30 / 100, color, stroke);
            ui::draw_line(graphics, cx, cy, r - w * 30 / 100, cy + h * 10 / 100, color, stroke);
        }
        Glyph::Image | Glyph::Images => {
            ui::stroke_round_rect(graphics, l + w / 10, t + h / 8, r - w / 10, b - h / 8, px(scale, 4), color, stroke);
            fill_circle(graphics, l + w * 34 / 100, t + h * 34 / 100, (w / 12).max(1), color);
            ui::draw_line(graphics, l + w * 18 / 100, b - h * 24 / 100, l + w * 44 / 100, t + h * 52 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 44 / 100, t + h * 52 / 100, l + w * 82 / 100, b - h * 24 / 100, color, stroke);
        }
        Glyph::Grid => {
            let gap = w / 10;
            let cell = (w - gap) / 2;
            for row in 0..2 {
                for col in 0..2 {
                    let left = l + col * (cell + gap);
                    let top = t + row * (cell + gap);
                    ui::stroke_round_rect(graphics, left, top, left + cell, top + cell, px(scale, 2), color, stroke);
                }
            }
        }
        Glyph::Search => {
            let radius = (w * 30 / 100).max(2);
            let cx0 = cx - w / 12;
            let cy0 = cy - h / 12;
            stroke_circle(graphics, cx0, cy0, radius, color, stroke);
            ui::draw_line(graphics, cx0 + radius * 7 / 10, cy0 + radius * 7 / 10, r - w / 8, b - h / 8, color, stroke);
        }
        Glyph::Keyboard => {
            ui::stroke_round_rect(graphics, l + w / 12, t + h / 4, r - w / 12, b - h / 4, px(scale, 4), color, stroke);
            let dot = (w / 12).max(1);
            let y = t + h * 42 / 100;
            for frac in [30, 50, 70] {
                fill_circle(graphics, l + w * frac / 100, y, dot, color);
            }
            ui::draw_line(graphics, l + w * 30 / 100, t + h * 66 / 100, l + w * 70 / 100, t + h * 66 / 100, color, stroke);
        }
        Glyph::Database => {
            ui::stroke_round_rect(graphics, l + w / 6, t + h / 10, r - w / 6, b - h / 10, px(scale, 5), color, stroke);
            ui::draw_line(graphics, l + w / 6, t + h * 38 / 100, r - w / 6, t + h * 38 / 100, color, stroke);
            ui::draw_line(graphics, l + w / 6, t + h * 62 / 100, r - w / 6, t + h * 62 / 100, color, stroke);
        }
        Glyph::Sliders => {
            for (row, frac) in [(28, 36), (50, 66), (72, 44)] {
                let y = t + h * row / 100;
                ui::draw_line(graphics, l + w / 8, y, r - w / 8, y, color, stroke);
                fill_circle(graphics, l + w * frac / 100, y, (w / 10).max(2), color);
            }
        }
        Glyph::Scan => {
            let len = w * 26 / 100;
            let m = w / 8;
            let left = l + m;
            let right = r - m;
            let top = t + m;
            let bottom = b - m;
            ui::draw_line(graphics, left, top, left + len, top, color, stroke);
            ui::draw_line(graphics, left, top, left, top + len, color, stroke);
            ui::draw_line(graphics, right - len, top, right, top, color, stroke);
            ui::draw_line(graphics, right, top, right, top + len, color, stroke);
            ui::draw_line(graphics, left, bottom, left + len, bottom, color, stroke);
            ui::draw_line(graphics, left, bottom - len, left, bottom, color, stroke);
            ui::draw_line(graphics, right - len, bottom, right, bottom, color, stroke);
            ui::draw_line(graphics, right, bottom - len, right, bottom, color, stroke);
        }
        Glyph::Plus => {
            ui::draw_line(graphics, cx, t + h / 5, cx, b - h / 5, color, stroke);
            ui::draw_line(graphics, l + w / 5, cy, r - w / 5, cy, color, stroke);
        }
        Glyph::Shapes => {
            let radius = (w * 22 / 100).max(2);
            stroke_circle(graphics, l + w * 34 / 100, t + h * 34 / 100, radius, color, stroke);
            ui::stroke_round_rect(graphics, l + w * 46 / 100, t + h * 46 / 100, r - w / 10, b - h / 10, px(scale, 3), color, stroke);
        }
        Glyph::Refresh => {
            // Clockwise circular arrow: ring with a gap at the top, arrow head
            // on the upper-right pointing down-right along the circle.
            let radius = w as f32 * 32.0 / 100.0;
            stroke_arc(graphics, cx, cy, radius, 290.0, 590.0, color, stroke);
            let tip = 290.0f32.to_radians();
            draw_arrow_head(
                graphics,
                cx as f32 + radius * tip.cos(),
                cy as f32 + radius * tip.sin(),
                -tip.sin(),
                tip.cos(),
                w as f32 * 20.0 / 100.0,
                color,
                stroke,
            );
        }
        Glyph::MousePointer => {
            ui::draw_line(graphics, l + w * 28 / 100, t + h * 10 / 100, l + w * 70 / 100, t + h * 58 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 70 / 100, t + h * 58 / 100, l + w * 46 / 100, t + h * 62 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 46 / 100, t + h * 62 / 100, l + w * 56 / 100, b - h * 10 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 56 / 100, b - h * 10 / 100, l + w * 42 / 100, b - h * 14 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 42 / 100, b - h * 14 / 100, l + w * 32 / 100, t + h * 44 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 32 / 100, t + h * 44 / 100, l + w * 28 / 100, t + h * 10 / 100, color, stroke);
        }
        Glyph::HardDrive => {
            ui::stroke_round_rect(graphics, l + w / 12, t + h / 4, r - w / 12, b - h / 4, px(scale, 4), color, stroke);
            fill_circle(graphics, r - w * 28 / 100, cy, (w / 14).max(1), color);
            ui::draw_line(graphics, l + w * 24 / 100, cy, l + w * 58 / 100, cy, color, stroke);
        }
        Glyph::Archive => {
            ui::stroke_round_rect(graphics, l + w / 10, t + h * 22 / 100, r - w / 10, b - h / 10, px(scale, 3), color, stroke);
            ui::draw_line(graphics, l + w / 12, t + h * 42 / 100, r - w / 12, t + h * 42 / 100, color, stroke);
            ui::draw_line(graphics, cx - w / 8, t + h * 58 / 100, cx + w / 8, t + h * 58 / 100, color, stroke);
        }
        Glyph::AlertTriangle => {
            ui::draw_line(graphics, cx, t + h * 12 / 100, l + w * 10 / 100, b - h * 14 / 100, color, stroke);
            ui::draw_line(graphics, cx, t + h * 12 / 100, r - w * 10 / 100, b - h * 14 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 10 / 100, b - h * 14 / 100, r - w * 10 / 100, b - h * 14 / 100, color, stroke);
            ui::draw_line(graphics, cx, t + h * 38 / 100, cx, t + h * 60 / 100, color, stroke);
            fill_circle(graphics, cx, t + h * 74 / 100, (w / 16).max(1), color);
        }
        Glyph::Lock => {
            ui::stroke_round_rect(graphics, l + w * 18 / 100, t + h * 44 / 100, r - w * 18 / 100, b - h * 12 / 100, px(scale, 3), color, stroke);
            ui::draw_line(graphics, l + w * 32 / 100, t + h * 44 / 100, l + w * 32 / 100, t + h * 30 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 32 / 100, t + h * 30 / 100, cx, t + h * 18 / 100, color, stroke);
            ui::draw_line(graphics, cx, t + h * 18 / 100, r - w * 32 / 100, t + h * 30 / 100, color, stroke);
            ui::draw_line(graphics, r - w * 32 / 100, t + h * 30 / 100, r - w * 32 / 100, t + h * 44 / 100, color, stroke);
        }
        Glyph::FileJson => {
            ui::stroke_round_rect(graphics, l + w * 20 / 100, t + h * 10 / 100, r - w * 20 / 100, b - h * 10 / 100, px(scale, 3), color, stroke);
            for frac in [36, 52, 68] {
                ui::draw_line(graphics, l + w * 34 / 100, t + h * frac / 100, r - w * 34 / 100, t + h * frac / 100, color, stroke);
            }
        }
        Glyph::Check => {
            ui::draw_line(graphics, l + w * 18 / 100, cy, l + w * 42 / 100, b - h * 24 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 42 / 100, b - h * 24 / 100, r - w * 16 / 100, t + h * 26 / 100, color, stroke);
        }
        Glyph::X => {
            ui::draw_line(graphics, l + w * 22 / 100, t + h * 22 / 100, r - w * 22 / 100, b - h * 22 / 100, color, stroke);
            ui::draw_line(graphics, r - w * 22 / 100, t + h * 22 / 100, l + w * 22 / 100, b - h * 22 / 100, color, stroke);
        }
        Glyph::RotateCcw => {
            // Counter-clockwise circular arrow (the "恢复默认" icon): ring
            // with a gap at the top, arrow head on the upper-left pointing
            // down-left along the circle.
            let radius = w as f32 * 32.0 / 100.0;
            stroke_arc(graphics, cx, cy, radius, 250.0, 550.0, color, stroke);
            let tip = 250.0f32.to_radians();
            draw_arrow_head(
                graphics,
                cx as f32 + radius * tip.cos(),
                cy as f32 + radius * tip.sin(),
                tip.sin(),
                -tip.cos(),
                w as f32 * 20.0 / 100.0,
                color,
                stroke,
            );
        }
        Glyph::Upload => {
            ui::draw_line(graphics, cx, b - h * 22 / 100, cx, t + h * 20 / 100, color, stroke);
            ui::draw_line(graphics, cx, t + h * 20 / 100, cx - w * 18 / 100, t + h * 38 / 100, color, stroke);
            ui::draw_line(graphics, cx, t + h * 20 / 100, cx + w * 18 / 100, t + h * 38 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 20 / 100, b - h * 18 / 100, l + w * 20 / 100, b - h * 10 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 20 / 100, b - h * 10 / 100, r - w * 20 / 100, b - h * 10 / 100, color, stroke);
            ui::draw_line(graphics, r - w * 20 / 100, b - h * 18 / 100, r - w * 20 / 100, b - h * 10 / 100, color, stroke);
        }
        Glyph::Download => {
            ui::draw_line(graphics, cx, t + h * 18 / 100, cx, b - h * 28 / 100, color, stroke);
            ui::draw_line(graphics, cx, b - h * 28 / 100, cx - w * 18 / 100, b - h * 46 / 100, color, stroke);
            ui::draw_line(graphics, cx, b - h * 28 / 100, cx + w * 18 / 100, b - h * 46 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 20 / 100, b - h * 18 / 100, l + w * 20 / 100, b - h * 10 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 20 / 100, b - h * 10 / 100, r - w * 20 / 100, b - h * 10 / 100, color, stroke);
            ui::draw_line(graphics, r - w * 20 / 100, b - h * 18 / 100, r - w * 20 / 100, b - h * 10 / 100, color, stroke);
        }
        Glyph::Folder => {
            ui::draw_line(graphics, l + w * 14 / 100, t + h * 26 / 100, r - w * 14 / 100, t + h * 26 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 14 / 100, t + h * 26 / 100, l + w * 14 / 100, b - h * 20 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 14 / 100, b - h * 20 / 100, r - w * 14 / 100, b - h * 20 / 100, color, stroke);
            ui::draw_line(graphics, r - w * 14 / 100, t + h * 26 / 100, r - w * 14 / 100, b - h * 20 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 14 / 100, t + h * 26 / 100, l + w * 30 / 100, t + h * 18 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 30 / 100, t + h * 18 / 100, l + w * 48 / 100, t + h * 18 / 100, color, stroke);
        }
        Glyph::Trash => {
            ui::draw_line(graphics, l + w * 18 / 100, t + h * 26 / 100, r - w * 18 / 100, t + h * 26 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 38 / 100, t + h * 16 / 100, r - w * 38 / 100, t + h * 16 / 100, color, stroke);
            ui::stroke_round_rect(graphics, l + w * 24 / 100, t + h * 26 / 100, r - w * 24 / 100, b - h * 12 / 100, px(scale, 2), color, stroke);
            ui::draw_line(graphics, cx - w * 8 / 100, t + h * 40 / 100, cx - w * 8 / 100, b - h * 24 / 100, color, stroke);
            ui::draw_line(graphics, cx + w * 8 / 100, t + h * 40 / 100, cx + w * 8 / 100, b - h * 24 / 100, color, stroke);
        }
        Glyph::ArrowUp => {
            ui::draw_line(graphics, l + w * 22 / 100, b - h * 38 / 100, cx, t + h * 28 / 100, color, stroke);
            ui::draw_line(graphics, cx, t + h * 28 / 100, r - w * 22 / 100, b - h * 38 / 100, color, stroke);
        }
        Glyph::ArrowDown => {
            ui::draw_line(graphics, l + w * 22 / 100, t + h * 38 / 100, cx, b - h * 28 / 100, color, stroke);
            ui::draw_line(graphics, cx, b - h * 28 / 100, r - w * 22 / 100, t + h * 38 / 100, color, stroke);
        }
        Glyph::Sparkles => {
            ui::draw_line(graphics, l + w * 34 / 100, t + h * 18 / 100, l + w * 34 / 100, t + h * 62 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 12 / 100, t + h * 40 / 100, l + w * 56 / 100, t + h * 40 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 68 / 100, t + h * 52 / 100, l + w * 68 / 100, b - h * 18 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 46 / 100, t + h * 72 / 100, r - w * 10 / 100, t + h * 72 / 100, color, stroke);
        }
        Glyph::Eraser => {
            ui::draw_line(graphics, l + w * 16 / 100, b - h * 28 / 100, l + w * 56 / 100, t + h * 22 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 56 / 100, t + h * 22 / 100, r - w * 14 / 100, b - h * 44 / 100, color, stroke);
            ui::draw_line(graphics, r - w * 14 / 100, b - h * 44 / 100, l + w * 44 / 100, b - h * 22 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 44 / 100, b - h * 22 / 100, l + w * 16 / 100, b - h * 28 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 30 / 100, b - h * 22 / 100, l + w * 72 / 100, b - h * 22 / 100, color, stroke);
        }
        Glyph::Info => {
            stroke_circle(graphics, cx, cy, w * 36 / 100, color, stroke);
            fill_circle(graphics, cx, t + h * 30 / 100, (w / 16).max(1), color);
            ui::draw_line(graphics, cx, t + h * 44 / 100, cx, b - h * 28 / 100, color, stroke);
        }
        Glyph::Pencil => {
            ui::draw_line(graphics, l + w * 22 / 100, b - h * 22 / 100, r - w * 22 / 100, t + h * 22 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 22 / 100, b - h * 22 / 100, l + w * 38 / 100, b - h * 24 / 100, color, stroke);
            ui::draw_line(graphics, r - w * 22 / 100, t + h * 22 / 100, r - w * 16 / 100, t + h * 38 / 100, color, stroke);
            ui::draw_line(graphics, l + w * 18 / 100, b - h * 18 / 100, l + w * 34 / 100, b - h * 26 / 100, color, stroke);
        }
        Glyph::Grip => {
            let dot = (w / 12).max(1);
            for row in [30, 50, 70] {
                for col in [38, 62] {
                    fill_circle(graphics, l + w * col / 100, t + h * row / 100, dot, color);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_button(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    label: &str,
    style: ButtonStyle,
    glyph: Option<Glyph>,
    small: bool,
    hovered: bool,
    pressed: bool,
    disabled: bool,
) {
    let radius = px(scale, if small { 7 } else { 9 });
    let (fill, border, color) = if disabled {
        (palette.field_bg, palette.line, palette.muted)
    } else {
        match style {
            ButtonStyle::Primary => {
                if hovered {
                    (palette.accent_solid_hover, palette.accent_solid_hover, palette.on_accent)
                } else {
                    (palette.accent_solid, palette.accent_solid, palette.on_accent)
                }
            }
            ButtonStyle::Danger => {
                if hovered {
                    (palette.red_wash, palette.red, palette.red)
                } else {
                    (palette.surface, palette.red_line, palette.red)
                }
            }
            ButtonStyle::Secondary => {
                if hovered {
                    (palette.hover_bg, palette.line_strong, palette.ink)
                } else {
                    (palette.surface, palette.line, palette.ink)
                }
            }
        }
    };
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, fill);
    if pressed && !disabled {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, 0x1800_0000);
    }
    ui::stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, border, 1.0);
    let font = px(scale, if small { 11 } else { 12 }).max(9);
    let bold = style == ButtonStyle::Primary && !disabled;
    let press_offset = if pressed && !disabled { px(scale, 1) } else { 0 };
    if let Some(glyph) = glyph {
        let glyph_size = px(scale, if small { 13 } else { 14 }).max(10);
        let text_w = estimate_text_width(label, font);
        let gap = px(scale, 5);
        let total = glyph_size + gap + text_w;
        let start = rect.left + ((rect.right - rect.left) - total).max(0) / 2;
        let gtop = (rect.top + rect.bottom) / 2 - glyph_size / 2 + press_offset;
        draw_glyph(
            graphics,
            glyph,
            RECT { left: start, top: gtop, right: start + glyph_size, bottom: gtop + glyph_size },
            color,
            scale,
        );
        text(
            graphics, face, font, bold, label,
            RECT { left: start + glyph_size + gap, top: rect.top + press_offset, right: rect.right - px(scale, 4), bottom: rect.bottom + press_offset },
            color, StringAlignmentNear, StringAlignmentCenter, true,
        );
    } else {
        text(
            graphics, face, font, bold, label,
            RECT { left: rect.left + px(scale, 5), top: rect.top + press_offset, right: rect.right - px(scale, 5), bottom: rect.bottom + press_offset },
            color, StringAlignmentCenter, StringAlignmentCenter, true,
        );
    }
}

fn draw_link(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    label: &str,
    glyph: Option<Glyph>,
    hovered: bool,
) {
    let color = if hovered { palette.accent_dark } else { palette.accent };
    let font = px(scale, 11).max(9);
    let text_w = estimate_text_width(label, font);
    if let Some(glyph) = glyph {
        let glyph_size = px(scale, 13).max(10);
        let gap = px(scale, 4);
        let total = glyph_size + gap + text_w;
        let start = rect.right - total;
        let gtop = (rect.top + rect.bottom) / 2 - glyph_size / 2;
        draw_glyph(
            graphics,
            glyph,
            RECT { left: start, top: gtop, right: start + glyph_size, bottom: gtop + glyph_size },
            color,
            scale,
        );
        text(
            graphics, face, font, true, label,
            RECT { left: start + glyph_size + gap, top: rect.top, right: rect.right, bottom: rect.bottom },
            color, StringAlignmentNear, StringAlignmentCenter, true,
        );
    } else {
        text(
            graphics, face, font, true, label,
            RECT { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
            color, StringAlignmentFar, StringAlignmentCenter, true,
        );
    }
}

fn draw_pill(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    value: &str,
    tone: PillTone,
    dot: bool,
) {
    let (fill, color) = match tone {
        PillTone::Neutral => (palette.segment_bg, palette.secondary),
        PillTone::Green => (palette.green_wash, palette.green),
        PillTone::Accent => (palette.accent_wash, palette.accent),
    };
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 5), fill);
    let font = px(scale, 10).max(8);
    let mut text_left = rect.left + px(scale, 7);
    if dot {
        let cy = (rect.top + rect.bottom) / 2;
        fill_circle(graphics, rect.left + px(scale, 9), cy, px(scale, 3).max(1), color);
        text_left = rect.left + px(scale, 16);
    }
    text(
        graphics, face, font, false, value,
        RECT { left: text_left, top: rect.top, right: rect.right - px(scale, 5), bottom: rect.bottom },
        color, StringAlignmentCenter, StringAlignmentCenter, true,
    );
}

fn draw_toggle(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    scale: f32,
    rect: RECT,
    on: bool,
    hovered: bool,
    pressed: bool,
) {
    let track_w = px(scale, 46).min((rect.right - rect.left).max(1));
    let track_h = px(scale, 26).min((rect.bottom - rect.top).max(1));
    let cx = (rect.left + rect.right) / 2;
    let cy = (rect.top + rect.bottom) / 2;
    let track = RECT {
        left: cx - track_w / 2,
        top: cy - track_h / 2,
        right: cx - track_w / 2 + track_w,
        bottom: cy - track_h / 2 + track_h,
    };
    let radius = (track_h / 2).max(1);
    ui::fill_round_rect(
        graphics, track.left, track.top, track.right, track.bottom, radius,
        if on { palette.green } else { palette.segment_bg },
    );
    if pressed {
        ui::fill_round_rect(graphics, track.left, track.top, track.right, track.bottom, radius, 0x1800_0000);
    }
    if !on {
        ui::stroke_round_rect(
            graphics, track.left, track.top, track.right, track.bottom, radius, palette.line, 1.0,
        );
    }
    if hovered {
        ui::stroke_round_rect(
            graphics, track.left - px(scale, 2), track.top - px(scale, 2),
            track.right + px(scale, 2), track.bottom + px(scale, 2), radius + px(scale, 2),
            palette.accent, scale.max(1.0),
        );
    }
    let knob = px(scale, 10).max(2).min(radius - px(scale, 2)).max(2);
    let knob_cx = if on { track.right - track_h / 2 } else { track.left + track_h / 2 };
    fill_circle(graphics, knob_cx, cy + if pressed { px(scale, 1) } else { 0 }, knob, 0xFFFF_FFFF);
}

fn paint_card(graphics: *mut GpGraphics, palette: &SettingsPalette, rect: RECT, scale: f32, danger: bool) {
    let radius = px(scale, 12);
    let shadow = RECT { left: rect.left, top: rect.top + px(scale, 2), right: rect.right, bottom: rect.bottom + px(scale, 2) };
    ui::fill_round_rect(graphics, shadow.left, shadow.top, shadow.right, shadow.bottom, radius, palette.shadow);
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.surface);
    ui::stroke_round_rect(
        graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
        if danger { palette.red_line } else { palette.line }, 1.0,
    );
}

fn ensure_thumb(state: &mut SettingsState, reference: &str) {
    if state.thumbs.contains_key(reference) {
        return;
    }
    let reference_path = Path::new(reference);
    let path = if reference_path.is_absolute() {
        reference_path.to_path_buf()
    } else {
        state.assets_dir.join(reference_path)
    };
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
    dragging: bool,
) {
    let SettingsState { draft, icons, assets_dir, .. } = state;
    let Some(engine) = draft.engines.get(index) else {
        return;
    };
    let engine_name = engine.name.as_str();
    let engine_icon = engine.icon.as_deref();
    let alias = engine.alias_tokens().first().copied().unwrap_or("—").to_string();
    let radius = px(scale, 10);
    if dragging {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.accent_wash);
        ui::stroke_round_rect(
            graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
            palette.accent, (1.5 * scale).max(1.0),
        );
    } else if selected {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.accent_wash);
    } else if hovered {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.hover_bg);
    }
    let grip_size = px(scale, 12);
    let grip_rect = RECT {
        left: rect.left + px(scale, 6),
        top: (rect.top + rect.bottom) / 2 - grip_size / 2,
        right: rect.left + px(scale, 6) + grip_size,
        bottom: (rect.top + rect.bottom) / 2 + grip_size / 2,
    };
    draw_glyph(graphics, Glyph::Grip, grip_rect, palette.line_strong, scale);
    let size = px(scale, 28);
    let top = rect.top + ((rect.bottom - rect.top) - size) / 2;
    let tile = RECT {
        left: rect.left + px(scale, 22),
        top,
        right: rect.left + px(scale, 22) + size,
        bottom: top + size,
    };
    draw_icon_or_placeholder(
        graphics, icons, assets_dir.as_path(), face, engine_icon, engine_name, tile, px(scale, 7),
    );
    let dot_r = px(scale, 3).max(2);
    let dot_cx = rect.right - px(scale, 12);
    let cy = (rect.top + rect.bottom) / 2;
    fill_circle(graphics, dot_cx, cy, dot_r, if enabled { palette.green } else { palette.line_strong });
    let tag_w = px(scale, 46);
    let tag_h = px(scale, 20);
    let tag = RECT {
        left: dot_cx - dot_r - px(scale, 8) - tag_w,
        top: cy - tag_h / 2,
        right: dot_cx - dot_r - px(scale, 8),
        bottom: cy + tag_h / 2,
    };
    ui::fill_round_rect(graphics, tag.left, tag.top, tag.right, tag.bottom, px(scale, 5), palette.surface);
    ui::stroke_round_rect(graphics, tag.left, tag.top, tag.right, tag.bottom, px(scale, 5), palette.line, 1.0);
    text(
        graphics, face, px(scale, 10).max(8), false, &alias,
        RECT { left: tag.left + px(scale, 2), top: tag.top, right: tag.right - px(scale, 2), bottom: tag.bottom },
        palette.secondary, StringAlignmentCenter, StringAlignmentCenter, true,
    );
    let name_color = if !enabled {
        palette.muted
    } else if selected {
        palette.accent_dark
    } else {
        palette.ink
    };
    text(
        graphics, face, px(scale, 12), selected, engine_name,
        RECT { left: tile.right + px(scale, 10), top: rect.top, right: tag.left - px(scale, 6), bottom: rect.bottom },
        name_color, StringAlignmentNear, StringAlignmentCenter, true,
    );
}

fn paint_editor_header(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    control: RECT,
    icon: Option<&str>,
    name: &str,
    enabled: bool,
) {
    let hover = state.hover;
    let size = px(scale, 42);
    let top = rect.top + ((rect.bottom - rect.top) - size) / 2;
    let tile = RECT { left: rect.left, top, right: rect.left + size, bottom: top + size };
    let SettingsState { icons, assets_dir, .. } = state;
    draw_icon_or_placeholder(
        graphics, icons, assets_dir.as_path(), face, icon, name, tile, px(scale, 11),
    );
    let text_left = tile.right + px(scale, 12);
    text(
        graphics, face, px(scale, 16), true, name,
        RECT { left: text_left, top: rect.top + px(scale, 4), right: control.left - px(scale, 8), bottom: rect.top + px(scale, 28) },
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );
    let status = if enabled { "已启用 · 显示在搜索面板" } else { "已停用 · 不会出现在搜索面板" };
    text(
        graphics, face, px(scale, 10), false, status,
        RECT { left: text_left, top: rect.top + px(scale, 26), right: control.left - px(scale, 8), bottom: rect.bottom - px(scale, 2) },
        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
    );
    draw_toggle(
        graphics, palette, scale, control, enabled,
        hover == Some(Target::Button(ButtonId::ToggleEngineEnabled)),
        state.pressed == Some(Target::Button(ButtonId::ToggleEngineEnabled))
            && hover == Some(Target::Button(ButtonId::ToggleEngineEnabled)),
    );
}

fn paint_icon_picker(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    icon: Option<&str>,
    busy: bool,
) {
    let (tile, buttons) = layout::icon_picker_rects(rect, scale);
    let selected = state.selected_engine;
    let hover = state.hover;
    let SettingsState { draft, icons, assets_dir, .. } = state;
    let preview_name = selected
        .and_then(|index| draft.engines.get(index))
        .map(|engine| engine.name.as_str())
        .unwrap_or("");
    draw_icon_or_placeholder(
        graphics, icons, assets_dir.as_path(), face, icon, preview_name, tile, px(scale, 9),
    );
    let labels = [if busy { "获取中…" } else { "自动获取" }, "选择文件", "清除"];
    let glyphs = [Some(Glyph::Sparkles), Some(Glyph::Upload), Some(Glyph::Eraser)];
    let targets = [ButtonId::FetchIcon, ButtonId::PickIcon, ButtonId::ClearIcon];
    for (index, button) in buttons.iter().enumerate() {
        let target = Target::Button(targets[index]);
        let disabled = busy && index == 0;
        draw_button(
            graphics, palette, face, scale, *button, labels[index],
            ButtonStyle::Secondary, glyphs[index], true,
            hover == Some(target) && !disabled,
            state.pressed == Some(target) && hover == Some(target) && !disabled,
            disabled,
        );
    }
}

fn paint_button_row(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    buttons: &[layout::PlacedButton],
    hover: Option<Target>,
    pressed: Option<Target>,
) {
    for button in buttons {
        let hovered = hover == Some(button.spec.target) && !button.spec.disabled;
        draw_button(
            graphics, palette, face, scale, button.rect, &button.spec.label,
            button.spec.style, button.spec.glyph, true, hovered,
            pressed == Some(button.spec.target) && hovered, button.spec.disabled,
        );
    }
}

fn paint_field(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    widget: &Widget,
    id: crate::settings::model::FieldId,
    glyph: Option<Glyph>,
    focused: bool,
) {
    let rect = widget.rect;
    let control = widget.control;
    if !widget.label.is_empty() {
        text(
            graphics, face, px(scale, 12), true, &widget.label,
            RECT { left: rect.left, top: rect.top, right: rect.right, bottom: rect.top + px(scale, 19) },
            palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
        );
    }
    let radius = px(scale, 9);
    ui::fill_round_rect(graphics, control.left, control.top, control.right, control.bottom, radius, palette.surface);
    ui::stroke_round_rect(
        graphics, control.left, control.top, control.right, control.bottom, radius,
        if focused { palette.accent } else { palette.line },
        if focused { (1.5 * scale).max(1.0) } else { 1.0 },
    );
    if let Some(glyph) = glyph {
        let size = px(scale, 15);
        let cy = (control.top + control.bottom) / 2;
        let gx = control.left + px(scale, 10);
        draw_glyph(
            graphics, glyph,
            RECT { left: gx, top: cy - size / 2, right: gx + size, bottom: cy + size / 2 },
            palette.muted, scale,
        );
    }
    let _ = id;
}

fn paint_slider(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    mono: &[u16],
    scale: f32,
    widget: &Widget,
    value: i32,
    min: i32,
    max: i32,
    display: &str,
    active: bool,
    hovered: bool,
) {
    let rect = widget.rect;
    let control = widget.control;
    let label_w = control.left - rect.left;
    text(
        graphics, face, px(scale, 12), false, &widget.label,
        RECT { left: rect.left, top: rect.top, right: rect.left + label_w - px(scale, 6), bottom: rect.bottom },
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );
    let track = layout::slider_track(control, scale);
    let mid = (track.top + track.bottom) / 2;
    let fraction = if max > min {
        ((value - min) as f32 / (max - min) as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let x = track.left + ((track.right - track.left) as f32 * fraction).round() as i32;
    let thickness = px(scale, 5).max(2);
    ui::fill_round_rect(
        graphics, track.left, mid - thickness / 2, track.right, mid + thickness / 2,
        thickness / 2, palette.segment_bg,
    );
    if x > track.left {
        ui::fill_round_rect(
            graphics, track.left, mid - thickness / 2, x, mid + thickness / 2,
            thickness / 2, palette.accent,
        );
    }
    let knob = px(scale, 7).max(3);
    if active || hovered {
        fill_circle(graphics, x, mid, knob + px(scale, 4), palette.accent_wash);
    }
    fill_circle(graphics, x, mid, knob, palette.surface);
    stroke_circle(graphics, x, mid, knob, palette.accent, (2.0 * scale).max(1.5));
    let value_rect = layout::slider_value_rect(track, scale);
    ui::fill_round_rect(
        graphics, value_rect.left, value_rect.top, value_rect.right, value_rect.bottom,
        px(scale, 7), palette.field_bg,
    );
    ui::stroke_round_rect(
        graphics, value_rect.left, value_rect.top, value_rect.right, value_rect.bottom,
        px(scale, 7), palette.line, 1.0,
    );
    text(
        graphics, mono, px(scale, 11).max(9), false, display,
        RECT { left: value_rect.left + px(scale, 2), top: value_rect.top, right: value_rect.right - px(scale, 2), bottom: value_rect.bottom },
        palette.ink, StringAlignmentCenter, StringAlignmentCenter, false,
    );
}

fn paint_segment(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    widget: &Widget,
    segment: layout::SegmentId,
    options: &'static [&'static str],
    selected: usize,
    hover: Option<Target>,
    pressed: Option<Target>,
) {
    let rect = widget.rect;
    let control = widget.control;
    if !widget.label.is_empty() {
        text(
            graphics, face, px(scale, 12), false, &widget.label,
            RECT { left: rect.left, top: rect.top, right: control.left - px(scale, 8), bottom: rect.bottom },
            palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
        );
    }
    ui::fill_round_rect(
        graphics, control.left, control.top, control.right, control.bottom,
        px(scale, 9), palette.segment_bg,
    );
    let option_rects = layout::segment_option_rects(control, scale, options.len());
    for (index, option) in options.iter().enumerate() {
        let option_rect = option_rects[index];
        let active = index == selected;
        if active {
            ui::fill_round_rect(
                graphics, option_rect.left, option_rect.top, option_rect.right, option_rect.bottom,
                px(scale, 7), palette.segment_active,
            );
            ui::stroke_round_rect(
                graphics, option_rect.left, option_rect.top, option_rect.right, option_rect.bottom,
                px(scale, 7), palette.line, 1.0,
            );
        }
        let hovered = hover == Some(Target::Segment(segment, index));
        if pressed == Some(Target::Segment(segment, index)) && hovered {
            ui::fill_round_rect(
                graphics, option_rect.left, option_rect.top, option_rect.right, option_rect.bottom,
                px(scale, 7), 0x1800_0000,
            );
        }
        let color = if active {
            palette.ink
        } else if hovered {
            palette.ink
        } else {
            palette.secondary
        };
        text(
            graphics, face, px(scale, 11).max(9), active, *option,
            RECT {
                left: option_rect.left + px(scale, 2),
                top: option_rect.top,
                right: option_rect.right - px(scale, 2),
                bottom: option_rect.bottom,
            },
            color, StringAlignmentCenter, StringAlignmentCenter, true,
        );
    }
}

fn paint_between(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    widget: &Widget,
    title: &str,
    desc: &str,
    control: &BetweenControl,
    hover: Option<Target>,
    pressed: Option<Target>,
) {
    let rect = widget.rect;
    let control_rect = widget.control;
    let text_right = control_rect.left - px(scale, 12);
    let title_rect = if desc.is_empty() {
        RECT { left: rect.left, top: rect.top, right: text_right, bottom: rect.bottom }
    } else {
        RECT { left: rect.left, top: rect.top + px(scale, 5), right: text_right, bottom: rect.top + px(scale, 27) }
    };
    text(
        graphics, face, px(scale, 13), true, title,
        title_rect,
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );
    text(
        graphics, face, px(scale, 11), false, desc,
        RECT { left: rect.left, top: rect.top + px(scale, 25), right: text_right, bottom: rect.bottom - px(scale, 3) },
        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
    );
    match control {
        BetweenControl::Toggle { target, on } => {
            let hovered = hover == Some(*target);
            draw_toggle(
                graphics, palette, scale, control_rect, *on, hovered,
                pressed == Some(*target) && hovered,
            );
        }
        BetweenControl::Button { target, label, style, glyph } => {
            draw_button(
                graphics, palette, face, scale, control_rect, label, *style, *glyph, false,
                hover == Some(*target), pressed == Some(*target) && hover == Some(*target), false,
            );
        }
    }
}

fn paint_key_stage(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    label: &str,
    capturing: bool,
) {
    let radius = px(scale, 12);
    ui::fill_round_rect(
        graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
        if capturing { palette.accent_wash } else { palette.field_bg },
    );
    ui::stroke_round_rect(
        graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
        if capturing { palette.accent } else { palette.line },
        if capturing { (1.5 * scale).max(1.0) } else { 1.0 },
    );
    let cy = (rect.top + rect.bottom) / 2;
    if capturing {
        text(
            graphics, face, px(scale, 15), true, "请按下新的组合键…", rect,
            palette.accent, StringAlignmentCenter, StringAlignmentCenter, true,
        );
        return;
    }
    let tokens: Vec<String> = label.split(" + ").map(|token| token.to_string()).collect();
    let font = px(scale, 17).max(11);
    let key_h = px(scale, 46);
    let gap = px(scale, 8);
    let plus_w = px(scale, 14);
    let widths: Vec<i32> = tokens
        .iter()
        .map(|token| (estimate_text_width(token, font) + px(scale, 26)).max(px(scale, 46)))
        .collect();
    let total_w: i32 = widths.iter().sum::<i32>()
        + (tokens.len().saturating_sub(1) as i32) * (plus_w + gap * 2);
    let mut x = (rect.left + rect.right) / 2 - total_w / 2;
    for (index, token) in tokens.iter().enumerate() {
        let w = widths[index];
        let kbd = RECT { left: x, top: cy - key_h / 2, right: x + w, bottom: cy + key_h / 2 };
        ui::fill_round_rect(graphics, kbd.left, kbd.top, kbd.right, kbd.bottom, px(scale, 10), palette.surface);
        ui::stroke_round_rect(graphics, kbd.left, kbd.top, kbd.right, kbd.bottom, px(scale, 10), palette.line_strong, 1.0);
        ui::draw_line(
            graphics, kbd.left + px(scale, 9), kbd.bottom - px(scale, 2),
            kbd.right - px(scale, 9), kbd.bottom - px(scale, 2), palette.line, (2.0 * scale).max(1.0),
        );
        text(
            graphics, face, font, true, token,
            RECT { left: kbd.left + px(scale, 4), top: kbd.top, right: kbd.right - px(scale, 4), bottom: kbd.bottom - px(scale, 2) },
            palette.ink, StringAlignmentCenter, StringAlignmentCenter, false,
        );
        x += w;
        if index + 1 < tokens.len() {
            text(
                graphics, face, px(scale, 15), false, "+",
                RECT { left: x + gap, top: rect.top, right: x + gap + plus_w, bottom: rect.bottom },
                palette.muted, StringAlignmentCenter, StringAlignmentCenter, false,
            );
            x += plus_w + gap * 2;
        }
    }
}

fn paint_icon_showcase(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
) {
    let radius = px(scale, 12);
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.accent_wash);
    ui::stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.line, 1.0);
    let samples: Vec<(Option<String>, String)> = state
        .draft
        .engines
        .iter()
        .filter(|engine| engine.enabled)
        .take(6)
        .map(|engine| (engine.icon.clone(), engine.name.clone()))
        .collect();
    if samples.is_empty() {
        text(
            graphics, face, px(scale, 12), false, "暂无启用的搜索引擎", rect,
            palette.muted, StringAlignmentCenter, StringAlignmentCenter, true,
        );
        return;
    }
    let icon_size = ((state.draft.icon.size as f32) * scale).round().clamp(px(scale, 20) as f32, px(scale, 56) as f32) as i32;
    let icon_radius = ((state.draft.icon.radius as f32) * scale).round() as i32;
    let slot_w = ((rect.right - rect.left) / 6).max(1);
    let icon_cy = rect.top + px(scale, 56);
    let SettingsState { icons, assets_dir, .. } = state;
    for (slot, (icon, name)) in samples.iter().enumerate() {
        let center_x = rect.left + slot_w * slot as i32 + slot_w / 2;
        let left = center_x - icon_size / 2;
        let top = icon_cy - icon_size / 2;
        let tile = RECT { left, top, right: left + icon_size, bottom: top + icon_size };
        draw_icon_or_placeholder(
            graphics, icons, assets_dir.as_path(), face, icon.as_deref(), name, tile, icon_radius,
        );
        text(
            graphics, face, px(scale, 11).max(9), false, name,
            RECT { left: rect.left + slot_w * slot as i32 + px(scale, 4), top: rect.top + px(scale, 96), right: rect.left + slot_w * (slot as i32 + 1) - px(scale, 4), bottom: rect.top + px(scale, 118) },
            palette.secondary, StringAlignmentCenter, StringAlignmentCenter, true,
        );
    }
}

fn paint_wallpaper_grid(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    items: &[layout::WallpaperItem],
) {
    let gap_x = px(scale, 10);
    let gap_y = px(scale, 10);
    let thumb_h = px(scale, 72);
    let label_h = px(scale, 18);
    let cell_h = thumb_h + px(scale, 5) + label_h;
    let inner_w = rect.right - rect.left;
    let cell_w = ((inner_w - gap_x * 2) / 3).max(1);
    let hover = state.hover;
    let total_cells = items.len() + 1;
    for index in 0..total_cells {
        let row = index as i32 / 3;
        let col = index as i32 % 3;
        let left = rect.left + col * (cell_w + gap_x);
        let top = rect.top + row * (cell_h + gap_y);
        let cell = RECT { left, top, right: left + cell_w, bottom: top + cell_h };
        let thumb = RECT { left, top, right: left + cell_w, bottom: top + thumb_h };
        if index < items.len() {
            let item = &items[index];
            let tile_radius = px(scale, 10);
            ui::fill_round_rect(graphics, thumb.left, thumb.top, thumb.right, thumb.bottom, tile_radius, palette.stage);
            ensure_thumb(state, &item.reference);
            let inset = px(scale, 4);
            let inner = RECT {
                left: thumb.left + inset,
                top: thumb.top + inset,
                right: thumb.right - inset,
                bottom: thumb.bottom - inset,
            };
            if let Some(thumb_image) = state.thumbs.get(&item.reference) {
                let target_w = (inner.right - inner.left).max(1);
                let target_h = (inner.bottom - inner.top).max(1);
                let factor = (target_w as f32 / thumb_image.width.max(1) as f32)
                    .min(target_h as f32 / thumb_image.height.max(1) as f32);
                let draw_w = ((thumb_image.width.max(1) as f32 * factor).round() as i32).clamp(1, target_w);
                let draw_h = ((thumb_image.height.max(1) as f32 * factor).round() as i32).clamp(1, target_h);
                let draw_x = inner.left + (target_w - draw_w) / 2;
                let draw_y = inner.top + (target_h - draw_h) / 2;
                unsafe {
                    GdipDrawImageRectRectI(
                        graphics, thumb_image.image(), draw_x, draw_y, draw_w, draw_h,
                        0, 0, thumb_image.width, thumb_image.height, 2, null(), 0, null_mut(),
                    );
                }
            } else {
                let size = px(scale, 22);
                draw_glyph(
                    graphics, Glyph::Image,
                    RECT { left: (thumb.left + thumb.right) / 2 - size / 2, top: (thumb.top + thumb.bottom) / 2 - size / 2, right: (thumb.left + thumb.right) / 2 + size / 2, bottom: (thumb.top + thumb.bottom) / 2 + size / 2 },
                    palette.muted, scale,
                );
            }
            let hovered = hover == Some(Target::WallpaperThumb(index));
            if state.pressed == Some(Target::WallpaperThumb(index)) && hovered {
                ui::fill_round_rect(graphics, thumb.left, thumb.top, thumb.right, thumb.bottom, tile_radius, 0x1800_0000);
            }
            if item.selected {
                ui::stroke_round_rect(
                    graphics, thumb.left - px(scale, 2), thumb.top - px(scale, 2),
                    thumb.right + px(scale, 2), thumb.bottom + px(scale, 2), tile_radius + px(scale, 1),
                    palette.accent, (2.0 * scale).max(1.5),
                );
            } else if hovered {
                ui::stroke_round_rect(
                    graphics, thumb.left, thumb.top, thumb.right, thumb.bottom, tile_radius,
                    palette.accent, (1.5 * scale).max(1.0),
                );
            } else {
                ui::stroke_round_rect(
                    graphics, thumb.left, thumb.top, thumb.right, thumb.bottom, tile_radius,
                    palette.line, 1.0,
                );
            }
            if item.selected {
                let badge_r = px(scale, 8);
                let bcx = thumb.right - px(scale, 12);
                let bcy = thumb.bottom - px(scale, 12);
                fill_circle(graphics, bcx, bcy, badge_r, palette.accent_solid);
                let check = px(scale, 10);
                draw_glyph(
                    graphics, Glyph::Check,
                    RECT { left: bcx - check / 2, top: bcy - check / 2, right: bcx + check / 2, bottom: bcy + check / 2 },
                    0xFFFF_FFFF, scale,
                );
            }
            // Delete badge (top-right).
            let badge = px(scale, 18);
            let delete_rect = RECT {
                left: thumb.right - badge - px(scale, 3),
                top: thumb.top + px(scale, 3),
                right: thumb.right - px(scale, 3),
                bottom: thumb.top + px(scale, 3) + badge,
            };
            let delete_hover = hover == Some(Target::DeleteWallpaper(index));
            let (db_fill, db_border, db_color) = if delete_hover {
                (palette.red, palette.red, 0xFFFF_FFFF)
            } else {
                (palette.surface, palette.line, palette.secondary)
            };
            ui::fill_round_rect(
                graphics, delete_rect.left, delete_rect.top, delete_rect.right, delete_rect.bottom,
                px(scale, 6), db_fill,
            );
            if state.pressed == Some(Target::DeleteWallpaper(index)) && delete_hover {
                ui::fill_round_rect(
                    graphics, delete_rect.left, delete_rect.top, delete_rect.right, delete_rect.bottom,
                    px(scale, 6), 0x1800_0000,
                );
            }
            ui::stroke_round_rect(
                graphics, delete_rect.left, delete_rect.top, delete_rect.right, delete_rect.bottom,
                px(scale, 6), db_border, 1.0,
            );
            let x_size = px(scale, 9);
            let dcx = (delete_rect.left + delete_rect.right) / 2;
            let dcy = (delete_rect.top + delete_rect.bottom) / 2;
            draw_glyph(
                graphics, Glyph::X,
                RECT { left: dcx - x_size / 2, top: dcy - x_size / 2, right: dcx + x_size / 2, bottom: dcy + x_size / 2 },
                db_color, scale,
            );
            let file_name = Path::new(&item.reference)
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or(item.reference.as_str());
            text(
                graphics, face, px(scale, 11).max(9), item.selected, file_name,
                RECT { left: cell.left + px(scale, 2), top: thumb.bottom + px(scale, 5), right: cell.right - px(scale, 2), bottom: cell.bottom },
                if item.selected { palette.accent } else { palette.secondary },
                StringAlignmentCenter, StringAlignmentCenter, true,
            );
        } else {
            let upload_hover = hover == Some(Target::Button(ButtonId::PickWallpaper));
            let tile_radius = px(scale, 10);
            ui::fill_round_rect(
                graphics, thumb.left, thumb.top, thumb.right, thumb.bottom, tile_radius,
                if upload_hover { palette.accent_wash } else { palette.field_bg },
            );
            if state.pressed == Some(Target::Button(ButtonId::PickWallpaper)) && upload_hover {
                ui::fill_round_rect(graphics, thumb.left, thumb.top, thumb.right, thumb.bottom, tile_radius, 0x1800_0000);
            }
            ui::stroke_round_rect(
                graphics, thumb.left, thumb.top, thumb.right, thumb.bottom, tile_radius,
                if upload_hover { palette.accent } else { palette.line_strong }, 1.0,
            );
            let plus = px(scale, 22);
            let pcx = (thumb.left + thumb.right) / 2;
            let pcy = (thumb.top + thumb.bottom) / 2;
            draw_glyph(
                graphics, Glyph::Plus,
                RECT { left: pcx - plus / 2, top: pcy - plus / 2, right: pcx + plus / 2, bottom: pcy + plus / 2 },
                if upload_hover { palette.accent } else { palette.muted }, scale,
            );
            text(
                graphics, face, px(scale, 11).max(9), false, "添加图片",
                RECT { left: cell.left + px(scale, 2), top: thumb.bottom + px(scale, 5), right: cell.right - px(scale, 2), bottom: cell.bottom },
                if upload_hover { palette.accent } else { palette.secondary },
                StringAlignmentCenter, StringAlignmentCenter, true,
            );
        }
    }
}

fn paint_data_row(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    glyph: Glyph,
    title: &str,
    desc: &str,
    pill: &str,
    divider: bool,
) {
    let symbol = px(scale, 38);
    let top = rect.top + ((rect.bottom - rect.top) - symbol) / 2;
    let box_rect = RECT { left: rect.left + px(scale, 2), top, right: rect.left + px(scale, 2) + symbol, bottom: top + symbol };
    ui::fill_round_rect(graphics, box_rect.left, box_rect.top, box_rect.right, box_rect.bottom, px(scale, 10), palette.accent_wash);
    let gs = px(scale, 18);
    let gcx = (box_rect.left + box_rect.right) / 2;
    let gcy = (box_rect.top + box_rect.bottom) / 2;
    draw_glyph(
        graphics, glyph,
        RECT { left: gcx - gs / 2, top: gcy - gs / 2, right: gcx + gs / 2, bottom: gcy + gs / 2 },
        palette.accent, scale,
    );
    let font = px(scale, 11).max(9);
    let pill_w = (estimate_text_width(pill, font) + px(scale, 16)).max(px(scale, 40));
    let pill_h = px(scale, 22);
    let pill_rect = RECT {
        left: rect.right - pill_w,
        top: (rect.top + rect.bottom) / 2 - pill_h / 2,
        right: rect.right,
        bottom: (rect.top + rect.bottom) / 2 + pill_h / 2,
    };
    draw_pill(graphics, palette, face, scale, pill_rect, pill, PillTone::Neutral, false);
    let text_left = box_rect.right + px(scale, 12);
    let text_right = pill_rect.left - px(scale, 10);
    text(
        graphics, face, px(scale, 13), true, title,
        RECT { left: text_left, top: rect.top + px(scale, 12), right: text_right, bottom: rect.top + px(scale, 32) },
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );
    text(
        graphics, face, font, false, desc,
        RECT { left: text_left, top: rect.top + px(scale, 30), right: text_right, bottom: rect.bottom - px(scale, 10) },
        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
    );
    if divider {
        ui::draw_line(graphics, rect.left, rect.bottom - 1, rect.right, rect.bottom - 1, palette.line, 1.0);
    }
}

fn paint_info_box(
    graphics: *mut GpGraphics,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    lines: &[String],
    glyph: Glyph,
) {
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 10), palette.info_bg);
    let size = px(scale, 15);
    let gx = rect.left + px(scale, 12);
    let gy = rect.top + px(scale, 11);
    draw_glyph(
        graphics, glyph,
        RECT { left: gx, top: gy, right: gx + size, bottom: gy + size },
        palette.accent, scale,
    );
    let line_h = px(scale, 18);
    let mut y = rect.top + px(scale, 10);
    for line in lines {
        text(
            graphics, face, px(scale, 11).max(9), false, line,
            RECT { left: gx + size + px(scale, 8), top: y, right: rect.right - px(scale, 10), bottom: y + line_h },
            palette.info_ink, StringAlignmentNear, StringAlignmentCenter, true,
        );
        y += line_h;
    }
}

fn paint_clock_preview(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    mono: &[u16],
    scale: f32,
    rect: RECT,
) {
    let radius = px(scale, 12);
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.stage);
    let mut saved = 0;
    unsafe {
        GdipSaveGraphics(graphics, &mut saved);
        GdipSetClipRectI(
            graphics,
            rect.left,
            rect.top,
            (rect.right - rect.left).max(1),
            (rect.bottom - rect.top).max(1),
            CombineModeIntersect,
        );
    }
    let saved_text = ui::push_text_clip(rect);
    let inset = px(scale, 2).max(1);
    let inner = RECT {
        left: rect.left + inset,
        top: rect.top + inset,
        right: rect.right - inset,
        bottom: rect.bottom - inset,
    };
    let reference = state.desktop.theme.background_image.clone();
    let mut drew_wallpaper = false;
    if let Some(reference) = reference.as_deref() {
        ensure_thumb(state, reference);
        if let Some(image) = state.thumbs.get(reference) {
            let target_w = (inner.right - inner.left).max(1);
            let target_h = (inner.bottom - inner.top).max(1);
            let source_w = image.width.max(1) as f32;
            let source_h = image.height.max(1) as f32;
            let cover_scale = (target_w as f32 / source_w).max(target_h as f32 / source_h);
            let crop_w = (target_w as f32 / cover_scale)
                .round()
                .clamp(1.0, source_w) as i32;
            let crop_h = (target_h as f32 / cover_scale)
                .round()
                .clamp(1.0, source_h) as i32;
            unsafe {
                GdipDrawImageRectRectI(
                    graphics,
                    image.image(),
                    inner.left,
                    inner.top,
                    target_w,
                    target_h,
                    (image.width - crop_w) / 2,
                    (image.height - crop_h) / 2,
                    crop_w,
                    crop_h,
                    2,
                    null(),
                    0,
                    null_mut(),
                );
            }
            drew_wallpaper = true;
        }
    }
    if !drew_wallpaper {
        let dark = state.desktop.theme.mode == "dark";
        ui::fill_rect(
            graphics,
            inner.left,
            inner.top,
            inner.right,
            inner.bottom,
            if dark { 0xFF0F_172A } else { 0xFFF8_FAFB },
        );
        ui::fill_gradient(
            graphics,
            inner,
            if dark { 0x581C_8732 } else { 0x581C_871C },
            0x0000_0000,
            LinearGradientModeForwardDiagonal,
        );
    }

    let clock = &state.desktop.theme.clock;
    if clock.show {
        let time = Local::now().format("%H:%M").to_string();
        // Use a closer desktop crop so the configured clock size stays legible
        // while its top position and typography follow the current clock.
        let width_scale = (inner.right - inner.left) as f32 / (1440.0 * scale.max(0.5));
        let height_scale = (inner.bottom - inner.top).max(1) as f32
            / (clock.size_px().max(1) + 54) as f32;
        let preview_scale = width_scale.min(height_scale);
        let preview_px = |value: i32| (value as f32 * preview_scale).round() as i32;
        let clock_rect = RectF {
            X: (inner.left + preview_px(24)) as f32,
            Y: (inner.top + preview_px(36)) as f32,
            Width: (inner.right - inner.left - preview_px(48)).max(1) as f32,
            Height: 1.0,
        };
        ui::draw_clock_text(graphics, mono, clock, &time, clock_rect, preview_scale);
    } else {
        let w = px(scale, 94);
        let h = px(scale, 24);
        let center_x = (inner.left + inner.right) / 2;
        let center_y = (inner.top + inner.bottom) / 2;
        draw_pill(
            graphics,
            palette,
            face,
            scale,
            RECT {
                left: center_x - w / 2,
                top: center_y - h / 2,
                right: center_x + w / 2,
                bottom: center_y + h / 2,
            },
            "时钟已隐藏",
            PillTone::Neutral,
            false,
        );
    }
    ui::stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.line, 1.0);
    ui::pop_text_clip(saved_text);
    unsafe { GdipRestoreGraphics(graphics, saved); }
}

fn paint_widget(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    mono: &[u16],
    layout: &Layout,
    widget: &Widget,
    cache_images: bool,
) {
    let scale = layout.scale;
    let rect = widget.rect;
    let control = widget.control;
    let hover = state.hover;
    match &widget.kind {
        WidgetKind::Card { danger } => {
            paint_card(graphics, palette, rect, scale, *danger);
        }
        WidgetKind::CardHeader { glyph, title, danger } => {
            let size = px(scale, 16);
            let cy = (rect.top + rect.bottom) / 2;
            let mut text_left = rect.left;
            if let Some(glyph) = glyph {
                let gtop = cy - size / 2;
                draw_glyph(
                    graphics, *glyph,
                    RECT { left: rect.left, top: gtop, right: rect.left + size, bottom: gtop + size },
                    if *danger { palette.red } else { palette.secondary }, scale,
                );
                text_left = rect.left + size + px(scale, 8);
            }
            text(
                graphics, face, px(scale, 14), true, title,
                RECT { left: text_left, top: rect.top, right: rect.right, bottom: rect.bottom },
                palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
            );
        }
        WidgetKind::Button { target, label, style, glyph, small, disabled } => {
            let hovered = hover == Some(*target) && !*disabled;
            let pressed = state.pressed == Some(*target) && hovered;
            draw_button(graphics, palette, face, scale, rect, label, *style, *glyph, *small, hovered, pressed, *disabled);
        }
        WidgetKind::Link { target, label, glyph } => {
            draw_link(graphics, palette, face, scale, rect, label, *glyph, hover == Some(*target));
        }
        WidgetKind::Pill { text: value, tone } => {
            draw_pill(graphics, palette, face, scale, rect, value, *tone, *tone == PillTone::Green);
        }
        WidgetKind::Between { title, desc, control: between } => {
            paint_between(graphics, palette, face, scale, widget, title, desc, between, hover, state.pressed);
        }
        WidgetKind::Slider { target, value, min, max, display } => {
            let active = state.drag.as_ref().is_some_and(|(drag_target, _)| drag_target == target);
            paint_slider(
                graphics, palette, face, mono, scale, widget, *value, *min, *max, display,
                active, hover == Some(*target),
            );
        }
        WidgetKind::Segment { segment, options, selected } => {
            paint_segment(graphics, palette, face, scale, widget, *segment, *options, *selected, hover, state.pressed);
        }
        WidgetKind::Field { id, glyph } => {
            let focused = state.focus == Some(Target::Field(*id));
            paint_field(graphics, palette, face, scale, widget, *id, *glyph, focused);
        }
        WidgetKind::IconPicker { icon, busy } => {
            paint_icon_picker(graphics, state, palette, face, scale, rect, icon.as_deref(), *busy);
        }
        WidgetKind::BackgroundPreview { reference } => {
            paint_background_preview(
                graphics, state, palette, face, scale, rect, reference.as_deref(), cache_images,
            );
        }
        WidgetKind::ClockPreview => {
            paint_clock_preview(graphics, state, palette, face, mono, scale, rect);
        }
        WidgetKind::ThemeCard { index, selected, reference } => {
            paint_theme_card(graphics, state, palette, face, layout, rect, *index, *selected, reference.as_deref(), cache_images);
        }
        WidgetKind::ColorButton { target, value } => {
            let hovered = hover == Some(*target);
            ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 7), palette.field_bg);
            if state.pressed == Some(*target) && hovered {
                ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 7), 0x1800_0000);
            }
            ui::stroke_round_rect(
                graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 7),
                if hovered { palette.accent } else { palette.line }, scale.max(1.0),
            );
            let cy = (rect.top + rect.bottom) / 2;
            let cx = rect.left + px(scale, 20);
            let radius = px(scale, 7);
            fill_circle(graphics, cx, cy, radius, ui::parse_hex_argb(value).unwrap_or(palette.surface));
            stroke_circle(graphics, cx, cy, radius, palette.line_strong, scale.max(1.0));
            text(
                graphics, mono, px(scale, 12), false, value,
                RECT { left: rect.left + px(scale, 34), right: rect.right - px(scale, 10), ..rect },
                palette.ink, StringAlignmentCenter, StringAlignmentCenter, true,
            );
        }
        WidgetKind::PageDotsPreview => {
            let color = ui::parse_hex_argb(&state.desktop.theme.page_dot_color).unwrap_or(palette.accent);
            let cy = (rect.top + rect.bottom) / 2;
            let radius = px(scale, 3).max(2);
            for index in 0..3 {
                let cx = rect.left + radius + index * px(scale, 16);
                fill_circle(graphics, cx, cy, radius, if index == 0 { color } else { palette.line_strong });
            }
        }
        WidgetKind::WallpaperGrid { items } => {
            paint_wallpaper_grid(graphics, state, palette, face, scale, rect, items);
        }
        WidgetKind::IconShowcase => {
            paint_icon_showcase(graphics, state, palette, face, scale, rect);
        }
        WidgetKind::KeyStage { label, capturing } => {
            paint_key_stage(graphics, palette, face, scale, rect, label, *capturing);
        }
        WidgetKind::InfoBox { lines, glyph } => {
            paint_info_box(graphics, palette, face, scale, rect, lines, *glyph);
        }
        WidgetKind::DataRow { glyph, title, desc, pill, divider } => {
            paint_data_row(graphics, palette, face, scale, rect, *glyph, title, desc, pill, *divider);
        }
        WidgetKind::EngineRow { index, selected, enabled } => {
            let dragging = state
                .engine_drag
                .as_ref()
                .is_some_and(|drag| drag.active && drag.index == *index);
            let is_hover = hover == Some(Target::EngineRow(*index)) && !dragging;
            paint_engine_row(
                graphics, state, palette, face, scale, *index, *selected, *enabled, rect,
                is_hover, dragging,
            );
        }
        WidgetKind::EditorHeader { icon, name, enabled } => {
            paint_editor_header(
                graphics, state, palette, face, scale, rect, control,
                icon.as_deref(), name, *enabled,
            );
        }
        WidgetKind::ButtonRow { buttons } => {
            paint_button_row(graphics, palette, face, scale, buttons, hover, state.pressed);
        }
        WidgetKind::SectionLabel { text: value } => {
            text(
                graphics, face, px(scale, 12), true, value,
                RECT { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
                palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
            );
        }
        WidgetKind::Divider => {
            let y = (rect.top + rect.bottom) / 2;
            ui::draw_line(graphics, rect.left, y, rect.right, y, palette.line, 1.0);
        }
        WidgetKind::Note { text: value } => {
            text(
                graphics, face, px(scale, 11).max(9), false, value,
                RECT { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
                palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
            );
        }
        WidgetKind::Empty { text: value } => {
            text(
                graphics, face, px(scale, 12), false, value, rect,
                palette.muted, StringAlignmentCenter, StringAlignmentCenter, true,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_theme_card(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    layout: &Layout,
    rect: RECT,
    index: usize,
    selected: bool,
    reference: Option<&str>,
    cache_images: bool,
) {
    let scale = layout.scale;
    let target = Target::Segment(layout::SegmentId::ThemeMode, index);
    let hovered = state.hover == Some(target);
    let pressed = state.pressed == Some(target) && hovered;
    let radius = px(scale, 10);
    ui::fill_round_rect(
        graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
        if selected { palette.accent_wash } else { palette.surface },
    );
    ui::stroke_round_rect(
        graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
        if selected || hovered { palette.accent } else { palette.line },
        if selected { (2.0 * scale).max(1.0) } else { scale.max(1.0) },
    );
    let preview = RECT {
        left: rect.left + px(scale, 10),
        top: rect.top + px(scale, 10),
        right: rect.right - px(scale, 10),
        bottom: rect.bottom - px(scale, 40),
    };
    let mut saved = 0;
    unsafe {
        GdipSaveGraphics(graphics, &mut saved);
        let path = ui::rounded_rect_path(preview.left, preview.top, preview.right, preview.bottom, px(scale, 6));
        if !path.is_null() {
            GdipSetClipPath(graphics, path, CombineModeIntersect);
            GdipDeletePath(path);
        }
    }
    ui::fill_gradient(graphics, preview, 0xFF8D_B8E0, 0xFFDE_BADA, LinearGradientModeForwardDiagonal);
    paint_wallpaper_image(graphics, state, preview, reference, false, cache_images);
    if index == 1 {
        ui::fill_rect(graphics, preview.left, preview.top, preview.right, preview.bottom, 0x4800_0000);
    }
    let dock_color = if index == 1 { 0xFF36_363A } else { 0xFFF2_F2F5 };
    let dock_w = px(scale, 108).min(preview.right - preview.left - px(scale, 12));
    let dock_h = px(scale, 22);
    let dock_left = (preview.left + preview.right - dock_w) / 2;
    let dock_top = preview.bottom - dock_h - px(scale, 10);
    ui::fill_round_rect(graphics, dock_left, dock_top, dock_left + dock_w, dock_top + dock_h, px(scale, 7), dock_color);
    ui::stroke_round_rect(graphics, dock_left, dock_top, dock_left + dock_w, dock_top + dock_h, px(scale, 7), 0x70FF_FFFF, scale.max(1.0));
    let icon_size = px(scale, 13);
    let icon_gap = px(scale, 5);
    let icons_left = dock_left + (dock_w - icon_size * 5 - icon_gap * 4) / 2;
    for (slot, color) in [0xFF36_9AEC, 0xFFFF_BB40, 0xFFA7_8BD8, 0xFF71_C9B2, 0xFFE3_86AC].into_iter().enumerate() {
        let left = icons_left + slot as i32 * (icon_size + icon_gap);
        let top = dock_top + (dock_h - icon_size) / 2;
        ui::fill_round_rect(graphics, left, top, left + icon_size, top + icon_size, px(scale, 3), color);
    }
    unsafe { GdipRestoreGraphics(graphics, saved); }
    ui::stroke_round_rect(graphics, preview.left, preview.top, preview.right, preview.bottom, px(scale, 6), palette.line, scale.max(1.0));
    if pressed {
        ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, 0x1800_0000);
    }
    text(
        graphics, face, px(scale, 14), false, layout::THEME_LABELS[index],
        RECT { left: rect.left, top: preview.bottom + px(scale, 7), right: rect.right, bottom: rect.bottom - px(scale, 5) },
        palette.ink, StringAlignmentCenter, StringAlignmentCenter, true,
    );
    if selected {
        let cx = rect.right - px(scale, 4);
        let cy = rect.top + px(scale, 4);
        fill_circle(graphics, cx, cy + px(scale, 1), px(scale, 11), palette.shadow);
        fill_circle(graphics, cx, cy, px(scale, 10), palette.accent_solid);
        let size = px(scale, 12);
        draw_glyph(
            graphics, Glyph::Check,
            RECT { left: cx - size / 2, top: cy - size / 2, right: cx + size / 2, bottom: cy + size / 2 },
            palette.on_accent, scale,
        );
    }
}

fn scaled_wallpaper(state: &mut SettingsState, reference: &str, width: i32, height: i32, tile: RECT) -> Option<*mut GpImage> {
    let tile_width = tile.right - tile.left;
    let tile_height = tile.bottom - tile.top;
    if width <= 0 || height <= 0 || tile_width <= 0 || tile_height <= 0 { return None; }
    if let Some(preview) = state.wallpaper_previews.iter().find(|preview| {
        preview.reference == reference && preview.target_width == width && preview.target_height == height
            && preview.left == tile.left && preview.top == tile.top
            && preview.image.width == tile_width && preview.image.height == tile_height
    }) {
        return Some(preview.image.image());
    }
    let pixels = (tile_width as usize).checked_mul(tile_height as usize)?;
    if pixels == 0 || pixels > MAX_WALLPAPER_PREVIEW_PIXELS { return None; }
    let thumb = state.thumbs.get(reference)?;
    let mut bitmap: *mut GpBitmap = null_mut();
    if unsafe { GdipCreateBitmapFromScan0(tile_width, tile_height, 0, PIXEL_FORMAT_PARGB, null(), &mut bitmap) } != 0
        || bitmap.is_null()
    {
        return None;
    }
    let image = Thumb::new(bitmap as *mut GpImage, tile_width, tile_height);
    let mut surface: *mut GpGraphics = null_mut();
    if unsafe { GdipGetImageGraphicsContext(image.image(), &mut surface) } != 0 || surface.is_null() {
        return None;
    }
    render::set_quality(surface);
    let status = unsafe {
        GdipGraphicsClear(surface, 0);
        let result = GdipDrawImageRectRectI(surface, thumb.image(), -tile.left, -tile.top, width, height,
            0, 0, thumb.width, thumb.height, 2, null(), 0, null_mut());
        GdipDeleteGraphics(surface);
        result
    };
    if status != 0 { return None; }
    let mut used: usize = state.wallpaper_previews.iter()
        .map(|preview| preview.image.width as usize * preview.image.height as usize).sum();
    while !state.wallpaper_previews.is_empty()
        && (used + pixels > MAX_WALLPAPER_PREVIEW_PIXELS || state.wallpaper_previews.len() >= 4)
    {
        let old = state.wallpaper_previews.remove(0);
        used -= old.image.width as usize * old.image.height as usize;
    }
    let pointer = image.image();
    state.wallpaper_previews.push(WallpaperPreview { reference: reference.to_string(),
        target_width: width, target_height: height, left: tile.left, top: tile.top, image });
    #[cfg(test)]
    { state.wallpaper_preview_builds += 1; }
    Some(pointer)
}

fn draw_scaled_wallpaper(graphics: *mut GpGraphics, image: *mut GpImage, rect: RECT) -> bool {
    // High-quality scaling already happened in the cached bitmap.
    let mut interpolation = 0;
    unsafe {
        GdipGetInterpolationMode(graphics, &mut interpolation);
        GdipSetInterpolationMode(graphics, InterpolationModeNearestNeighbor);
        let status = GdipDrawImageRectRectI(graphics, image, rect.left, rect.top,
            rect.right - rect.left, rect.bottom - rect.top,
            0, 0, rect.right - rect.left, rect.bottom - rect.top, 2, null(), 0, null_mut());
        GdipSetInterpolationMode(graphics, interpolation);
        status == 0
    }
}

fn draw_wallpaper_source(graphics: *mut GpGraphics, source: (*mut GpImage, i32, i32), rect: RECT) -> bool {
    unsafe {
        GdipDrawImageRectRectI(graphics, source.0, rect.left, rect.top,
            rect.right - rect.left, rect.bottom - rect.top,
            0, 0, source.1, source.2, 2, null(), 0, null_mut()) == 0
    }
}

fn paint_wallpaper_tiles(graphics: *mut GpGraphics, state: &mut SettingsState, reference: &str,
    source: (*mut GpImage, i32, i32), draw: RECT) -> bool
{
    let mut clip = ImageRect { X: 0, Y: 0, Width: 0, Height: 0 };
    if unsafe { GdipGetVisibleClipBoundsI(graphics, &mut clip) } != 0 {
        return draw_wallpaper_source(graphics, source, draw);
    }
    let clip = RECT { left: clip.X, top: clip.Y, right: clip.X.saturating_add(clip.Width),
        bottom: clip.Y.saturating_add(clip.Height) };
    let Some(visible) = layout::intersect(draw, clip) else { return true };
    let width = draw.right - draw.left;
    let height = draw.bottom - draw.top;
    let first_left = (visible.left - draw.left) / WALLPAPER_TILE_SIZE * WALLPAPER_TILE_SIZE;
    let mut top = (visible.top - draw.top) / WALLPAPER_TILE_SIZE * WALLPAPER_TILE_SIZE;
    let mut painted = true;
    while top < visible.bottom - draw.top {
        let bottom = top.saturating_add(WALLPAPER_TILE_SIZE).min(height);
        let mut left = first_left;
        while left < visible.right - draw.left {
            let right = left.saturating_add(WALLPAPER_TILE_SIZE).min(width);
            let tile = RECT { left, top, right, bottom };
            let destination = RECT { left: draw.left + left, top: draw.top + top,
                right: draw.left + right, bottom: draw.top + bottom };
            if let Some(image) = scaled_wallpaper(state, reference, width, height, tile) {
                painted &= draw_scaled_wallpaper(graphics, image, destination);
            } else {
                // Allocation failures fall back only inside this tile, so a
                // previously drawn tile never receives a second alpha blend.
                let mut saved = 0;
                unsafe {
                    GdipSaveGraphics(graphics, &mut saved);
                    GdipSetClipRectI(graphics, destination.left, destination.top,
                        right - left, bottom - top, CombineModeIntersect);
                }
                painted &= draw_wallpaper_source(graphics, source, draw);
                unsafe { GdipRestoreGraphics(graphics, saved); }
            }
            left = right;
        }
        top = bottom;
    }
    painted
}

fn paint_wallpaper_image(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    rect: RECT,
    reference: Option<&str>,
    contain: bool,
    cache_images: bool,
) -> bool {
    let Some(reference) = reference else { return false; };
    ensure_thumb(state, reference);
    let Some(thumb) = state.thumbs.get(reference) else { return false; };
    let target_w = (rect.right - rect.left).max(1);
    let target_h = (rect.bottom - rect.top).max(1);
    let factor_w = target_w as f32 / thumb.width as f32;
    let factor_h = target_h as f32 / thumb.height as f32;
    let factor = if contain { factor_w.min(factor_h) } else { factor_w.max(factor_h) };
    let draw_w = (thumb.width as f32 * factor).round().max(1.0) as i32;
    let draw_h = (thumb.height as f32 * factor).round().max(1.0) as i32;
    let source = (thumb.image(), thumb.width, thumb.height);
    let draw = RECT { left: rect.left + (target_w - draw_w) / 2, top: rect.top + (target_h - draw_h) / 2,
        right: rect.left + (target_w - draw_w) / 2 + draw_w,
        bottom: rect.top + (target_h - draw_h) / 2 + draw_h };
    if cache_images {
        let pixels = (draw_w as usize).checked_mul(draw_h as usize).unwrap_or(usize::MAX);
        if pixels > MAX_WALLPAPER_PREVIEW_PIXELS {
            return paint_wallpaper_tiles(graphics, state, reference, source, draw);
        }
        let tile = RECT { left: 0, top: 0, right: draw_w, bottom: draw_h };
        if let Some(image) = scaled_wallpaper(state, reference, draw_w, draw_h, tile) {
            return draw_scaled_wallpaper(graphics, image, draw);
        }
    }
    draw_wallpaper_source(graphics, source, draw)
}

fn paint_background_preview(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    scale: f32,
    rect: RECT,
    reference: Option<&str>,
    cache_images: bool,
) {
    let radius = px(scale, 8);
    ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.stage);
    let mut saved = 0;
    unsafe {
        GdipSaveGraphics(graphics, &mut saved);
        let path = ui::rounded_rect_path(rect.left, rect.top, rect.right, rect.bottom, radius);
        if !path.is_null() {
            GdipSetClipPath(graphics, path, CombineModeIntersect);
            GdipDeletePath(path);
        }
    }
    let drawn = paint_wallpaper_image(graphics, state, rect, reference, true, cache_images);
    unsafe { GdipRestoreGraphics(graphics, saved); }
    if !drawn {
        let size = px(scale, 24);
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) / 2 - px(scale, 8);
        draw_glyph(
            graphics,
            Glyph::Image,
            RECT { left: cx - size / 2, top: cy - size / 2, right: cx + size / 2, bottom: cy + size / 2 },
            palette.muted,
            scale,
        );
        let message = if reference.is_some() { "背景图片无法预览" } else { "未设置背景图片" };
        text(
            graphics,
            face,
            px(scale, 11).max(9),
            false,
            message,
            RECT {
                left: rect.left + px(scale, 12),
                top: cy + size / 2 + px(scale, 6),
                right: rect.right - px(scale, 12),
                bottom: cy + size / 2 + px(scale, 28),
            },
            palette.muted,
            StringAlignmentCenter,
            StringAlignmentCenter,
            true,
        );
    }
    ui::stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, palette.line, 1.0);
}

fn paint_sidebar(graphics: *mut GpGraphics, state: &mut SettingsState, palette: &SettingsPalette, face: &[u16], layout: &Layout) {
    let scale = layout.scale;
    ui::fill_rect(graphics, 0, 0, layout.sidebar_w, layout.client_h, palette.sidebar);
    ui::draw_line(graphics, layout.sidebar_w - 1, 0,
        layout.sidebar_w - 1, layout.client_h, palette.line, 1.0);

    for sep in layout.nav_seps {
        ui::draw_line(graphics, px(scale, 18), sep, layout.sidebar_w - px(scale, 18), sep, palette.line, 1.0);
    }

    // First level: 桌面设置 / 搜索面板设置
    for (index, section) in Section::ALL.iter().enumerate() {
        let rect = layout.nav_sections[index];
        let active = state.section == *section;
        let hovered = state.hover == Some(Target::Section(*section));
        if hovered && !active {
            ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 8), palette.hover_bg);
        }
        let pressed = state.pressed == Some(Target::Section(*section)) && hovered;
        if pressed {
            ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 8), 0x1800_0000);
        }
        let gx = rect.left + px(scale, 8);
        text(
            graphics, face, px(scale, 11).max(9), true, section.label(),
            RECT { left: gx, top: rect.top, right: rect.right - px(scale, 6), bottom: rect.bottom },
            palette.secondary,
            StringAlignmentNear, StringAlignmentCenter, true,
        );
    }

    // Second level: pages nested under each section
    for section in Section::ALL {
        for page in 0..section.page_count() {
            let index = section.nav_index(page);
            let rect = layout.nav[index];
            let route = layout::Route::new(section, page);
            let active = state.section == section && state.page == page;
            let hovered = state.hover == Some(Target::Page(route));
            if active {
                ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 8), palette.accent_wash);
            } else if hovered {
                ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 9), palette.hover_bg);
            }
            let pressed = state.pressed == Some(Target::Page(route)) && hovered;
            if pressed {
                ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 8), 0x1800_0000);
            }
            let color = if active { palette.accent_dark } else { palette.ink };
            let glyph = match (section, page) {
                (Section::Desktop, 0) => Glyph::Contrast,
                (Section::Desktop, 1) => Glyph::Clock,
                (Section::Desktop, 2) => Glyph::Shapes,
                (Section::Desktop, 3) => Glyph::Keyboard,
                (Section::Desktop, _) => Glyph::Database,
                (Section::Search, 0) => Glyph::Image,
                (Section::Search, 1) => Glyph::Search,
                (Section::Search, 2) => Glyph::Grid,
                (Section::Search, 3) => Glyph::Keyboard,
                (Section::Search, _) => Glyph::Database,
                (Section::System, _) => Glyph::Monitor,
            };
            let tile_size = px(scale, 28);
            let tile_left = rect.left + px(scale, 10);
            let tile_top = (rect.top + rect.bottom - tile_size) / 2;
            let tile_color = match (section, page) {
                (Section::Desktop, 0) => 0xFF3D_4148,
                (Section::Desktop, 1) => 0xFF46_67A5,
                (Section::Desktop, 2) => 0xFF0A_84FF,
                (Section::Desktop, 3) => 0xFFFF_9F0A,
                (Section::Desktop, _) => 0xFF68_6870,
                (Section::Search, 0) => 0xFF58_69B7,
                (Section::Search, 1) => 0xFF30_B567,
                (Section::Search, 2) => 0xFFAF_52DE,
                (Section::Search, 3) => 0xFF5A_9BEF,
                (Section::Search, _) => 0xFF68_6870,
                (Section::System, _) => 0xFF68_6870,
            };
            ui::fill_round_rect(
                graphics, tile_left, tile_top, tile_left + tile_size, tile_top + tile_size,
                px(scale, 6), tile_color,
            );
            if active {
                let cy = (rect.top + rect.bottom) / 2;
                ui::fill_round_rect(
                    graphics, rect.left + px(scale, 3), cy - px(scale, 8),
                    rect.left + px(scale, 6), cy + px(scale, 8),
                    px(scale, 1), palette.accent,
                );
            }
            let gs = px(scale, 20);
            let gy = tile_top + (tile_size - gs) / 2;
            let gx = tile_left + (tile_size - gs) / 2;
            draw_glyph(
                graphics, glyph,
                RECT { left: gx, top: gy, right: gx + gs, bottom: gy + gs },
                0xFFFF_FFFF, scale,
            );
            let label = match section {
                Section::Desktop => DESKTOP_NAV_LABELS[page],
                Section::Search => NAV_LABELS[page],
                Section::System => SYSTEM_NAV_LABELS[page],
            };
            text(
                graphics, face, px(scale, 14), active, label,
                RECT { left: tile_left + tile_size + px(scale, 10), top: rect.top, right: rect.right - px(scale, 8), bottom: rect.bottom },
                color, StringAlignmentNear, StringAlignmentCenter, true,
            );
        }
    }

    // Version row
    text(
        graphics, face, px(scale, 10).max(8), true, "Wind Desktop",
        RECT { right: layout.version.right - px(scale, 48), ..layout.version },
        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
    );
    text(
        graphics, face, px(scale, 10).max(8), false, concat!("v", env!("CARGO_PKG_VERSION")),
        RECT { left: layout.version.right - px(scale, 48), ..layout.version },
        palette.muted, StringAlignmentFar, StringAlignmentCenter, true,
    );
}

pub fn paint_titlebar(graphics: *mut GpGraphics, state: &SettingsState, layout: &Layout) {
    let palette = SettingsPalette::new(state.dark);
    let background = palette.paper;
    let scale = layout.scale;
    // Clear every button pixel before drawing antialiased hover shapes and icons.
    let mut saved = 0;
    unsafe {
        GdipSaveGraphics(graphics, &mut saved);
        GdipSetSmoothingMode(graphics, SmoothingModeNone);
    }
    ui::fill_rect(graphics, layout.caption.left, layout.caption.top,
        layout.caption.right, layout.caption.bottom, background);
    unsafe { GdipRestoreGraphics(graphics, saved); }
    for (button, rect) in layout::CaptionButton::ALL.iter().zip(layout.caption_buttons) {
        let hovered = state.caption_hover == Some(*button);
        let pressed = hovered && state.caption_pressed == Some(*button);
        let fill = if hovered {
            match (*button, pressed, state.dark) {
                (layout::CaptionButton::Close, true, _) => 0xFFB8_2026,
                (layout::CaptionButton::Close, false, _) => 0xFFE8_1123,
                (_, true, true) => 0xFF48_484C,
                (_, false, true) => 0xFF38_383C,
                (_, true, false) => 0xFFCA_CACE,
                (_, false, false) => 0xFFE2_E2E4,
            }
        } else { background };
        if hovered {
            ui::fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(scale, 6), fill);
        }
        let ink = if hovered && *button == layout::CaptionButton::Close { palette.on_accent } else { palette.secondary };
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) / 2;
        let half = px(scale, 4);
        let line = scale.max(1.0);
        match button {
            layout::CaptionButton::Minimize => ui::draw_line(graphics, cx - half, cy, cx + half, cy, ink, line),
            layout::CaptionButton::Maximize => {
                if state.maximized {
                    let offset = px(scale, 2);
                    ui::stroke_round_rect(graphics, cx - half + offset, cy - half - offset,
                        cx + half + offset, cy + half - offset, px(scale, 1), ink, line);
                    ui::fill_rect(graphics, cx - half, cy - half, cx + half, cy + half, fill);
                }
                ui::stroke_round_rect(graphics, cx - half, cy - half, cx + half, cy + half, px(scale, 1), ink, line);
            }
            layout::CaptionButton::Close => {
                let close_line = (line * 1.45).max(1.2);
                ui::draw_line(graphics, cx - half, cy - half, cx + half, cy + half, ink, close_line);
                ui::draw_line(graphics, cx + half, cy - half, cx - half, cy + half, ink, close_line);
            }
        }
    }
}

fn paint_header(graphics: *mut GpGraphics, state: &SettingsState, palette: &SettingsPalette, face: &[u16], layout: &Layout) {
    let scale = layout.scale;
    let route = state.route();
    let breadcrumb = match route.section {
        Section::Desktop => "桌面设置",
        Section::Search => "搜索面板设置",
        Section::System => "系统设置",
    };
    text(
        graphics, face, px(scale, 11).max(9), false, breadcrumb, layout.breadcrumb,
        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
    );
    text(
        graphics, face, px(scale, 24), true, route.title(), layout.title,
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );
    if route.can_reset() {
        draw_button(
            graphics, palette, face, scale, layout.reset_button, "恢复默认",
            ButtonStyle::Secondary, Some(Glyph::RotateCcw), false,
            state.hover == Some(Target::Button(ButtonId::ResetPage)),
            state.pressed == Some(Target::Button(ButtonId::ResetPage))
                && state.hover == Some(Target::Button(ButtonId::ResetPage)),
            false,
        );
    }
}

fn paint_preview_card(
    graphics: *mut GpGraphics,
    state: &mut SettingsState,
    palette: &SettingsPalette,
    face: &[u16],
    layout: &Layout,
) {
    let scale = layout.scale;
    paint_card(graphics, palette, layout.wall_preview, scale, false);

    // The stage responds directly to the controls, so the header stays brief.
    text(
        graphics, face, px(scale, 14), true, "预览", layout.preview_head,
        palette.ink, StringAlignmentNear, StringAlignmentCenter, true,
    );

    // Stage
    let stage = layout.stage;
    let stage_radius = px(scale, 14);
    ui::fill_round_rect(graphics, stage.left, stage.top, stage.right, stage.bottom, stage_radius, palette.stage);
    ui::stroke_round_rect(graphics, stage.left, stage.top, stage.right, stage.bottom, stage_radius, palette.line, 1.0);

    let (preview, preview_scale, logical_w, logical_h) =
        layout::preview_rect(layout, &state.draft, state.wallpaper_dims);
    let preview_w = (preview.right - preview.left).max(1);
    let preview_h = (preview.bottom - preview.top).max(1);
    let preview_radius = ((state.draft.panel.corner_radius.max(0) as f32) * preview_scale).round() as i32;
    let dark = state.dark;
    if state.draft.panel.shadow && state.draft.panel.shadow_opacity > 0 {
        let mut saved_shadow = 0;
        unsafe {
            GdipSaveGraphics(graphics, &mut saved_shadow);
            let path = ui::rounded_rect_path(stage.left, stage.top, stage.right, stage.bottom, stage_radius);
            if !path.is_null() {
                GdipSetClipPath(graphics, path, CombineModeIntersect);
                GdipDeletePath(path);
            } else {
                GdipSetClipRectI(graphics, stage.left, stage.top,
                    stage.right - stage.left, stage.bottom - stage.top, CombineModeIntersect);
            }
        }
        let blur = ((state.draft.panel.shadow_blur as f32 * preview_scale).round() as i32).max(1);
        let offset = (state.draft.panel.shadow_y as f32 * preview_scale).round() as i32;
        let alpha = state.draft.panel.shadow_opacity.clamp(0, 100) as u32 * 255 / 100;
        let layers = blur.min(12).max(1);
        for layer in (1..=layers).rev() {
            let spread = (blur * layer / layers).max(1);
            let layer_alpha = ((alpha * (layers + 1 - layer) as u32) / ((layers * layers) as u32)).max(1);
            ui::fill_round_rect(
                graphics, preview.left - spread, preview.top - spread + offset,
                preview.right + spread, preview.bottom + spread + offset,
                preview_radius + spread, layer_alpha << 24,
            );
        }
        unsafe { GdipRestoreGraphics(graphics, saved_shadow); }
    }

    // The preview is fully static between settings changes: scrolling the wallpaper
    // gallery does not affect it. Compose the wallpaper canvas AND the panel
    // content into one cached pixel buffer so a repaint (e.g. every wheel notch)
    // only needs a single blit instead of re-decoding the wallpaper and
    // re-drawing every engine icon/text through GDI+.
    let mut key = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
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
        state.draft.icon.size,
        state.draft.icon.radius,
    );
    let visible: Vec<usize> = state
        .draft
        .engines
        .iter()
        .enumerate()
        .filter(|(_, engine)| engine.enabled)
        .map(|(index, _)| index)
        .collect();
    // Anything on-screen that an engine contributes (name, icon, alias) affects
    // the preview, so fingerprint every enabled engine into the cache key.
    for index in visible.iter().copied() {
        if let Some(engine) = state.draft.engines.get(index) {
            key.push('|');
            key.push_str(&engine.name);
            key.push_str(engine.icon.as_deref().unwrap_or(""));
            key.push_str(&engine.filters);
        }
    }
    let selected: Vec<usize> = if visible.len() > 2 { vec![2] } else { Vec::new() };
    if state.preview_cache.as_ref().map_or(true, |cache| cache.key != key) {
        let mut pixels = render::render_wallpaper_canvas(
            preview_w, preview_h, preview_scale, &state.draft, &state.assets_dir, dark,
        );
        // Draw panel content into the same PARGB buffer via an in-memory GDI+
        // canvas at local (0,0) coordinates.
        let mut bitmap: *mut GpBitmap = null_mut();
        if unsafe {
            GdipCreateBitmapFromScan0(
                preview_w, preview_h, preview_w * 4, PIXEL_FORMAT_PARGB,
                pixels.as_mut_ptr(), &mut bitmap,
            )
        } == 0 && !bitmap.is_null()
        {
            let image = bitmap as *mut GpImage;
            let mut surface: *mut GpGraphics = null_mut();
            if unsafe { GdipGetImageGraphicsContext(image, &mut surface) } == 0 && !surface.is_null() {
                unsafe { render::set_quality(surface) };
                let panel_layout: PanelLayout =
                    panel::layout_at(0, 0, preview_w, preview_h, preview_scale, &state.draft);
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
                        nav_active: false,
                        selected: &selected,
                        hover: None,
                        scroll: 0,
                        draw_input_text: true,
                    };
                    render::paint_panel(surface, &panel_layout, &mut data);
                }
                unsafe { GdipDeleteGraphics(surface) };
            }
            unsafe { GdipDisposeImage(image) };
        }
        state.preview_cache = Some(PreviewCache { key, pixels });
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

    // Info row
    let info = layout.preview_info;
    let col_w = ((info.right - info.left) / 3).max(1);
    let values = [
        format!("{} × {}", logical_w, logical_h),
        format!("{} px", state.draft.panel.corner_radius),
        format!("{}%", state.draft.panel.dim),
    ];
    let labels = ["面板尺寸", "面板圆角", "壁纸压暗"];
    let mid = info.top + (info.bottom - info.top) / 2;
    for index in 0..3 {
        let left = info.left + col_w * index as i32;
        let right = if index == 2 { info.right } else { left + col_w };
        if index > 0 {
            ui::draw_line(graphics, left, info.top + px(scale, 8), left, info.bottom - px(scale, 8), palette.line, 1.0);
        }
        text(
            graphics, face, px(scale, 14), true, &values[index],
            RECT { left, top: info.top, right, bottom: mid },
            palette.ink, StringAlignmentCenter, StringAlignmentCenter, true,
        );
        text(
            graphics, face, px(scale, 10).max(8), false, labels[index],
            RECT { left, top: mid, right, bottom: info.bottom },
            palette.muted, StringAlignmentCenter, StringAlignmentCenter, true,
        );
    }

    // Note
    let note = layout.preview_note;
    let note_font = px(scale, 10).max(8);
    let note_text = "预览已按比例缩放";
    let text_w = estimate_text_width(note_text, note_font);
    let gs = px(scale, 13);
    let gap = px(scale, 5);
    let total = gs + gap + text_w;
    let start = (note.left + note.right) / 2 - total / 2;
    let cy = (note.top + note.bottom) / 2;
    draw_glyph(
        graphics, Glyph::Info,
        RECT { left: start, top: cy - gs / 2, right: start + gs, bottom: cy + gs / 2 },
        palette.muted, scale,
    );
    text(
        graphics, face, note_font, false, note_text,
        RECT { left: start + gs + gap, top: note.top, right: note.right, bottom: note.bottom },
        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
    );
}

fn paint_message(graphics: *mut GpGraphics, state: &SettingsState, palette: &SettingsPalette, face: &[u16], layout: &Layout) {
    let scale = layout.scale;
    if !state.message.is_empty() {
        let color = if state.message_error { palette.red } else { palette.accent };
        text(
            graphics, face, px(scale, 11).max(9), false, &state.message, layout.message,
            color, StringAlignmentNear, StringAlignmentCenter, true,
        );
    }
}

fn should_paint_rect(rect: RECT, dirty: Option<RECT>, margin: i32) -> bool {
    let Some(dirty) = dirty else { return true };
    let expanded = RECT {
        left: rect.left - margin,
        top: rect.top - margin,
        right: rect.right + margin,
        bottom: rect.bottom + margin,
    };
    layout::intersect(expanded, dirty).is_some()
}

fn static_appearance_widget(widget: &Widget) -> bool {
    matches!(widget.kind, WidgetKind::Card { .. } | WidgetKind::CardHeader { .. }
        | WidgetKind::Divider | WidgetKind::BackgroundPreview { .. } | WidgetKind::PageDotsPreview)
}

fn should_paint_widget(widget: &Widget, dirty: Option<RECT>, scale: f32) -> bool {
    // Selected theme cards have a badge above and to the right of their bounds.
    // A nearby partial clear must redraw those pixels as well.
    let margin = if matches!(widget.kind, WidgetKind::ThemeCard { selected: true, .. }) { 12 } else { 3 };
    should_paint_rect(widget.rect, dirty, px(scale, margin))
}

fn appearance_key(state: &SettingsState) -> String {
    let theme = &state.desktop.theme;
    format!("{:?}", (state.client_w, state.client_h, state.scale.to_bits(), state.dark,
        theme.mode.as_str(), theme.sync_settings_theme, theme.background_image.as_deref(),
        theme.page_dot_color.as_str(), state.desktop_wallpaper_dims))
}

fn prepare_appearance_cache(state: &mut SettingsState, layout: &Layout) -> bool {
    let key = appearance_key(state);
    let viewport = layout.body;
    let view_height = viewport.bottom - viewport.top;
    if view_height <= 0 || layout.client_w <= 0 { return false; }
    if let Some(cache) = state.appearance_cache.as_ref() {
        let offset = state.scroll - cache.scroll_start;
        if cache.key == key && offset >= 0 && offset + view_height <= cache.band_height {
            return true;
        }
    }
    state.appearance_cache = None;
    let height_budget = (MAX_APPEARANCE_CACHE_BYTES / 4 / layout.client_w as usize) as i32;
    let band_height = (view_height * 2).min(height_budget - viewport.top);
    if band_height < view_height { return false; }
    let scroll_start = (state.scroll - (band_height - view_height) / 2).max(0);
    let cache_rect = RECT { bottom: viewport.top + band_height, ..viewport };
    let Some(bitmap) = ui::bitmap::Bitmap::new(layout.client_w, cache_rect.bottom) else { return false };
    let mut graphics: *mut GpGraphics = null_mut();
    if unsafe { GdipCreateFromHDC(bitmap.hdc, &mut graphics) } != 0 || graphics.is_null() {
        return false;
    }
    render::set_quality(graphics);
    unsafe {
        GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);
        GdipSetClipRectI(graphics, cache_rect.left, cache_rect.top,
            cache_rect.right - cache_rect.left, band_height, CombineModeIntersect);
    }
    let actual_scroll = state.scroll;
    state.scroll = scroll_start;
    let cache_page = layout::build_page(state, layout);
    state.scroll = actual_scroll;
    let palette = SettingsPalette::new(state.dark);
    let face = face_ui();
    let mono = face_mono();
    let saved_text = ui::push_text_clip(cache_rect);
    // Clearing is exact at the viewport boundary. An antialiased rectangle
    // would blend its first row and column with the bitmap's initial black.
    unsafe { GdipGraphicsClear(graphics, palette.paper); }
    for widget in &cache_page.widgets {
        if static_appearance_widget(widget) && should_paint_widget(widget, Some(cache_rect), state.scale) {
            paint_widget(graphics, state, &palette, &face, &mono, layout, widget, true);
        }
    }
    ui::pop_text_clip(saved_text);
    unsafe { GdipDeleteGraphics(graphics); GdiFlush(); }
    state.appearance_cache = Some(AppearanceCache { key, scroll_start, viewport, band_height, bitmap });
    #[cfg(test)]
    { state.appearance_cache_builds += 1; }
    true
}

fn copy_appearance_cache(graphics: *mut GpGraphics, state: &SettingsState, dirty: Option<RECT>) -> bool {
    let Some(cache) = state.appearance_cache.as_ref() else { return false };
    let rect = match dirty {
        Some(dirty) => match layout::intersect(cache.viewport, dirty) {
            Some(rect) => rect,
            None => return true,
        },
        None => cache.viewport,
    };
    let Some(dc) = ui::bitmap::GraphicsDc::new(graphics) else { return false };
    unsafe {
        BitBlt(dc.hdc, rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top,
            cache.bitmap.hdc, rect.left, rect.top + state.scroll - cache.scroll_start, SRCCOPY) != 0
    }
}

/// Paints the whole settings window into `graphics` (a GDI+ context on the
/// double-buffer memory DC). `dirty` limits both raster work and widget traversal
/// when the update only affects a hover, press, or slider row.
pub fn paint_settings(graphics: *mut GpGraphics, state: &mut SettingsState, dirty: Option<RECT>) {
    paint_settings_impl(graphics, state, dirty, true, true);
}

#[cfg(test)]
pub(super) fn paint_settings_uncached(graphics: *mut GpGraphics, state: &mut SettingsState, dirty: Option<RECT>) {
    paint_settings_impl(graphics, state, dirty, false, false);
}

#[cfg(test)]
pub(super) fn paint_settings_without_appearance_cache(graphics: *mut GpGraphics, state: &mut SettingsState, dirty: Option<RECT>) {
    paint_settings_impl(graphics, state, dirty, false, true);
}

fn paint_settings_impl(graphics: *mut GpGraphics, state: &mut SettingsState, dirty: Option<RECT>, use_cache: bool, cache_images: bool) {
    let scale = state.scale;
    let layout = layout::compute(state.client_w, state.client_h, scale);
    let page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &layout));
    let palette = SettingsPalette::new(state.dark);
    let face = face_ui();
    let mono = face_mono();
    // Build the strip before applying this frame's dirty text clip, including
    // when the first cached frame is triggered by a small hover update.
    let appearance_ready = use_cache && state.section == Section::Desktop && state.page == 0
        && should_paint_rect(page.clip, dirty, 0) && prepare_appearance_cache(state, &layout);

    let mut saved_dirty: u32 = 0;
    if let Some(dirty) = dirty {
        unsafe {
            GdipSaveGraphics(graphics, &mut saved_dirty);
            GdipSetClipRectI(
                graphics, dirty.left, dirty.top,
                (dirty.right - dirty.left).max(1),
                (dirty.bottom - dirty.top).max(1),
                CombineModeIntersect,
            );
        }
    }
    let saved_dirty_text = dirty.map(ui::push_text_clip);

    ui::fill_rect(graphics, 0, 0, layout.client_w, layout.client_h, palette.paper);
    if should_paint_rect(
        RECT { left: 0, top: 0, right: layout.sidebar_w, bottom: layout.client_h },
        dirty,
        0,
    ) {
        paint_sidebar(graphics, state, &palette, &face, &layout);
    }
    let header_rect = RECT { left: layout.content.left, top: 0, right: layout.content.right, bottom: layout.body.top };
    if should_paint_rect(header_rect, dirty, 0) {
        paint_header(graphics, state, &palette, &face, &layout);
    }

    // Page-specific fixed card backgrounds (search settings pages only).
    if state.section == Section::Search && state.page == 1 {
        if should_paint_rect(layout.engine_list_card, dirty, px(scale, 3)) {
            paint_card(graphics, &palette, layout.engine_list_card, scale, false);
        }
        if should_paint_rect(layout.engine_editor, dirty, px(scale, 3)) {
            paint_card(graphics, &palette, layout.engine_editor, scale, false);
        }
    }
    if state.section == Section::Search && state.page == 0
        && should_paint_rect(layout.wall_preview, dirty, px(scale, 3))
    {
        paint_preview_card(graphics, state, &palette, &face, &layout);
    }

    let appearance_copied = appearance_ready && copy_appearance_cache(graphics, state, dirty);

    // Widgets, clipped to the page viewport; the engine list is additionally
    // clipped to its own scrolling viewport.
    let mut saved: u32 = 0;
    unsafe {
        GdipSaveGraphics(graphics, &mut saved);
        GdipSetClipRectI(
            graphics, page.clip.left, page.clip.top,
            (page.clip.right - page.clip.left).max(1),
            (page.clip.bottom - page.clip.top).max(1),
            CombineModeIntersect,
        );
    }
    let saved_clip = ui::push_text_clip(page.clip);
    let split = page.scroll_start.min(page.widgets.len());
    if let Some(scroll_clip) = page.scroll_clip {
        for widget in &page.widgets[..split] {
            if should_paint_widget(widget, dirty, scale) {
                paint_widget(graphics, state, &palette, &face, &mono, &layout, widget, cache_images);
            }
        }
        let mut saved_scroll: u32 = 0;
        unsafe {
            GdipSaveGraphics(graphics, &mut saved_scroll);
            GdipSetClipRectI(
                graphics, scroll_clip.left, scroll_clip.top,
                (scroll_clip.right - scroll_clip.left).max(1),
                (scroll_clip.bottom - scroll_clip.top).max(1),
                CombineModeIntersect,
            );
        }
        let saved_scroll_clip = ui::push_text_clip(scroll_clip);
        for widget in &page.widgets[split..] {
            if should_paint_widget(widget, dirty, scale) {
                paint_widget(graphics, state, &palette, &face, &mono, &layout, widget, cache_images);
            }
        }
        ui::pop_text_clip(saved_scroll_clip);
        unsafe { GdipRestoreGraphics(graphics, saved_scroll); }
    } else {
        for widget in &page.widgets {
            if (!appearance_copied || !static_appearance_widget(widget))
                && should_paint_widget(widget, dirty, scale)
            {
                paint_widget(graphics, state, &palette, &face, &mono, &layout, widget, cache_images);
            }
        }
    }
    ui::pop_text_clip(saved_clip);
    unsafe { GdipRestoreGraphics(graphics, saved); }

    if page.max_scroll > 0 && should_paint_rect(page.scroll_rect, dirty, px(scale, 3)) {
        let body = page.scroll_rect;
        let view_height = (body.bottom - body.top).max(1);
        let thumb_height = ((view_height * view_height) / (view_height + page.max_scroll))
            .max(px(scale, 24))
            .min(view_height);
        let progress = (state.scroll.clamp(0, page.max_scroll) as f32) / (page.max_scroll as f32);
        let top = body.top + ((view_height - thumb_height) as f32 * progress).round() as i32;
        let x_right = body.right - px(scale, 2);
        let x_left = x_right - px(scale, 4);
        ui::fill_round_rect(graphics, x_left, top, x_right, top + thumb_height, px(scale, 2), palette.line_strong);
    }

    if should_paint_rect(layout.message, dirty, 0) {
        paint_message(graphics, state, &palette, &face, &layout);
    }

    // Focus ring
    let ring = |rect: RECT| {
        ui::stroke_round_rect(
            graphics, rect.left - px(scale, 2), rect.top - px(scale, 2),
            rect.right + px(scale, 2), rect.bottom + px(scale, 2), px(scale, 8),
            palette.accent, (1.5 * scale).max(1.0),
        );
    };
    if state.capturing.is_some() {
        let capture_target = match state.capturing {
            Some(crate::settings::model::CaptureTarget::Desktop) => {
                Some(Target::Button(ButtonId::CaptureDesktopHotkey))
            }
            Some(crate::settings::model::CaptureTarget::Search) => {
                Some(Target::Button(ButtonId::CaptureHotkey))
            }
            None => None,
        };
        if let Some(target) = capture_target {
            if let Some((_, rect)) = page.hits.iter().find(|(hit, _)| *hit == target) {
                ring(*rect);
            }
        }
    } else if state.keyboard_focus {
        if let Some(target) = state.focus {
            match target {
                Target::Button(ButtonId::ResetPage) if state.route().can_reset() => ring(layout.reset_button),
                Target::Page(route) => ring(layout.nav[route.nav_index()]),
                Target::Section(section) => ring(layout.nav_sections[section.index()]),
                Target::Field(_) => {}
                _ => {
                    if let Some((_, rect)) = page.hits.iter().find(|(hit, _)| *hit == target) {
                        ring(*rect);
                    }
                }
            }
        }
    }
    if should_paint_rect(layout.caption, dirty, 0) {
        paint_titlebar(graphics, state, &layout);
    }
    if let Some(saved) = saved_dirty_text {
        ui::pop_text_clip(saved);
    }
    if dirty.is_some() {
        unsafe { GdipRestoreGraphics(graphics, saved_dirty); }
    }
    state.page_cache = Some(page);
}
