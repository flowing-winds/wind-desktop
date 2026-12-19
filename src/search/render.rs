use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::GdiPlus::{
    CombineModeIntersect, GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0,
    GdipDeleteGraphics, GdipDisposeImage, GdipDrawImageRectI, GdipDrawImageRectRectI,
    GdipGetImageGraphicsContext,
    GdipGetImageHeight, GdipGetImageWidth, GdipGraphicsClear, GdipRestoreGraphics,
    GdipSaveGraphics, GdipSetClipRectI, GpBitmap, GpGraphics, GpImage, RectF,
    StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
};

use crate::search::icons::{apply_rounded_mask, EngineIcons};
use crate::search::model::{SearchEngine, SearchSettings};
use crate::search::panel::{px, PanelLayout};
use crate::ui;

const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;
pub const PLACEHOLDER_TEXT: &str = "搜索，或输入 @ 选择引擎…";

pub struct PanelPalette {
    pub bar: u32,
    pub bar_border: u32,
    pub fg: u32,
    pub muted: u32,
    pub placeholder: u32,
    pub accent: u32,
    pub accent_wash: u32,
    pub on_accent: u32,
    pub tile: u32,
    pub tile_hover: u32,
    pub tile_selected: u32,
    pub tile_border: u32,
    pub footer_bg: u32,
    pub footer_fg: u32,
    pub scroll_thumb: u32,
}

impl PanelPalette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                bar: 0xFF18_2030,
                bar_border: 0xFF2B_3547,
                fg: 0xFFE9_EEF8,
                muted: 0xFF93_A1B6,
                placeholder: 0xFF7C_8BA3,
                accent: 0xFFA5_B4FC,
                accent_wash: 0xFF22_2B42,
                on_accent: 0xFF0F_141E,
                tile: 0xF21A_2233,
                tile_hover: 0xFA1E_2839,
                tile_selected: 0xFF1F_2A40,
                tile_border: 0x26FF_FFFF,
                footer_bg: 0xB818_2030,
                footer_fg: 0xFFC7_D2E5,
                scroll_thumb: 0x66FF_FFFF,
            }
        } else {
            Self {
                bar: 0xFFFF_FFFF,
                bar_border: 0xFFE3_E7EE,
                fg: 0xFF12_1826,
                muted: 0xFF66_7085,
                placeholder: 0xFF98_A2B3,
                accent: 0xFF4F_46E5,
                accent_wash: 0xFFEE_F1FF,
                on_accent: 0xFFFF_FFFF,
                tile: 0xF2FF_FFFF,
                tile_hover: 0xFAFF_FFFF,
                tile_selected: 0xFFFF_FFFF,
                tile_border: 0x3300_0000,
                footer_bg: 0xB8FF_FFFF,
                footer_fg: 0xFF47_5467,
                scroll_thumb: 0x6600_0000,
            }
        }
    }
}

/// COLORREF (0x00BBGGRR) matching the opaque bar colour, used as the EDIT
/// background so the native input control blends into the painted bar.
pub fn colorref(color: u32) -> u32 {
    ((color & 0xFF) << 16) | (color & 0xFF00) | ((color >> 16) & 0xFF)
}

pub fn face_ui() -> Vec<u16> {
    ui::wide("Microsoft YaHei UI")
}

pub fn face_mono() -> Vec<u16> {
    ui::wide("Consolas")
}

pub struct PanelPaintData<'a> {
    pub dark: bool,
    pub engines: &'a [SearchEngine],
    pub icons: &'a mut EngineIcons,
    pub assets_dir: &'a Path,
    pub query: &'a str,
    pub visible: &'a [usize],
    pub current: usize,
    pub selected: &'a [usize],
    pub hover: Option<usize>,
    pub scroll: i32,
    /// The settings preview draws the query/placeholder itself; the real panel
    /// leaves that area to the native EDIT overlay.
    pub draw_input_text: bool,
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    graphics: *mut GpGraphics,
    face: &[u16],
    size: i32,
    bold: bool,
    text: &str,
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
    unsafe {
        ui::draw_text_plus(
            graphics, face, size.max(1), bold, text, rect_f, color, align, line_align, ellipsis,
        );
    }
}

