use std::collections::{HashMap, VecDeque};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::GdiPlus::{
    CompositingQualityHighQuality, GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage,
    GdipDrawImageRectRectI, GdipGetImageGraphicsContext, GdipGraphicsClear,
    GdipSetCompositingQuality, GdipSetInterpolationMode, GdipSetPixelOffsetMode,
    GdipSetSmoothingMode, GpBitmap, GpGraphics, GpImage, InterpolationModeHighQualityBicubic,
    PixelOffsetModeNone, SmoothingModeAntiAlias, UnitPixel,
};

use super::ImageOpacity;
use crate::shell_icons::ShellIcon;

const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;
const CACHE_LIMIT: usize = 192;
const CACHE_BUDGET_BYTES: usize = 6 * 1024 * 1024;

/// The icon pre-scaled to the size it occupies on screen, with the tile's
/// rounded corners cut into its alpha. GDI+ clips paths without anti-aliasing
/// (a clipped corner only ever has 0 or 255 alpha), so the corners are masked
/// with a coverage ramp instead. Drawing the layer is then an ordinary image
/// draw, which keeps the hover zoom a plain world transform.
/// `_pixels` backs the GDI+ bitmap and must outlive it.
pub(super) struct IconLayer {
    image: *mut GpImage,
    width: i32,
    height: i32,
    _pixels: Vec<u8>,
}

impl IconLayer {
    pub(super) fn image(&self) -> *mut GpImage {
        self.image
    }

    pub(super) fn width(&self) -> i32 {
        self.width
    }

    pub(super) fn height(&self) -> i32 {
        self.height
    }

    fn bytes(&self) -> usize {
        self._pixels.len()
    }
}

impl Drop for IconLayer {
    fn drop(&mut self) {
        if !self.image.is_null() {
            unsafe { GdipDisposeImage(self.image) };
            self.image = null_mut();
        }
    }
}

#[derive(Default)]
pub(super) struct IconLayerCache {
    entries: HashMap<String, IconLayer>,
    order: VecDeque<String>,
    bytes: usize,
}

impl IconLayerCache {
    pub(super) fn get(&mut self, key: &str) -> Option<(*mut GpImage, i32, i32)> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.order.retain(|entry| entry != key);
        self.order.push_back(key.to_string());
        self.entries
            .get(key)
            .map(|layer| (layer.image, layer.width, layer.height))
    }

    pub(super) fn insert(&mut self, key: String, layer: IconLayer) {
        if let Some(previous) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(previous.bytes());
            self.order.retain(|entry| entry != &key);
        }
        self.bytes += layer.bytes();
        self.order.push_back(key.clone());
        self.entries.insert(key, layer);
        while self.entries.len() > CACHE_LIMIT
            || (self.bytes > CACHE_BUDGET_BYTES && self.entries.len() > 1)
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(previous) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(previous.bytes());
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.bytes = 0;
    }
}

