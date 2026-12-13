use std::fs;
use std::path::Path;

use resvg::{tiny_skia, usvg};

/// Custom icons are small; a larger file is almost never an icon.
pub const MAX_SVG_BYTES: u64 = 4 * 1024 * 1024;
/// Rendered edges stay inside the icon cache buckets so results stay reusable.
pub const MIN_RENDER_PX: u32 = 16;
pub const MAX_RENDER_PX: u32 = 512;

/// Premultiplied BGRA bitmap, the layout GDI+ expects for `PixelFormat32bppPARGB`.
pub struct SvgBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Vector icons take the renderer path; everything else is a bitmap.
pub fn has_svg_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("svg"))
}

/// Parses a candidate icon before it is imported, so broken SVG is reported early.
pub fn validate_file(path: &Path) -> Result<(), String> {
    let bytes = read_svg_file(path)?;
    parse(&bytes).map(|_| ())
}

pub fn render_bitmap_file(path: &Path, target_px: u32) -> Result<SvgBitmap, String> {
    let bytes = read_svg_file(path)?;
    render_bitmap(&bytes, target_px)
}

pub fn render_bitmap(bytes: &[u8], target_px: u32) -> Result<SvgBitmap, String> {
    let tree = parse(bytes)?;
    let pixmap = render_pixmap(&tree, target_px)?;
    let mut pixels = pixmap.data().to_vec();
    // tiny-skia renders premultiplied RGBA; GDI+ wants premultiplied BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(SvgBitmap {
        width: pixmap.width(),
        height: pixmap.height(),
        pixels,
    })
}

pub fn render_png(bytes: &[u8], target_px: u32, destination: &Path) -> Result<(), String> {
    let tree = parse(bytes)?;
    let pixmap = render_pixmap(&tree, target_px)?;
    pixmap
        .save_png(destination)
        .map_err(|error| format!("保存 SVG 图标失败：{error}"))
}

fn parse(bytes: &[u8]) -> Result<usvg::Tree, String> {
    let mut options = usvg::Options::default();
    // Icons that draw `<text>` need real fonts. Scanning the system font database is
    // slow, so it is loaded once and only when the source actually contains text.
    if bytes.windows(5).any(|window| window == b"<text") {
        options.fontdb = system_fonts();
    }
    usvg::Tree::from_data(bytes, &options).map_err(|error| format!("SVG 解析失败：{error}"))
}

fn system_fonts() -> std::sync::Arc<usvg::fontdb::Database> {
    static FONTS: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> =
        std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut database = usvg::fontdb::Database::new();
            database.load_system_fonts();
            std::sync::Arc::new(database)
        })
        .clone()
}

fn render_pixmap(tree: &usvg::Tree, target_px: u32) -> Result<tiny_skia::Pixmap, String> {
    let size = tree.size();
    let source_width = size.width().max(1.0);
    let source_height = size.height().max(1.0);
    let target = target_px.clamp(MIN_RENDER_PX, MAX_RENDER_PX) as f32;
    // Keep the aspect ratio: the longest edge fills the requested size.
    let scale = target / source_width.max(source_height);
    let width = (source_width * scale).round().max(1.0) as u32;
    let height = (source_height * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "无法创建 SVG 渲染画布".to_string())?;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

fn read_svg_file(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("读取 SVG 图标失败：{error}"))?;
    if !metadata.is_file() {
        return Err("SVG 图标路径不是文件".to_string());
    }
    if metadata.len() == 0 {
        return Err("SVG 图标文件为空".to_string());
    }
    if metadata.len() > MAX_SVG_BYTES {
        return Err("SVG 图标文件超过 4 MB".to_string());
    }
    fs::read(path).map_err(|error| format!("读取 SVG 图标失败：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#ff0000"/></svg>"##;
    const WIDE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><rect width="64" height="32" fill="#00ff00"/></svg>"##;

    #[test]
    fn renders_square_svg_at_requested_size_as_premultiplied_bgra() {
        let bitmap = render_bitmap(SQUARE, 96).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (96, 96));
        assert_eq!(bitmap.pixels.len(), 96 * 96 * 4);
        let center = &bitmap.pixels[(48 * 96 + 48) * 4..][..4];
        // Opaque red is stored as B, G, R, A so GDI+ reads it correctly.
        assert_eq!(center, [0u8, 0, 255, 255].as_slice());
    }

    #[test]
    fn keeps_aspect_ratio_for_wide_svg() {
        let bitmap = render_bitmap(WIDE, 96).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (96, 48));
    }

    #[test]
    fn clamps_render_size_to_supported_range() {
        assert_eq!(render_bitmap(SQUARE, 1).unwrap().width, MIN_RENDER_PX);
        assert_eq!(render_bitmap(SQUARE, 4096).unwrap().width, MAX_RENDER_PX);
    }

    #[test]
    fn rejects_content_that_is_not_svg() {
        assert!(parse(SQUARE).is_ok());
        assert!(parse(b"\x89PNG\r\n\x1a\n").is_err());
        assert!(parse(b"").is_err());
    }

    #[test]
    fn detects_svg_extension_case_insensitively() {
        assert!(has_svg_extension(Path::new("icons/logo.svg")));
        assert!(has_svg_extension(Path::new("icons/logo.SVG")));
        assert!(!has_svg_extension(Path::new("icons/logo.png")));
        assert!(!has_svg_extension(Path::new("icons/logo")));
    }

    #[test]
    fn writes_png_with_the_same_aspect_ratio() {
        let destination = std::env::temp_dir().join("wind-svg-icon-wide.png");
        render_png(WIDE, 128, &destination).unwrap();
        let bytes = fs::read(&destination).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
        assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 128);
        assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 64);
        let _ = fs::remove_file(destination);
    }
}