pub fn placeholder_color(name: &str) -> u32 {
    const COLORS: [u32; 8] = [
        0xFF4F_46E5, 0xFF0E_A5E9, 0xFF10_B981, 0xFFF5_9E0B,
        0xFFEF_4444, 0xFFEC_4899, 0xFF8B_5CF6, 0xFF14_B8A6,
    ];
    let mut hash: u32 = 2_166_136_261;
    for byte in name.as_bytes() {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    COLORS[(hash as usize) % COLORS.len()]
}

fn draw_placeholder(
    graphics: *mut GpGraphics,
    face: &[u16],
    rect: RECT,
    radius: i32,
    name: &str,
) {
    ui::fill_round_rect(
        graphics, rect.left, rect.top, rect.right, rect.bottom, radius,
        placeholder_color(name),
    );
    let letter = name
        .chars()
        .find(|character| !character.is_whitespace())
        .and_then(|character| character.to_uppercase().next())
        .map(|character| character.to_string())
        .unwrap_or_else(|| "?".to_string());
    let size = (((rect.bottom - rect.top) as f32) * 0.46).round().max(9.0) as i32;
    draw_text(
        graphics, face, size, true, &letter, rect, 0xFFFF_FFFF,
        StringAlignmentCenter, StringAlignmentCenter, false,
    );
}

pub fn alias_line(engine: &SearchEngine) -> String {
    let tokens = engine.alias_tokens();
    if tokens.is_empty() {
        return String::new();
    }
    let shown = tokens.iter().take(2).copied().collect::<Vec<_>>().join(" · ");
    if tokens.len() > 2 {
        format!("{shown} +{}", tokens.len() - 2)
    } else {
        shown
    }
}

/// Paints the complete panel (input bar, engine grid, footer) into `graphics`
/// using the absolute rectangles in `layout`. The same function renders the
/// real layered panel and the settings preview stage.
pub fn paint_panel(graphics: *mut GpGraphics, layout: &PanelLayout, data: &mut PanelPaintData) {
    let palette = PanelPalette::new(data.dark);
    let scale = layout.scale;
    let face = face_ui();
    let mono = face_mono();

    // Input bar
    let bar_radius = px(scale, 18);
    ui::fill_round_rect(
        graphics, layout.bar.left, layout.bar.top, layout.bar.right, layout.bar.bottom,
        bar_radius, palette.bar,
    );
    ui::stroke_round_rect(
        graphics, layout.bar.left, layout.bar.top, layout.bar.right, layout.bar.bottom,
        bar_radius, palette.bar_border, scale.max(1.0),
    );
    // Magnifier glyph
    let glyph_cx = layout.bar.left + px(scale, 31);
    let glyph_cy = layout.bar.top + (layout.bar.bottom - layout.bar.top) / 2 - px(scale, 1);
    let glyph_r = px(scale, 7);
    let stroke = (1.6 * scale).max(1.0);
    ui::stroke_round_rect(
        graphics, glyph_cx - glyph_r, glyph_cy - glyph_r, glyph_cx + glyph_r,
        glyph_cy + glyph_r, glyph_r, palette.muted, stroke,
    );
    ui::draw_line(
        graphics, glyph_cx + (glyph_r as f32 * 0.72) as i32,
        glyph_cy + (glyph_r as f32 * 0.72) as i32,
        glyph_cx + (glyph_r as f32 * 1.62) as i32,
        glyph_cy + (glyph_r as f32 * 1.62) as i32,
        palette.muted, (1.8 * scale).max(1.0),
    );
    // Query / placeholder (preview) or nothing (real EDIT covers this rect)
    if data.draw_input_text {
        let size = px(scale, 22);
        if data.query.is_empty() {
            draw_text(
                graphics, &face, size, false, PLACEHOLDER_TEXT, layout.edit,
                palette.placeholder, StringAlignmentNear, StringAlignmentCenter, true,
            );
        } else {
            draw_text(
                graphics, &face, size, false, data.query, layout.edit,
                palette.fg, StringAlignmentNear, StringAlignmentCenter, true,
            );
        }
    }
    // "@ 过滤" hint on the right side of the bar
    let hint_rect = RECT {
        left: layout.edit.right + px(scale, 4),
        top: layout.bar.top,
        right: layout.bar.right - px(scale, 16),
        bottom: layout.bar.bottom,
    };
    draw_text(
        graphics, &face, px(scale, 12), false, "@ 过滤", hint_rect,
        palette.muted, StringAlignmentFar, StringAlignmentCenter, false,
    );

    // Engine grid (clipped to the viewport)
    let mut saved: u32 = 0;
    unsafe {
        GdipSaveGraphics(graphics, &mut saved);
        GdipSetClipRectI(
            graphics, layout.grid.left, layout.grid.top,
            (layout.grid.right - layout.grid.left).max(1),
            (layout.grid.bottom - layout.grid.top).max(1),
            CombineModeIntersect,
        );
    }
    if data.visible.is_empty() {
        let message = if data.engines.iter().any(|engine| engine.enabled) {
            "没有匹配的引擎，试试其它别名。"
        } else {
            "没有启用的搜索引擎，请在托盘的“搜索面板设置”中添加。"
        };
        let top = layout.grid.top + px(scale, 12);
        let rect = RECT {
            left: layout.grid.left + px(scale, 8),
            top,
            right: layout.grid.right - px(scale, 8),
            bottom: (top + px(scale, 72)).min(layout.grid.bottom),
        };
        draw_text(
            graphics, &face, px(scale, 14), false, message, rect,
            palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
        );
    } else {
        let tile_radius = px(scale, 14);
        for vis in 0..data.visible.len() {
            let rect = layout.tile_rect(vis, data.scroll);
            if rect.bottom <= layout.grid.top || rect.top >= layout.grid.bottom {
                continue;
            }
            let Some(engine_index) = data.visible.get(vis).copied() else {
                continue;
            };
            let Some(engine) = data.engines.get(engine_index) else {
                continue;
            };
            let is_selected = data.selected.contains(&vis);
            let is_current = vis == data.current;
            let is_hover = data.hover == Some(vis);
            let (background, border, border_width) = if is_selected {
                (palette.accent_wash, palette.accent, 2.0)
            } else if is_current {
                (palette.tile_selected, palette.accent, 2.0)
            } else if is_hover {
                (palette.tile_hover, palette.tile_border, 1.0)
            } else {
                (palette.tile, palette.tile_border, 1.0)
            };
            ui::fill_round_rect(
                graphics, rect.left, rect.top, rect.right, rect.bottom, tile_radius, background,
            );
            ui::stroke_round_rect(
                graphics, rect.left, rect.top, rect.right, rect.bottom, tile_radius, border,
                (border_width * scale).max(1.0),
            );

            // Icon tile
            let icon_left = rect.left + px(scale, 14);
            let icon_top = rect.top + (rect.bottom - rect.top - layout.icon_px) / 2;
            let icon_rect = RECT {
                left: icon_left,
                top: icon_top,
                right: icon_left + layout.icon_px,
                bottom: icon_top + layout.icon_px,
            };
            let icon_reference = engine.icon.clone();
            let drawn = match icon_reference.as_deref() {
                Some(reference) => {
                    data.icons
                        .get(data.assets_dir, reference, layout.icon_px, layout.icon_radius)
                }
                None => None,
            };
            if let Some(icon) = drawn {
                unsafe {
                    GdipDrawImageRectI(
                        graphics,
                        (*icon).image(),
                        icon_rect.left,
                        icon_rect.top,
                        icon_rect.right - icon_rect.left,
                        icon_rect.bottom - icon_rect.top,
                    );
                }
            } else {
                draw_placeholder(graphics, &face, icon_rect, layout.icon_radius, &engine.name);
            }

            // Name and alias tokens
            let text_left = icon_rect.right + px(scale, 12);
            let text_right = rect.right - px(scale, 12);
            if text_right > text_left + px(scale, 16) {
                let aliases = alias_line(engine);
                let has_alias = !aliases.is_empty();
                let name_height = px(scale, 22);
                let total = if has_alias {
                    px(scale, 18) + px(scale, 15)
                } else {
                    name_height
                };
                let mut top = rect.top + (rect.bottom - rect.top - total) / 2;
                draw_text(
                    graphics, &face, px(scale, 15), true, &engine.name,
                    RECT { left: text_left, top, right: text_right, bottom: top + name_height },
                    palette.fg, StringAlignmentNear, StringAlignmentCenter, true,
                );
                if has_alias {
                    top += px(scale, 19);
                    draw_text(
                        graphics, &face, px(scale, 11), false, &aliases,
                        RECT { left: text_left, top, right: text_right, bottom: top + px(scale, 16) },
                        palette.muted, StringAlignmentNear, StringAlignmentCenter, true,
                    );
                }
            }

            if is_current && !is_selected {
                draw_text(
                    graphics, &face, px(scale, 13), true, "↵",
                    RECT {
                        left: rect.right - px(scale, 26),
                        top: rect.top,
                        right: rect.right - px(scale, 10),
                        bottom: rect.bottom,
                    },
                    palette.accent, StringAlignmentFar, StringAlignmentCenter, false,
                );
            }
            if is_selected {
                let badge = px(scale, 10);
                let cx = rect.right - badge - px(scale, 4);
                let cy = rect.top + badge + px(scale, 4);
                ui::fill_round_rect(
                    graphics, cx - badge, cy - badge, cx + badge, cy + badge, badge,
                    palette.accent,
                );
                draw_text(
                    graphics, &face, px(scale, 11), true, "✓",
                    RECT { left: cx - badge, top: cy - badge, right: cx + badge, bottom: cy + badge },
                    palette.on_accent, StringAlignmentCenter, StringAlignmentCenter, false,
                );
            }
        }
    }
    unsafe { GdipRestoreGraphics(graphics, saved); }

    // Scrollbar
    let max_scroll = layout.max_scroll(data.visible.len());
    if max_scroll > 0 {
        let track_top = layout.grid.top;
        let track_height = (layout.grid.bottom - layout.grid.top).max(1);
        let content_height = track_height + max_scroll;
        let thumb_height = ((track_height * track_height) / content_height)
            .max(px(scale, 28))
            .min(track_height);
        let progress = (data.scroll.clamp(0, max_scroll) as f32) / (max_scroll as f32);
        let thumb_top = track_top + ((track_height - thumb_height) as f32 * progress).round() as i32;
        let x_right = layout.grid.right + px(scale, 8);
        let x_left = x_right - px(scale, 4);
        ui::fill_round_rect(
            graphics, x_left, thumb_top, x_right, thumb_top + thumb_height, px(scale, 2),
            palette.scroll_thumb,
        );
    }

    // Footer hint strip
    let footer_radius = ((layout.footer.bottom - layout.footer.top) / 2).max(1);
    ui::fill_round_rect(
        graphics, layout.footer.left, layout.footer.top, layout.footer.right, layout.footer.bottom,
        footer_radius, palette.footer_bg,
    );
    let hint_rect = RECT {
        left: layout.footer.left + px(scale, 14),
        right: layout.footer.right - px(scale, 84),
        ..layout.footer
    };
    draw_text(
        graphics, &face, px(scale, 11), false,
        "↑↓ 选择 · Ctrl+点击 多选 · Enter 搜索 · Esc 关闭", hint_rect,
        palette.footer_fg, StringAlignmentNear, StringAlignmentCenter, true,
    );
    let count = format!(
        "{} / {}",
        if data.visible.is_empty() { 0 } else { data.current.min(data.visible.len() - 1) + 1 },
        data.visible.len()
    );
    draw_text(
        graphics, &mono, px(scale, 11), false, &count,
        RECT { left: layout.footer.right - px(scale, 80), right: layout.footer.right - px(scale, 14), ..layout.footer },
        palette.footer_fg, StringAlignmentFar, StringAlignmentCenter, false,
    );
}

/// Fills the canvas with the built-in diagonal gradient. Done in software so
/// the alpha channel is guaranteed opaque on PARGB surfaces.
fn fill_software_gradient(pixels: &mut [u8], width: i32, height: i32, dark: bool) {
    let (first, second) = if dark {
        (0x10_1827u32, 0x1E_293Bu32)
    } else {
        (0xEE_F2FFu32, 0xE0_E7FFu32)
    };
    let (r1, g1, b1) = (((first >> 16) & 0xFF) as f32, ((first >> 8) & 0xFF) as f32, (first & 0xFF) as f32);
    let (r2, g2, b2) = (((second >> 16) & 0xFF) as f32, ((second >> 8) & 0xFF) as f32, (second & 0xFF) as f32);
    let denom = (width + height - 2).max(1) as f32;
    for y in 0..height {
        for x in 0..width {
            let t = ((x + y) as f32 / denom).clamp(0.0, 1.0);
            let index = ((y * width + x) * 4) as usize;
            if index + 4 > pixels.len() {
                return;
            }
            pixels[index] = (b1 + (b2 - b1) * t).round() as u8;
            pixels[index + 1] = (g1 + (g2 - g1) * t).round() as u8;
            pixels[index + 2] = (r1 + (r2 - r1) * t).round() as u8;
            pixels[index + 3] = 255;
        }
    }
}

/// Darkens the premultiplied canvas towards black without touching alpha.
fn apply_dim(pixels: &mut [u8], dim: i32) {
    let factor = 1.0 - (dim.clamp(0, 80) as f32 / 100.0);
    for pixel in pixels.chunks_exact_mut(4) {
        pixel[0] = (pixel[0] as f32 * factor).round() as u8;
        pixel[1] = (pixel[1] as f32 * factor).round() as u8;
        pixel[2] = (pixel[2] as f32 * factor).round() as u8;
    }
}

/// Renders the rounded, dimmed wallpaper canvas into a PARGB pixel buffer of
/// `width × height` (without shadow padding). Falls back to a theme gradient
/// when no wallpaper is configured or the file cannot be decoded.
pub fn render_wallpaper_canvas(
    width: i32,
    height: i32,
    scale: f32,
    settings: &SearchSettings,
    assets_dir: &Path,
    dark: bool,
) -> Vec<u8> {
    let width = width.max(1);
    let height = height.max(1);
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];

    let wallpaper = settings
        .wallpaper
        .image
        .as_deref()
        .map(|reference| crate::search::store::resolve_asset_in(assets_dir, reference))
        .filter(|path| path.is_file());
    let mut drawn = false;
    if let Some(path) = wallpaper {
        let wide_path = ui::wide(&path.to_string_lossy());
        let mut source: *mut GpBitmap = null_mut();
        if unsafe { GdipCreateBitmapFromFile(wide_path.as_ptr(), &mut source) } == 0 && !source.is_null() {
            let source_image = source as *mut GpImage;
            let mut source_w = 0u32;
            let mut source_h = 0u32;
            unsafe {
                GdipGetImageWidth(source_image, &mut source_w);
                GdipGetImageHeight(source_image, &mut source_h);
            }
            if source_w > 0 && source_h > 0 {
                if settings.wallpaper.fit == "contain" {
                    fill_software_gradient(&mut pixels, width, height, dark);
                }
                let mut bitmap: *mut GpBitmap = null_mut();
                if unsafe {
                    GdipCreateBitmapFromScan0(
                        width, height, width * 4, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap,
                    )
                } == 0
                    && !bitmap.is_null()
                {
                    let image = bitmap as *mut GpImage;
                    let mut graphics: *mut GpGraphics = null_mut();
                    if unsafe { GdipGetImageGraphicsContext(image, &mut graphics) } == 0
                        && !graphics.is_null()
                    {
                        unsafe { set_quality(graphics) };
                        match settings.wallpaper.fit.as_str() {
                            "stretch" => {
                                unsafe {
                                    GdipDrawImageRectI(graphics, source_image, 0, 0, width, height);
                                }
                                drawn = true;
                            }
                            "contain" => {
                                let k = (width as f32 / source_w as f32)
                                    .min(height as f32 / source_h as f32);
                                let draw_w = (source_w as f32 * k).round().max(1.0) as i32;
                                let draw_h = (source_h as f32 * k).round().max(1.0) as i32;
                                let draw_x = (width - draw_w) / 2;
                                let draw_y = (height - draw_h) / 2;
                                unsafe {
                                    GdipDrawImageRectI(graphics, source_image, draw_x, draw_y, draw_w, draw_h);
                                }
                                drawn = true;
                            }
                            _ => {
                                let scale_factor = (width as f32 / source_w as f32)
                                    .max(height as f32 / source_h as f32);
                                let crop_w = ((width as f32 / scale_factor).round() as u32).clamp(1, source_w);
                                let crop_h = ((height as f32 / scale_factor).round() as u32).clamp(1, source_h);
                                let crop_x = ((source_w - crop_w) / 2) as i32;
                                let crop_y = ((source_h - crop_h) / 2) as i32;
                                unsafe {
                                    GdipDrawImageRectRectI(
                                        graphics, source_image, 0, 0, width, height,
                                        crop_x, crop_y, crop_w as i32, crop_h as i32,
                                        2, // UnitPixel
                                        null(), 0, null_mut(),
                                    );
                                }
                                drawn = true;
                            }
                        }
                        unsafe { GdipDeleteGraphics(graphics) };
                    }
                    unsafe { GdipDisposeImage(image) };
                }
            }
            unsafe { GdipDisposeImage(source_image) };
        }
    }
    if !drawn {
        fill_software_gradient(&mut pixels, width, height, dark);
    }
    let dim = settings.panel.dim.clamp(0, 80);
    if dim > 0 {
        apply_dim(&mut pixels, dim);
    }
    apply_rounded_mask(
        &mut pixels,
        width,
        height,
        settings.panel.corner_radius as f32 * scale,
    );
    pixels
}

