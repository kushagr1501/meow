//! Folders, the clipboard and the recorder.
use super::{find_program, home, monitors, on_wayland, wayland};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub const ENCODERS: &[&[&str]] = &[&["-vf", "crop=trunc(iw/2)*2:trunc(ih/2)*2", "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p"]];

/// The main monitor.
pub fn recorder_input() -> Result<Vec<String>, String> {
    if on_wayland() {
        return wayland::recorder_input();
    }
    let m = monitors().first().copied().unwrap_or_default();
    let screen = std::env::var("DISPLAY").unwrap_or(":0".into());
    Ok(["-f", "x11grab", "-framerate", "30", "-video_size", &format!("{}x{}", m.right - m.left, m.bottom - m.top), "-i", &format!("{screen}+{},{}", m.left, m.top)].map(String::from).into())
}

/// On Wayland the recorder can't see the screen itself.
pub fn feed(child: &mut Child) {
    if on_wayland() {
        wayland::feed(child);
    }
}

pub fn stop_feed() {
    wayland::stop_feed();
}

/// Pictures or Videos, wherever the user has them.
pub fn user_folder(videos: bool) -> Result<PathBuf, String> {
    let told = Command::new("xdg-user-dir").arg(if videos { "VIDEOS" } else { "PICTURES" }).stdin(Stdio::null()).output().ok();
    let told = told.map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim())).filter(|p| p.is_absolute() && *p != home());
    Ok(told.unwrap_or_else(|| home().join(if videos { "Videos" } else { "Pictures" })))
}

pub fn shown_folder(kind: &str, sub: &str) -> String {
    format!("{kind}/{sub}")
}

/// Puts a picture on the clipboard, if xclip is installed: on X11 a program has to stay to hand it out.
pub fn copy_picture(_w: i32, _h: i32, _px: &[u8], file: &Path) -> bool {
    Command::new("xclip").args(["-selection", "clipboard", "-t", "image/png", "-i"]).arg(file)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

pub fn ffmpeg() -> Option<PathBuf> {
    find_program("ffmpeg")
}
