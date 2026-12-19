use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Graphics::GdiPlus::{
    CompositingQualityHighQuality, GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0,
    GdipDeleteGraphics, GdipDisposeImage, GdipDrawImageRectRectI, GdipGetImageGraphicsContext,
    GdipGetImageHeight, GdipGetImageWidth, GdipGraphicsClear, GdipSetCompositingQuality,
    GdipSetInterpolationMode, GdipSetPixelOffsetMode, GdipSetSmoothingMode, GpBitmap, GpGraphics,
    GpImage, InterpolationModeHighQualityBicubic, PixelOffsetModeNone, SmoothingModeAntiAlias,
    UnitPixel,
};

use crate::svg_icons;

const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;
const CACHE_LIMIT: usize = 128;
const SVG_RENDER_PX: u32 = 256;

/// A square, anti-aliased rounded icon ready to be drawn by GDI+.
pub struct RoundedIcon {
    image: *mut GpImage,
    _pixels: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

impl RoundedIcon {
    pub fn image(&self) -> *mut GpImage {
        self.image
    }
}

impl Drop for RoundedIcon {
    fn drop(&mut self) {
        if !self.image.is_null() {
            unsafe { GdipDisposeImage(self.image) };
            self.image = null_mut();
        }
    }
}

/// Multiplies the premultiplied PARGB buffer by a rounded-rectangle coverage
/// mask. The signed distance gives a one pixel anti-aliasing ramp, matching the
/// launcher's icon layer (`ui/icon_layer.rs`).
pub fn apply_rounded_mask(pixels: &mut [u8], width: i32, height: i32, radius: f32) {
    if width <= 0 || height <= 0 || radius <= 0.0 {
        return;
    }
    let half_width = width as f32 / 2.0;
    let half_height = height as f32 / 2.0;
    let radius = radius.min(half_width).min(half_height);
    if radius <= 0.0 {
        return;
    }
    let inner_x = half_width - radius;
    let inner_y = half_height - radius;
    for y in 0..height {
        let offset_y = (y as f32 + 0.5 - half_height).abs() - inner_y;
        for x in 0..width {
            let offset_x = (x as f32 + 0.5 - half_width).abs() - inner_x;
            let outside = offset_x.max(0.0).hypot(offset_y.max(0.0));
            let inside = offset_x.max(offset_y).min(0.0);
            let coverage = (0.5 - (outside + inside - radius)).clamp(0.0, 1.0);
            if coverage >= 1.0 {
                continue;
            }
            let index = ((y * width + x) * 4) as usize;
            if index + 4 > pixels.len() {
                return;
            }
            if coverage <= 0.0 {
                pixels[index..index + 4].fill(0);
                continue;
            }
            let alpha = (coverage * 255.0).round() as u32;
            for channel in 0..4 {
                pixels[index + channel] =
                    ((pixels[index + channel] as u32 * alpha + 127) / 255) as u8;
            }
        }
    }
}

/// Cache of rounded engine icons keyed by `(reference, target_px, radius)`.
#[derive(Default)]
pub struct EngineIcons {
    entries: HashMap<String, Box<RoundedIcon>>,
    order: VecDeque<String>,
}

impl EngineIcons {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    /// Returns a stable pointer to the cached icon, loading it on first use.
    /// `None` means the file is missing or undecodable; callers draw the
    /// letter placeholder instead.
    pub fn get(
        &mut self,
        assets_dir: &Path,
        reference: &str,
        target_px: i32,
        radius: i32,
    ) -> Option<*const RoundedIcon> {
        let target_px = target_px.clamp(12, 256);
        let radius = radius.clamp(0, target_px / 2);
        let key = format!("{reference}|{target_px}|{radius}");
        if self.entries.contains_key(&key) {
            self.order.retain(|entry| entry != &key);
            self.order.push_back(key.clone());
            return self.entries.get(&key).map(|icon| icon.as_ref() as *const RoundedIcon);
        }
        let icon = load_rounded_icon(assets_dir, reference, target_px, radius)?;
        let boxed = Box::new(icon);
        let pointer = boxed.as_ref() as *const RoundedIcon;
        self.entries.insert(key.clone(), boxed);
        self.order.push_back(key);
        while self.order.len() > CACHE_LIMIT {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        Some(pointer)
    }
}

fn load_rounded_icon(
    assets_dir: &Path,
    reference: &str,
    target_px: i32,
    radius: i32,
) -> Option<RoundedIcon> {
    let relative = Path::new(reference);
    let path = if relative.is_absolute() {
        relative.to_path_buf()
    } else {
        assets_dir.join(relative)
    };
    if !path.is_file() {
        return None;
    }
    if svg_icons::has_svg_extension(&path) {
        let bitmap = svg_icons::render_bitmap_file(&path, SVG_RENDER_PX).ok()?;
        return render_scaled(
            bitmap.pixels.as_ptr(),
            bitmap.width as i32,
            bitmap.height as i32,
            target_px,
            radius,
        );
    }
    let wide_path = crate::ui::wide(&path.to_string_lossy());
    let mut source: *mut GpBitmap = null_mut();
    if unsafe { GdipCreateBitmapFromFile(wide_path.as_ptr(), &mut source) } != 0
        || source.is_null()
    {
        return None;
    }
    let image = source as *mut GpImage;
    let mut width = 0u32;
    let mut height = 0u32;
    unsafe {
        GdipGetImageWidth(image, &mut width);
        GdipGetImageHeight(image, &mut height);
    }
    let width = width as i32;
    let height = height as i32;
    let result = if width > 0 && height > 0 {
        render_scaled_from_image(image, width, height, target_px, radius)
    } else {
        None
    };
    unsafe { GdipDisposeImage(image) };
    result
}

fn render_scaled(
    source_pixels: *const u8,
    source_w: i32,
    source_h: i32,
    target_px: i32,
    radius: i32,
) -> Option<RoundedIcon> {
    let mut source_bitmap: *mut GpBitmap = null_mut();
    if unsafe {
        GdipCreateBitmapFromScan0(
            source_w,
            source_h,
            source_w * 4,
            PIXEL_FORMAT_PARGB,
            source_pixels,
            &mut source_bitmap,
        )
    } != 0
        || source_bitmap.is_null()
    {
        return None;
    }
    let result = render_scaled_from_image(
        source_bitmap as *mut GpImage,
        source_w,
        source_h,
        target_px,
        radius,
    );
    unsafe { GdipDisposeImage(source_bitmap as *mut GpImage) };
    result
}

fn render_scaled_from_image(
    source: *mut GpImage,
    source_w: i32,
    source_h: i32,
    target_px: i32,
    radius: i32,
) -> Option<RoundedIcon> {
    let size = target_px.max(1);
    let stride = size.checked_mul(4)?;
    let length = (stride as usize).checked_mul(size as usize)?;
    let mut pixels = vec![0u8; length];

    let mut bitmap: *mut GpBitmap = null_mut();
    if unsafe {
        GdipCreateBitmapFromScan0(size, size, stride, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap)
    } != 0
        || bitmap.is_null()
    {
        return None;
    }
    let image = bitmap as *mut GpImage;
    let mut graphics: *mut GpGraphics = null_mut();
    if unsafe { GdipGetImageGraphicsContext(image, &mut graphics) } != 0 || graphics.is_null() {
        unsafe { GdipDisposeImage(image) };
        return None;
    }
    // Keep the icon's aspect ratio inside the square tile.
    let scale = (size as f32 / source_w.max(1) as f32).min(size as f32 / source_h.max(1) as f32);
    let draw_w = (source_w as f32 * scale).round().max(1.0) as i32;
    let draw_h = (source_h as f32 * scale).round().max(1.0) as i32;
    let draw_x = (size - draw_w) / 2;
    let draw_y = (size - draw_h) / 2;
    unsafe {
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
        GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
        GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        GdipGraphicsClear(graphics, 0);
        GdipDrawImageRectRectI(
            graphics,
            source,
            draw_x,
            draw_y,
            draw_w,
            draw_h,
            0,
            0,
            source_w,
            source_h,
            UnitPixel,
            null(),
            0,
            null_mut(),
        );
        GdipDeleteGraphics(graphics);
    }
    unsafe { GdipDisposeImage(image) };

    apply_rounded_mask(&mut pixels, size, size, radius as f32);

    let mut final_bitmap: *mut GpBitmap = null_mut();
    if unsafe {
        GdipCreateBitmapFromScan0(size, size, stride, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut final_bitmap)
    } != 0
        || final_bitmap.is_null()
    {
        return None;
    }
    Some(RoundedIcon {
        image: final_bitmap as *mut GpImage,
        _pixels: pixels,
        width: size,
        height: size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_mask_keeps_corners_clear_with_an_anti_aliased_edge() {
        let size = 60;
        let mut pixels = vec![255u8; (size * size * 4) as usize];
        apply_rounded_mask(&mut pixels, size, size, 16.0);
        let alpha = |x: i32, y: i32| pixels[((y * size + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(size - 1, size - 1), 0);
        assert_eq!(alpha(size / 2, size / 2), 255);
        let mut partial = 0;
        for y in 0..size {
            for x in 0..size {
                let value = alpha(x, y);
                if value > 0 && value < 255 {
                    partial += 1;
                }
            }
        }
        assert!(partial >= 24, "expected anti-aliased corner ramp, saw {partial}");
        // Zero radius leaves the buffer untouched.
        let mut square = vec![255u8; (8 * 8 * 4) as usize];
        apply_rounded_mask(&mut square, 8, 8, 0.0);
        assert_eq!(square[3], 255);
    }
}