/// Renders the panel content together with a soft drop shadow into a
/// window-sized PARGB buffer (`width + 2·pad` by `height + 2·pad`).
pub fn build_window_background(
    width: i32,
    height: i32,
    pad: i32,
    scale: f32,
    settings: &SearchSettings,
    assets_dir: &Path,
    dark: bool,
) -> Vec<u8> {
    let content = render_wallpaper_canvas(width, height, scale, settings, assets_dir, dark);
    let window_w = width + pad * 2;
    let window_h = height + pad * 2;
    let mut out = vec![0u8; (window_w as usize) * (window_h as usize) * 4];

    let half_w = width as f32 / 2.0;
    let half_h = height as f32 / 2.0;
    let radius = (settings.panel.corner_radius as f32 * scale)
        .min(half_w)
        .min(half_h)
        .max(0.0);
    let shadow_y = px(scale, 6) as f32;
    let sigma = 9.0 * scale;
    let spread = sigma * 2.6;
    let center_y = half_h + shadow_y;

    for y in 0..window_h {
        let content_y = (y - pad) as f32 + 0.5;
        let offset_y = (content_y - center_y).abs() - (half_h - radius);
        for x in 0..window_w {
            let content_x = (x - pad) as f32 + 0.5;
            let offset_x = (content_x - half_w).abs() - (half_w - radius);
            let outside = offset_x.max(0.0).hypot(offset_y.max(0.0));
            let inside = offset_x.max(offset_y).min(0.0);
            let distance = (outside + inside - radius).max(0.0);
            let t = (distance / spread).clamp(0.0, 1.0);
            let falloff = (1.0 - t) * (1.0 - t);
            let shadow_alpha = (0.36 * falloff * 255.0).round().clamp(0.0, 255.0) as u32;
            let out_index = ((y * window_w + x) * 4) as usize;
            let cx = x - pad;
            let cy = y - pad;
            if cx >= 0 && cx < width && cy >= 0 && cy < height {
                let content_index = ((cy * width + cx) * 4) as usize;
                let alpha = content[content_index + 3] as u32;
                let combined = alpha + (shadow_alpha * (255 - alpha) + 127) / 255;
                out[out_index] = content[content_index];
                out[out_index + 1] = content[content_index + 1];
                out[out_index + 2] = content[content_index + 2];
                out[out_index + 3] = combined.min(255) as u8;
            } else if shadow_alpha > 0 {
                out[out_index + 3] = shadow_alpha as u8;
            }
        }
    }
    out
}

