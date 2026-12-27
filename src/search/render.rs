use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::GdiPlus::{
    CombineModeIntersect, GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0,
    GdipDeleteGraphics, GdipDisposeImage, GdipDrawImageRectI, GdipDrawImageRectRectI,
    GdipGetImageGraphicsContext, GdipGetImageHeight, GdipGetImageWidth, GdipRestoreGraphics,
    GdipSaveGraphics, GdipSetClipRectI, GpBitmap, GpGraphics, GpImage, RectF,
    StringAlignmentCenter, StringAlignmentNear,
};

use crate::search::icons::{apply_rounded_mask, EngineIcons};
use crate::search::model::{SearchEngine, SearchSettings};
use crate::search::panel::{px, shadow_enabled, PanelLayout};
use crate::ui;

const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;
pub const PLACEHOLDER_TEXT: &str = "搜索，或输入 @ 选择引擎…";
/// 微软雅黑, used by both the painted rows and the native EDIT overlay.
pub const PANEL_FONT_FACE: &str = "Microsoft YaHei";

/// Colours used by the search panel and its native EDIT overlay. The legacy
/// PyQt window drew black text straight over the wallpaper, so both themes
/// share the same ink colour.
pub struct PanelPalette {
    pub fg: u32,
    pub placeholder: u32,
}

impl PanelPalette {
    pub fn new(_dark: bool) -> Self {
        Self { fg: 0xFF00_0000, placeholder: 0x9900_0000 }
    }
}

/// COLORREF (0x00BBGGRR) matching an ARGB colour, used for the native EDIT.
pub fn colorref(color: u32) -> u32 {
    ((color & 0xFF) << 16) | (color & 0xFF00) | ((color >> 16) & 0xFF)
}

pub fn face_ui() -> Vec<u16> {
    ui::wide(PANEL_FONT_FACE)
}

pub struct PanelPaintData<'a> {
    pub dark: bool,
    pub engines: &'a [SearchEngine],
    pub icons: &'a mut EngineIcons,
    pub assets_dir: &'a Path,
    pub query: &'a str,
    pub visible: &'a [usize],
    pub current: usize,
    /// Only highlight `current` after the user actually moved with arrow keys.
    pub nav_active: bool,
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