/// Scales the icon into a destination-sized layer with high quality filtering,
/// bakes in the configured opacity and cuts the tile's rounded corners.
pub(super) fn render(
    icon: ShellIcon,
    dest: RECT,
    tile: RECT,
    radius: i32,
    opacity: &ImageOpacity,
) -> Option<IconLayer> {
    if icon.image.is_null() || icon.width <= 0 || icon.height <= 0 {
        return None;
    }
    let width = (dest.right - dest.left).max(1);
    let height = (dest.bottom - dest.top).max(1);
    let stride = width.checked_mul(4)?;
    let length = (stride as usize).checked_mul(height as usize)?;
    let mut pixels = vec![0u8; length];

    let mut bitmap: *mut GpBitmap = null_mut();
    if unsafe {
        GdipCreateBitmapFromScan0(width, height, stride, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap)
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
    unsafe {
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
        GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
        GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        GdipGraphicsClear(graphics, 0);
        GdipDrawImageRectRectI(graphics, icon.image, 0, 0, width, height, 0, 0, icon.width,
            icon.height, UnitPixel, opacity.0 as _, 0, null_mut());
        GdipDeleteGraphics(graphics);
    }
    cut_rounded_corners(&mut pixels, width, height, dest, tile, radius);
    Some(IconLayer { image, width, height, _pixels: pixels })
}

/// Multiplies the premultiplied layer by the tile's rounded-rect coverage. The
/// signed distance to the rounded rect gives a one pixel anti-aliasing ramp,
/// which is the same shape GDI+ fills for the tile background.
fn cut_rounded_corners(pixels: &mut [u8], width: i32, height: i32, dest: RECT, tile: RECT, radius: i32) {
    let half_width = (tile.right - tile.left) as f32 / 2.0;
    let half_height = (tile.bottom - tile.top) as f32 / 2.0;
    let radius = (radius.max(0) as f32).min(half_width).min(half_height);
    if radius <= 0.0 {
        return;
    }
    let center_x = (tile.left + tile.right) as f32 / 2.0;
    let center_y = (tile.top + tile.bottom) as f32 / 2.0;
    let inner_x = half_width - radius;
    let inner_y = half_height - radius;
    for y in 0..height {
        let point_y = (dest.top + y) as f32 + 0.5;
        let offset_y = (point_y - center_y).abs() - inner_y;
        for x in 0..width {
            let point_x = (dest.left + x) as f32 + 0.5;
            let offset_x = (point_x - center_x).abs() - inner_x;
            let outside = offset_x.max(0.0).hypot(offset_y.max(0.0));
            let inside = offset_x.max(offset_y).min(0.0);
            let coverage = (0.5 - (outside + inside - radius)).clamp(0.0, 1.0);
            if coverage >= 1.0 {
                continue;
            }
            let index = ((y * width + x) * 4) as usize;
            if coverage <= 0.0 {
                pixels[index..index + 4].fill(0);
                continue;
            }
            // Premultiplied pixels scale all four channels by the coverage.
            let alpha = (coverage * 255.0).round() as u32;
            for channel in 0..4 {
                pixels[index + channel] = ((pixels[index + channel] as u32 * alpha + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::GdiPlus::{
        GdiplusStartup, GdiplusStartupInput, GdiplusStartupOutput,
    };

    fn start_gdiplus() {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut output: GdiplusStartupOutput = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { GdiplusStartup(&mut token, &input, &mut output) }, 0);
        // Startup tokens are reference counted; keeping this one alive stops a
        // parallel test that owns a LauncherUi from shutting GDI+ down.
        std::mem::forget(token);
    }

    fn opaque_icon(size: i32) -> (ShellIcon, Vec<u8>) {
        let pixels = vec![255u8; (size * size * 4) as usize];
        let mut bitmap: *mut GpBitmap = null_mut();
        assert_eq!(unsafe {
            GdipCreateBitmapFromScan0(size, size, size * 4, PIXEL_FORMAT_PARGB, pixels.as_ptr(), &mut bitmap)
        }, 0);
        assert!(!bitmap.is_null());
        (ShellIcon { image: bitmap as *mut GpImage, width: size, height: size }, pixels)
    }

    fn tile_rect(size: i32) -> RECT {
        RECT { left: 0, top: 0, right: size, bottom: size }
    }

    fn alpha_at(layer: &IconLayer, x: i32, y: i32) -> u8 {
        layer._pixels[((y * layer.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn rounded_corners_keep_an_anti_aliased_edge() {
        start_gdiplus();
        let size = 60;
        let tile = tile_rect(size);
        let (icon, _pixels) = opaque_icon(size);
        let layer = render(icon, tile, tile, 16, &ImageOpacity(null_mut())).expect("icon layer");
        assert_eq!(alpha_at(&layer, 0, 0), 0, "the rounded corner must be transparent");
        assert_eq!(alpha_at(&layer, size - 1, size - 1), 0);
        assert_eq!(alpha_at(&layer, size / 2, size / 2), 255, "the icon body stays opaque");
        let mut partial = 0;
        for y in 0..size {
            for x in 0..size {
                let alpha = alpha_at(&layer, x, y);
                if alpha > 0 && alpha < 255 {
                    partial += 1;
                }
            }
        }
        // A clip path only produces 0 and 255; the ramp proves the corner is
        // anti-aliased instead of stair-stepped.
        assert!(partial >= 24, "expected an anti-aliased corner ramp, saw {partial} partial pixels");
        unsafe { GdipDisposeImage(icon.image) };
    }

    #[test]
    fn corners_are_left_alone_when_the_icon_clears_them() {
        start_gdiplus();
        let size = 60;
        let tile = tile_rect(size);
        let (icon, _pixels) = opaque_icon(20);
        let dest = RECT { left: 20, top: 20, right: 40, bottom: 40 };
        let layer = render(icon, dest, tile, 16, &ImageOpacity(null_mut())).expect("icon layer");
        assert_eq!((layer.width(), layer.height()), (20, 20));
        for y in 0..20 {
            for x in 0..20 {
                assert_eq!(alpha_at(&layer, x, y), 255, "an inset icon stays inside the rounded tile");
            }
        }
        unsafe { GdipDisposeImage(icon.image) };
    }

    #[test]
    fn cache_reuses_layers_and_accounts_for_their_bytes() {
        start_gdiplus();
        let size = 24;
        let tile = tile_rect(size);
        let (icon, _pixels) = opaque_icon(size);
        let mut cache = IconLayerCache::default();
        let first = render(icon, tile, tile, 6, &ImageOpacity(null_mut())).expect("icon layer");
        let pointer = first.image();
        cache.insert("icon".to_string(), first);
        assert_eq!(cache.get("icon").map(|entry| entry.0), Some(pointer));
        assert!(cache.bytes > 0);

        let second = render(icon, tile, tile, 6, &ImageOpacity(null_mut())).expect("icon layer");
        cache.insert("icon".to_string(), second);
        assert_eq!(cache.entries.len(), 1, "re-inserting a key must replace it");
        assert!(cache.bytes <= CACHE_BUDGET_BYTES);

        cache.clear();
        assert_eq!(cache.entries.len(), 0);
        assert_eq!(cache.bytes, 0);
        unsafe { GdipDisposeImage(icon.image) };
    }
}