/// Draws a PARGB pixel buffer as an image at the given destination rectangle.
pub fn draw_pixel_image(
    graphics: *mut GpGraphics,
    pixels: &[u8],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    draw_w: i32,
    draw_h: i32,
) {
    if width <= 0 || height <= 0 || pixels.len() < (width as usize) * (height as usize) * 4 {
        return;
    }
    let mut bitmap: *mut GpBitmap = null_mut();
    if unsafe {
        GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap)
    } != 0
        || bitmap.is_null()
    {
        return;
    }
    unsafe {
        GdipDrawImageRectI(graphics, bitmap as *mut GpImage, x, y, draw_w, draw_h);
        GdipDisposeImage(bitmap as *mut GpImage);
    }
}

fn set_quality(graphics: *mut GpGraphics) {
    use windows_sys::Win32::Graphics::GdiPlus::{
        CompositingQualityHighQuality, GdipSetCompositingQuality, GdipSetInterpolationMode,
        GdipSetPixelOffsetMode, GdipSetSmoothingMode, InterpolationModeHighQualityBicubic,
        PixelOffsetModeNone, SmoothingModeAntiAlias,
    };
    unsafe {
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
        GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
        GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::model::default_engines;
    use crate::search::panel::layout_at;
    use windows_sys::Win32::Graphics::GdiPlus::{
        GdiplusStartup, GdiplusStartupInput, GdiplusStartupOutput,
    };

    fn start_gdiplus() -> usize {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut output: GdiplusStartupOutput = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { GdiplusStartup(&mut token, &input, &mut output) }, 0);
        // Startup tokens are reference counted; keep this one alive so a
        // parallel test that owns a LauncherUi cannot shut GDI+ down mid-test.
        std::mem::forget(token);
        token
    }

    fn stop_gdiplus(_token: usize) {}

    #[test]
    fn window_background_rounds_the_canvas_and_draws_a_soft_shadow() {
        let token = start_gdiplus();
        let mut settings = SearchSettings::default();
        settings.wallpaper.image = None; // theme gradient keeps the test offline
        settings.panel.corner_radius = 16;
        settings.panel.dim = 0;
        let assets = std::env::temp_dir();
        let (width, height, pad) = (400, 280, 22);
        let pixels = build_window_background(width, height, pad, 1.0, &settings, &assets, false);
        let window_w = width + pad * 2;
        let window_h = height + pad * 2;
        assert_eq!(pixels.len(), (window_w * window_h * 4) as usize);
        let alpha = |x: i32, y: i32| pixels[((y * window_w + x) * 4 + 3) as usize];

        // The canvas mask itself cuts the rounded corners away; the window
        // buffer then composites the drop shadow behind them.
        let canvas = render_wallpaper_canvas(width, height, 1.0, &settings, &assets, false);
        let canvas_alpha = |x: i32, y: i32| canvas[((y * width + x) * 4 + 3) as usize];
        assert_eq!(canvas_alpha(0, 0), 0, "rounded corner must be cut away");
        assert_eq!(canvas_alpha(width - 1, height - 1), 0);
        assert_eq!(canvas_alpha(width / 2, height / 2), 255);

        // In the window buffer the transparent corner only shows the soft
        // shadow behind it, while the body stays opaque.
        let corner = alpha(pad, pad);
        assert!(corner < 80, "corner should be mostly transparent, saw {corner}");
        assert_eq!(alpha(pad + width / 2, pad + height / 2), 255);
        // Below the panel the drop shadow is translucent and fades outwards.
        let near_shadow = alpha(pad + width / 2, pad + height + 6);
        let far_shadow = alpha(pad + width / 2, pad + height + pad - 2);
        assert!(near_shadow > 0 && near_shadow < 255, "near shadow alpha {near_shadow}");
        assert!(far_shadow < near_shadow, "shadow fades with distance");
        stop_gdiplus(token);
    }

    #[test]
    fn panel_painting_draws_bar_tiles_and_rounded_tile_corners() {
        let token = start_gdiplus();
        let settings = SearchSettings::default();
        let engines = default_engines();
        let (width, height) = (620, 420);
        let layout = layout_at(0, 0, width, height, 1.0, &settings);
        let pixels = vec![0u8; (width as usize) * (height as usize) * 4];
        let mut bitmap: *mut GpBitmap = null_mut();
        assert_eq!(
            unsafe {
                GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap)
            },
            0
        );
        let image = bitmap as *mut GpImage;
        let mut graphics: *mut GpGraphics = null_mut();
        assert_eq!(unsafe { GdipGetImageGraphicsContext(image, &mut graphics) }, 0);
        let mut icons = EngineIcons::default();
        let visible: Vec<usize> = (0..6).collect();
        let selected = vec![1usize];
        let assets = std::env::temp_dir();
        let mut data = PanelPaintData {
            dark: false,
            engines: &engines,
            icons: &mut icons,
            assets_dir: &assets,
            query: "",
            visible: &visible,
            current: 0,
            selected: &selected,
            hover: None,
            scroll: 0,
            draw_input_text: true,
        };
        paint_panel(graphics, &layout, &mut data);
        unsafe {
            GdipDeleteGraphics(graphics);
            GdipDisposeImage(image);
        }
        let pixel = |x: i32, y: i32| -> [u8; 4] {
            let index = ((y * width + x) * 4) as usize;
            [pixels[index], pixels[index + 1], pixels[index + 2], pixels[index + 3]]
        };
        // Opaque white input bar in the light palette.
        let bar = pixel(layout.bar.left + 20, layout.bar.top + 6);
        assert_eq!(bar[3], 255);
        assert!(bar[0] > 240 && bar[1] > 240 && bar[2] > 240, "bar should be white: {bar:?}");

        // Tile 0 is rounded: its very corner stays transparent, its body is painted.
        let tile = layout.tile_rect(0, 0);
        assert_eq!(pixel(tile.left, tile.top)[3], 0);
        let body = pixel(tile.left + 4, (tile.top + tile.bottom) / 2);
        assert!(body[3] > 200, "tile body should be mostly opaque: {body:?}");
        // Multi-selected tile 1 uses the accent wash and a check badge.
        let selected_tile = layout.tile_rect(1, 0);
        let selected_body = pixel(selected_tile.left + 4, (selected_tile.top + selected_tile.bottom) / 2);
        assert!(selected_body[3] > 200);
        // Footer strip is drawn.
        let footer = pixel((layout.footer.left + layout.footer.right) / 2, (layout.footer.top + layout.footer.bottom) / 2);
        assert!(footer[3] > 0);
        stop_gdiplus(token);
    }

    #[test]
    fn empty_visible_list_paints_an_empty_state_without_panicking() {
        let token = start_gdiplus();
        let settings = SearchSettings::default();
        let engines = default_engines();
        let (width, height) = (420, 300);
        let layout = layout_at(0, 0, width, height, 1.0, &settings);
        let pixels = vec![0u8; (width as usize) * (height as usize) * 4];
        let mut bitmap: *mut GpBitmap = null_mut();
        assert_eq!(
            unsafe {
                GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap)
            },
            0
        );
        let image = bitmap as *mut GpImage;
        let mut graphics: *mut GpGraphics = null_mut();
        assert_eq!(unsafe { GdipGetImageGraphicsContext(image, &mut graphics) }, 0);
        let mut icons = EngineIcons::default();
        let assets = std::env::temp_dir();
        let mut data = PanelPaintData {
            dark: true,
            engines: &engines,
            icons: &mut icons,
            assets_dir: &assets,
            query: "",
            visible: &[],
            current: 0,
            selected: &[],
            hover: None,
            scroll: 0,
            draw_input_text: true,
        };
        paint_panel(graphics, &layout, &mut data);
        unsafe {
            GdipDeleteGraphics(graphics);
            GdipDisposeImage(image);
        }
        let bar = ((layout.bar.top + layout.bar.bottom) / 2 * width + layout.bar.left + 4) as usize * 4;
        assert_eq!(pixels[bar + 3], 255);
        stop_gdiplus(token);
    }
}