/// Paints the panel in the legacy `search.py` style: no input bar, just the
/// wallpaper, a 1 px divider under the borderless search box and a single
/// column list of engines (40 px icon, 20 px name, 70 px rows).
pub fn paint_panel(graphics: *mut GpGraphics, layout: &PanelLayout, data: &mut PanelPaintData) {
    let palette = PanelPalette::new(data.dark);
    let scale = layout.scale;
    let face = face_ui();

    // Input text (preview only; the real window uses the native EDIT).
    if data.draw_input_text {
        let size = px(scale, 27);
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

    // Thin divider under the search box.
    let divider_height = px(scale, 1).max(1);
    ui::fill_rect(
        graphics, layout.grid.left, layout.divider_y, layout.grid.right,
        layout.divider_y + divider_height, 0x3300_0000,
    );

    // Engine list (clipped to the viewport).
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
        let top = layout.grid.top + px(scale, 24);
        let rect = RECT {
            left: layout.grid.left + px(scale, 50),
            top,
            right: layout.grid.right - px(scale, 50),
            bottom: (top + px(scale, 48)).min(layout.grid.bottom),
        };
        draw_text(
            graphics, &face, px(scale, 16), false, message, rect,
            0xCC00_0000, StringAlignmentNear, StringAlignmentCenter, true,
        );
    } else {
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
            let is_current = data.nav_active && vis == data.current;
            let is_hover = data.hover == Some(vis);
            // Same overlays as the legacy window: hover rgba(0,0,0,0.1),
            // multi-select rgba(0,0,0,0.3); the current row gets a softer
            // highlight so keyboard navigation stays visible.
            let overlay = if is_selected {
                Some(0x4D00_0000u32)
            } else if is_current {
                Some(0x2E00_0000u32)
            } else if is_hover {
                Some(0x1A00_0000u32)
            } else {
                None
            };
            if let Some(color) = overlay {
                ui::fill_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, color);
            }

            let icon_left = rect.left + px(scale, 50);
            let icon_top = rect.top + (rect.bottom - rect.top - layout.icon_px) / 2;
            let icon_rect = RECT {
                left: icon_left,
                top: icon_top,
                right: icon_left + layout.icon_px,
                bottom: icon_top + layout.icon_px,
            };
            let icon_reference = engine.icon.clone();
            let drawn = match icon_reference.as_deref() {
                Some(reference) => data
                    .icons
                    .get(data.assets_dir, reference, layout.icon_px, layout.icon_radius),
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

            let text_left = icon_left + layout.icon_px + px(scale, 10);
            let text_right = rect.right - px(scale, 50);
            if text_right > text_left + px(scale, 16) {
                // Centre the label's visible ink on the icon's own vertical
                // band. GDI+'s plain vertical centring uses the font line box,
                // which puts Latin lower-case, capitals and CJK on different
                // axes; measuring the ink keeps every name on the icon centre.
                unsafe {
                    ui::draw_text_ink_center(
                        graphics, &face, px(scale, 20), false, &engine.name,
                        RectF {
                            X: text_left as f32,
                            Y: icon_rect.top as f32,
                            Width: (text_right - text_left).max(1) as f32,
                            Height: (icon_rect.bottom - icon_rect.top).max(1) as f32,
                        },
                        palette.fg, true,
                    );
                }
            }
        }
    }
    unsafe { GdipRestoreGraphics(graphics, saved); }
    // No scrollbar is drawn: the panel keeps mouse-wheel / arrow-key scrolling
    // but the engine rows stay free of any right-edge overlay.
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
                        set_quality(graphics);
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
    let shadow_on = shadow_enabled(settings);
    let shadow_y = px(scale, settings.panel.shadow_y.max(0)) as f32;
    let spread = ((settings.panel.shadow_blur.max(1) as f32 * scale).max(1.0) * 2.6).max(1.0);
    let shadow_opacity = settings.panel.shadow_opacity.clamp(0, 100) as f32 / 100.0;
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
            let shadow_alpha = if shadow_on {
                (shadow_opacity * falloff * 255.0).round().clamp(0.0, 255.0) as u32
            } else {
                0
            };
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

