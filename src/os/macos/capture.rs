//! Folders, the clipboard and the recorder.
use super::cf::{Cf, Ref};
use super::{find_program, home, on_main};
use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::path::{Path, PathBuf};

const EVEN: &str = "crop=trunc(iw/2)*2:trunc(ih/2)*2,fps=30";
/// The encoder of the Mac's own chip, or else the one that always works.
pub const ENCODERS: &[&[&str]] = &[
    &["-vf", EVEN, "-c:v", "h264_videotoolbox", "-b:v", "8M", "-pix_fmt", "yuv420p"],
    &["-vf", EVEN, "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p"],
];

/// The main screen.
pub fn recorder_input() -> Result<Vec<String>, String> {
    Ok(["-f", "avfoundation", "-capture_cursor", "1", "-pixel_format", "nv12", "-framerate", "30", "-i", "Capture screen 0:none"].map(String::from).into())
}

/// The recorder sees the screen itself.
pub fn feed(_: &mut std::process::Child) {}

pub fn stop_feed() {}

pub fn user_folder(videos: bool) -> Result<PathBuf, String> {
    Ok(home().join(if videos { "Movies" } else { "Pictures" }))
}

pub fn shown_folder(kind: &str, sub: &str) -> String {
    format!("{}/{sub}", if kind == "Videos" { "Movies" } else { kind })
}

/// Puts something on the clipboard: what it is, and its bytes.
fn put(kind: &str, bytes: &[u8]) -> bool {
    on_main(|| autoreleasepool(|_| unsafe {
        let Some(d) = Cf::data(bytes) else { return false };
        let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        let _: isize = msg_send![board, clearContents];
        msg_send![board, setData: d.raw() as *const AnyObject, forType: Cf::string(kind).raw() as *const AnyObject]
    })).unwrap_or(false)
}

pub fn copy_picture(_w: i32, _h: i32, _px: &[u8], file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|b| put("public.png", &b))
}

pub fn copy_text(t: &str) {
    put("public.utf8-plain-text", t.as_bytes());
}

pub fn copied_text() -> Option<String> {
    autoreleasepool(|_| unsafe {
        let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        let s: *const AnyObject = msg_send![board, stringForType: Cf::string("public.utf8-plain-text").raw() as *const AnyObject];
        Cf::hold(s as Ref)?.text()
    })
}

pub fn ffmpeg() -> Option<PathBuf> {
    find_program("ffmpeg")
}
