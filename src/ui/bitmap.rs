use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ,
};
use windows_sys::Win32::Graphics::GdiPlus::{GdipGetDC, GdipReleaseDC, GpGraphics};

/// Top-down BGRA storage shared with GDI+ only while capturing a page. Native
/// AlphaBlend can then composite sparse areas without GDI+ color matrices.
pub(crate) struct Bitmap {
    pub(crate) hdc: HDC,
    bitmap: HGDIOBJ,
    previous: HGDIOBJ,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) bits: *mut u8,
}

impl Bitmap {
    pub(crate) fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 { return None; }
        let bytes = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        width.checked_mul(4)?;
        unsafe {
            let mut bitmap = Self { hdc: CreateCompatibleDC(null_mut()), bitmap: null_mut(),
                previous: null_mut(), width, height, bits: null_mut() };
            if bitmap.hdc.is_null() { return None; }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            bitmap.bitmap = CreateDIBSection(bitmap.hdc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.bitmap.is_null() || bits.is_null() { return None; }
            bitmap.bits = bits as *mut u8;
            bitmap.previous = SelectObject(bitmap.hdc, bitmap.bitmap);
            if bitmap.previous.is_null() { return None; }
            std::ptr::write_bytes(bitmap.bits, 0, bytes);
            Some(bitmap)
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() { SelectObject(self.hdc, self.previous); }
            if !self.bitmap.is_null() { DeleteObject(self.bitmap); }
            if !self.hdc.is_null() { DeleteDC(self.hdc); }
        }
    }
}

pub(crate) struct GraphicsDc {
    graphics: *mut GpGraphics,
    pub(crate) hdc: HDC,
}

impl GraphicsDc {
    pub(crate) fn new(graphics: *mut GpGraphics) -> Option<Self> {
        let mut hdc = null_mut();
        if unsafe { GdipGetDC(graphics, &mut hdc) } != 0 || hdc.is_null() { return None; }
        Some(Self { graphics, hdc })
    }
}

impl Drop for GraphicsDc {
    fn drop(&mut self) { unsafe { GdipReleaseDC(self.graphics, self.hdc); } }
}