pub(crate) fn set_quality(graphics: *mut GpGraphics) {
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
    fn window_background_shadow_is_configurable() {
        let token = start_gdiplus();
        let mut settings = SearchSettings::default();
        settings.wallpaper.image = None;
        settings.panel.dim = 0;
        let assets = std::env::temp_dir();
        let (width, height, pad) = (400, 280, 30);
        let alpha_at = |settings: &SearchSettings| {
            let pixels = build_window_background(width, height, pad, 1.0, settings, &assets, false);
            let x = pad + width / 2;
            let y = pad + height + 6;
            pixels[((y * (width + pad * 2) + x) * 4 + 3) as usize]
        };
        let normal = alpha_at(&settings);
        assert!(normal > 0, "default shadow must be visible");

        settings.panel.shadow = false;
        assert_eq!(alpha_at(&settings), 0, "disabled shadow leaves no pixels");

        settings.panel.shadow = true;
        settings.panel.shadow_opacity = 10;
        let faint = alpha_at(&settings);
        assert!(faint > 0 && faint < normal, "opacity changes shadow strength");

        settings.panel.shadow_opacity = 36;
        settings.panel.shadow_y = 0;
        settings.panel.shadow_blur = 4;
        let tight = alpha_at(&settings);
        assert!(tight < normal, "smaller blur shortens the shadow");
        stop_gdiplus(token);
    }

    #[test]
    fn panel_painting_draws_divider_rows_overlays_and_icons() {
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
            nav_active: true,
            selected: &selected,
            hover: Some(2),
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

        // Divider under the search box: 1 px rgba(0,0,0,0.2) line.
        let divider = pixel(layout.grid.left + 5, layout.divider_y);
        assert!((45..=60).contains(&(divider[3] as i32)), "divider alpha {}", divider[3]);

        // Row 0 (current): soft overlay; row 1 (selected): stronger overlay;
        // row 2 (hover): light overlay; row 3: untouched background.
        let row_alpha = |index: usize| {
            let row = layout.tile_rect(index, 0);
            pixel(row.left + 8, (row.top + row.bottom) / 2)[3]
        };
        assert!(row_alpha(0) > row_alpha(2) && row_alpha(2) > row_alpha(3));
        assert_eq!(row_alpha(3), 0);
        assert!(row_alpha(1) > row_alpha(0));

        // Missing icon files fall back to the coloured letter placeholder, so
        // the icon centre stays opaque.
        let row0 = layout.tile_rect(0, 0);
        let icon_center = pixel(row0.left + 50 + 20, (row0.top + row0.bottom) / 2);
        assert_eq!(icon_center[3], 255);

        // Engine names are painted to the right of the icon.
        let mut text_pixels = 0;
        for y in row0.top..row0.bottom {
            for x in row0.left + 105..row0.right - 50 {
                if pixel(x, y)[3] > 200 {
                    text_pixels += 1;
                }
            }
        }
        assert!(text_pixels > 20, "engine name should be drawn, saw {text_pixels} opaque pixels");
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
            nav_active: false,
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
        let divider = ((layout.divider_y * width + layout.grid.left + 5) as usize) * 4;
        assert!((45..=60).contains(&(pixels[divider + 3] as i32)));
        let mut message_pixels = 0;
        for y in layout.grid.top..layout.grid.bottom.min(layout.grid.top + 80) {
            for x in layout.grid.left + 50..layout.grid.right - 50 {
                let index = ((y * width + x) as usize) * 4;
                if pixels[index + 3] > 100 {
                    message_pixels += 1;
                }
            }
        }
        assert!(message_pixels > 20, "empty state message should be drawn");
        stop_gdiplus(token);
    }

    #[test]
    fn ink_centred_text_aligns_cjk_and_latin_on_the_same_axis() {
        let token = start_gdiplus();
        let (width, height) = (320, 120);
        let face = face_ui();
        let band_top = 40i32;
        let band_h = 40i32;
        let target_center = band_top + band_h / 2;
        let ink_center_for = |text: &str| -> f32 {
            let pixels = vec![0u8; (width as usize) * (height as usize) * 4];
            let mut bitmap: *mut GpBitmap = null_mut();
            assert_eq!(
                unsafe { GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap) },
                0
            );
            let image = bitmap as *mut GpImage;
            let mut graphics: *mut GpGraphics = null_mut();
            assert_eq!(unsafe { GdipGetImageGraphicsContext(image, &mut graphics) }, 0);
            unsafe {
                ui::draw_text_ink_center(
                    graphics, &face, 20, false, text,
                    RectF { X: 10.0, Y: band_top as f32, Width: 280.0, Height: band_h as f32 },
                    0xFF00_0000, false,
                );
                GdipDeleteGraphics(graphics);
                GdipDisposeImage(image);
            }
            let mut min_y = height;
            let mut max_y = -1i32;
            for y in 0..height {
                for x in 0..width {
                    if pixels[((y * width + x) as usize) * 4 + 3] > 100 {
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            assert!(max_y >= min_y, "text '{text}' produced no pixels");
            (min_y + max_y) as f32 / 2.0
        };
        // CJK glyphs and Latin lower-case have very different ink boxes; after
        // ink centring both must sit on the same axis, near the band centre.
        let cjk = ink_center_for("知乎");
        let latin = ink_center_for("bilibili");
        assert!((cjk - target_center as f32).abs() <= 2.0, "CJK ink centre {cjk} off {target_center}");
        assert!((latin - target_center as f32).abs() <= 2.0, "Latin ink centre {latin} off {target_center}");
        assert!((cjk - latin).abs() <= 2.0, "CJK {cjk} and Latin {latin} not aligned");
        stop_gdiplus(token);
    }
}
