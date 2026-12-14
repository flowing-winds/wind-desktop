//! Turns `assets/app-icon.svg` into the resources the exe carries.
//!
//! The SVG is the single source of truth for the application icon: every build
//! rasterises it into a multi-resolution ICO and hands that ICO plus the
//! manifest to the Windows resource compiler. Explorer, the window class and
//! the notification area then all read the same embedded resource, so the icon
//! never has to be generated at runtime or kept in sync by hand.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Sizes Windows asks for: list views, the notification area, Alt+Tab, the
/// taskbar and large shell tiles. 256 px is stored as 0 in the ICO directory,
/// which is what the format specifies.
const ICON_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
/// Frames up to this size stay raw bitmaps; 256 px is the only size the shell
/// documents for PNG compression, so the rest keeps the classic encoding.
const RAW_FRAME_MAX: u32 = 128;
const SOURCE_ICON: &str = "assets/app-icon.svg";
const MANIFEST: &str = "assets/wind-desktop.manifest";

fn main() {
    println!("cargo:rerun-if-changed={}", SOURCE_ICON);
    println!("cargo:rerun-if-changed={}", MANIFEST);
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("cargo always sets OUT_DIR"));
    let icon_path = out_dir.join("app-icon.ico");
    if let Err(error) = write_icon(&icon_path) {
        panic!("{error}");
    }

    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(
            icon_path
                .to_str()
                .expect("OUT_DIR stays inside the workspace and is valid UTF-8"),
        )
        .set_manifest_file(MANIFEST)
        .set("FileDescription", "Wind Desktop")
        .set("ProductName", "Wind Desktop")
        .set("OriginalFilename", "WindDesktop.exe");
    if let Err(error) = resource.compile() {
        panic!("编译 Windows 资源失败：{error}");
    }
}

/// Rasterises every size straight from the vector source, then packs the frames
/// into one ICO. Rendering each size separately keeps the wind symbol sharp
/// instead of letting the shell downscale a single 256 px frame.
fn write_icon(destination: &Path) -> Result<(), String> {
    let svg = fs::read(SOURCE_ICON).map_err(|error| format!("读取 {} 失败：{error}", SOURCE_ICON))?;
    let tree = resvg::usvg::Tree::from_data(&svg, &resvg::usvg::Options::default())
        .map_err(|error| format!("解析 {} 失败：{error}", SOURCE_ICON))?;

    let mut frames = Vec::with_capacity(ICON_SIZES.len());
    for size in ICON_SIZES {
        frames.push((size, render_frame(&tree, size)?));
    }

    fs::write(destination, assemble_ico(&frames))
        .map_err(|error| format!("写入 {} 失败：{error}", destination.display()))
}

fn render_frame(tree: &resvg::usvg::Tree, size: u32) -> Result<Vec<u8>, String> {
    let pixmap = render_pixmap(tree, size)?;
    if size <= RAW_FRAME_MAX {
        return Ok(raw_frame(&pixmap));
    }
    pixmap
        .encode_png()
        .map_err(|error| format!("编码 {size} px 图标失败：{error}"))
}

fn render_pixmap(tree: &resvg::usvg::Tree, size: u32) -> Result<resvg::tiny_skia::Pixmap, String> {
    let source = tree.size();
    let longest = source.width().max(source.height()).max(1.0);
    let scale = size as f32 / longest;
    let width = (source.width() * scale).round().max(1.0) as u32;
    let height = (source.height() * scale).round().max(1.0) as u32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| format!("无法为 {size} px 图标创建画布"))?;
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

/// One ICO frame as a 32-bit DIB: BITMAPINFOHEADER, the BGRA rows, then the
/// 1-bit AND mask. tiny-skia hands back premultiplied RGBA, so the colour
/// channels are divided by alpha on the way in.
fn raw_frame(pixmap: &resvg::tiny_skia::Pixmap) -> Vec<u8> {
    let width = pixmap.width() as usize;
    let height = pixmap.height() as usize;
    let mask_stride = (width + 31) / 32 * 4;
    let colour_bytes = width * height * 4;
    let mut frame = Vec::with_capacity(40 + colour_bytes + mask_stride * height);

    // The header height covers the colour rows plus the AND mask rows.
    frame.extend_from_slice(&40u32.to_le_bytes());
    frame.extend_from_slice(&(width as i32).to_le_bytes());
    frame.extend_from_slice(&((height * 2) as i32).to_le_bytes());
    frame.extend_from_slice(&1u16.to_le_bytes()); // colour planes
    frame.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    frame.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    frame.extend_from_slice(&(colour_bytes as u32).to_le_bytes());
    frame.extend_from_slice(&[0u8; 16]); // resolution, palette size, important colours

    let source = pixmap.data();
    let mut mask = vec![0u8; mask_stride * height];
    // ICO bitmaps are stored bottom-up, and so is the AND mask.
    for row in 0..height {
        let start = (height - 1 - row) * width * 4;
        for column in 0..width {
            let pixel = &source[start + column * 4..][..4];
            let alpha = pixel[3] as u32;
            let straight = |channel: u8| -> u8 {
                if alpha == 0 {
                    0
                } else {
                    ((channel as u32 * 255 + alpha / 2) / alpha).min(255) as u8
                }
            };
            frame.push(straight(pixel[2])); // blue
            frame.push(straight(pixel[1])); // green
            frame.push(straight(pixel[0])); // red
            frame.push(pixel[3]);
            // Consumers that ignore the alpha channel still get a clean edge.
            if alpha < 128 {
                mask[row * mask_stride + column / 8] |= 0x80 >> (column % 8);
            }
        }
    }

    frame.extend_from_slice(&mask);
    frame
}

/// ICONDIR + one ICONDIRENTRY per frame + the payloads.
fn assemble_ico(frames: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(6 + frames.len() * 16);
    bytes.extend_from_slice(&0u16.to_le_bytes()); // reserved
    bytes.extend_from_slice(&1u16.to_le_bytes()); // 1 = icon, 2 = cursor
    bytes.extend_from_slice(&(frames.len() as u16).to_le_bytes());

    // Every entry has to know its offset before the payload section starts.
    let mut offset = 6 + frames.len() * 16;
    for (size, payload) in frames {
        // The width and height fields are one byte each; 256 is written as 0.
        let dimension = if *size >= 256 { 0 } else { *size as u8 };
        bytes.push(dimension);
        bytes.push(dimension);
        bytes.push(0); // palette colours: unused by 32-bit frames
        bytes.push(0); // reserved
        bytes.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        bytes.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += payload.len();
    }

    for (_, payload) in frames {
        bytes.extend_from_slice(payload);
    }
    bytes
}
