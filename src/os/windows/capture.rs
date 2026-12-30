//! Pixels, folders and the clipboard for screenshots and recordings.
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// The graphics chip does it with little work. The processor can always do it.
pub const ENCODERS: &[&[&str]] = &[&["-c:v", "h264_qsv", "-global_quality", "23"], &["-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p"]];

pub fn recorder_input() -> Result<Vec<String>, String> {
    Ok(["-f", "lavfi", "-i", "ddagrab=framerate=30,hwdownload,format=bgra,crop=trunc(iw/2)*2:trunc(ih/2)*2,format=nv12"].map(String::from).into())
}

/// The recorder sees the screen itself.
pub fn feed(_: &mut std::process::Child) {}

pub fn stop_feed() {}

/// Pictures or Videos, wherever the user has them.
pub fn user_folder(videos: bool) -> Result<PathBuf, String> {
    unsafe {
        let p = SHGetKnownFolderPath(if videos { &FOLDERID_Videos } else { &FOLDERID_Pictures }, KF_FLAG_DEFAULT, None).map_err(|e| e.to_string())?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(s.into())
    }
}

pub fn shown_folder(kind: &str, sub: &str) -> String {
    format!("{kind}\\{sub}")
}

/// Where a window is seen, without the invisible border that Windows counts to it.
pub fn seen_place(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32) }.is_ok().then_some(r)
}

fn head(w: i32, h: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 32, biSizeImage: (w * h.abs() * 4) as u32, ..Default::default() }
}

/// A part of the screen, four bytes for each pixel: blue, green, red and nothing.
pub fn pixels(r: RECT) -> Result<Vec<u8>, String> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let from = GetDC(None);
        let dc = CreateCompatibleDC(from);
        let bmp = CreateCompatibleBitmap(from, w, h);
        let old = SelectObject(dc, bmp);
        let copied = BitBlt(dc, 0, 0, w, h, from, r.left, r.top, SRCCOPY);
        SelectObject(dc, old);
        let mut info = BITMAPINFO { bmiHeader: head(w, -h), ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(dc);
        ReleaseDC(None, from);
        copied.map_err(|e| e.to_string())?;
        if lines == 0 { Err("the screen can't be read".into()) } else { Ok(px) }
    }
}

/// The same for a file: width, height and pixels.
pub fn picture(r: RECT) -> Result<(i32, i32, Vec<u8>), String> {
    pixels(r).map(|px| (r.right - r.left, r.bottom - r.top, px))
}

/// Puts a picture on the clipboard.
pub fn copy_picture(w: i32, h: i32, px: &[u8], _file: &Path) -> bool {
    let head = head(w, h);
    let size = std::mem::size_of::<BITMAPINFOHEADER>();
    unsafe {
        let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, size + px.len()) else { return false };
        let p = GlobalLock(m) as *mut u8;
        if p.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(&head as *const _ as *const u8, p, size);
        // On the clipboard the lowest line comes first.
        for (i, line) in px.chunks_exact(w as usize * 4).rev().enumerate() {
            std::ptr::copy_nonoverlapping(line.as_ptr(), p.add(size + i * line.len()), line.len());
        }
        let _ = GlobalUnlock(m);
        if OpenClipboard(None).is_err() {
            return false;
        }
        let ok = EmptyClipboard().is_ok() && SetClipboardData(8, HANDLE(m.0)).is_ok(); // CF_DIB
        let _ = CloseClipboard();
        ok
    }
}

pub fn ffmpeg() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut places: Vec<PathBuf> = std::env::split_paths(&path).collect();
    places.push(r"C:\ffmpeg\bin".into());
    places.extend(std::fs::read_dir(r"C:\ffmpeg").into_iter().flatten().flatten().map(|d| d.path().join("bin")));
    places.into_iter().map(|p| p.join("ffmpeg.exe")).find(|p| p.is_file())
}
