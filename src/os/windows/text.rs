//! Pictures that Windows can draw into, and its text.
use crate::draw::{Canvas, Mask};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;

pub use windows::Win32::Graphics::Gdi::HFONT as Font;

pub fn font_number(f: Font) -> isize {
    f.0 as isize
}

pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    size: usize,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Surface> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp);
            Some(Surface { dc, bmp, old, bits: bits as *mut u32, size: (w * h) as usize })
        }
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.size) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Width and height of a text. With `wrap`, in lines of at most that width.
pub fn measure(text: &str, font: Font, wrap: Option<i32>) -> (i32, i32) {
    let mut t: Vec<u16> = text.encode_utf16().collect();
    if t.is_empty() {
        return (0, 0);
    }
    unsafe {
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, font);
        let mut r = RECT { right: wrap.unwrap_or(100_000), ..Default::default() };
        DrawTextW(dc, &mut t, &mut r, DT_CALCRECT | DT_NOPREFIX | if wrap.is_some() { DT_WORDBREAK } else { DT_SINGLELINE });
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        (r.right, r.bottom)
    }
}

/// Lets Windows write the text, white on black, to see where the ink goes.
pub fn write(text: &str, font: Font, wrap: Option<(i32, i32)>) -> Option<Mask> {
    let (w, h) = match wrap {
        Some(size) => size,
        None => measure(text, font, None),
    };
    let mut c = Canvas::new(w.clamp(1, 6000) + 2, h.clamp(1, 2000))?;
    c.clear();
    let mut t: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let old = SelectObject(c.surface.dc, font);
        SetBkMode(c.surface.dc, TRANSPARENT);
        SetTextColor(c.surface.dc, COLORREF(0x00FF_FFFF));
        let mut r = RECT { right: c.w, bottom: c.h, ..Default::default() };
        DrawTextW(c.surface.dc, &mut t, &mut r, DT_NOPREFIX | if wrap.is_some() { DT_WORDBREAK | DT_END_ELLIPSIS } else { DT_SINGLELINE });
        SelectObject(c.surface.dc, old);
        let _ = GdiFlush();
    }
    let ink = c.pixels().iter().map(|p| (p >> 8 & 255) as u8).collect();
    Some(Mask { w: c.w, h: c.h, ink })
}
