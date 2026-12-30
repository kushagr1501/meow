//! Everything Meow needs from Linux: X11 for windows and input, or GNOME's own ways on Wayland, and AT-SPI for the controls.
mod a11y;
mod capture;
mod input;
pub mod mic;
mod screen;
mod text;
pub mod ui;
mod wayland;
pub use a11y::*;
pub use capture::*;
pub use input::*;
pub use screen::*;
pub use text::*;

use std::ffi::{c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

pub const NAME: &str = "Linux";
pub const VOICE_LIBRARY: &str = "libsherpa-onnx-c-api.so";

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn has(&self, p: Point) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }
}

/// A window, by its X11 number, or by GNOME's own on Wayland.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Win(pub u32);

impl Win {
    pub fn is_invalid(&self) -> bool {
        self.0 == 0
    }
}

pub fn to_number(h: Win) -> isize {
    h.0 as isize
}

pub fn from_number(n: isize) -> Win {
    Win(n as u32)
}

/// Nothing has to be set up for a thread here.
pub struct Session;

impl Session {
    pub fn new() -> Session {
        Session
    }
}

/// Year, month, day, hour, minute and second, as the user's clock shows them.
pub fn now() -> [u32; 6] {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut l: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut l);
        [l.tm_year + 1900, l.tm_mon + 1, l.tm_mday, l.tm_hour, l.tm_min, l.tm_sec].map(|v| v as u32)
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

/// `data` next to the program.
pub fn data_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("data"))).unwrap_or_default()
}

/// `voice` next to the program.
pub fn voice_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("voice"))).unwrap_or_default()
}

/// The user's documents and desktop, as the desktop has them set.
pub fn folders() -> (PathBuf, PathBuf) {
    let get = |id: &str, name: &str| {
        let told = Command::new("xdg-user-dir").arg(id).stdin(std::process::Stdio::null()).output().ok();
        let p = told.map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim())).filter(|p| p.is_absolute() && *p != home());
        p.unwrap_or(home().join(name))
    };
    (get("DOCUMENTS", "Documents"), get("DESKTOP", "Desktop"))
}

/// Ends a program that Meow started, and everything it started itself.
pub fn end_tree(child: &Child) {
    let (mut all, mut at) = (vec![child.id()], 0);
    while at < all.len() {
        let kids = std::fs::read_to_string(format!("/proc/{0}/task/{0}/children", all[at])).unwrap_or_default();
        all.extend(kids.split_whitespace().filter_map(|k| k.parse::<u32>().ok()));
        at += 1;
    }
    for p in all.into_iter().rev() {
        unsafe { libc::kill(p as i32, libc::SIGKILL) };
    }
}

/// DeepSeek Harness, as its installer puts it on the path.
pub fn dsh() -> Option<Command> {
    let own = home().join(".local/bin/dsh");
    let on_path = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join("dsh")).find(|p| p.is_file());
    on_path.or(own.is_file().then_some(own)).map(Command::new)
}

/// Where Claude Code puts itself.
pub fn own_claude() -> PathBuf {
    home().join(".local/bin/claude")
}

pub fn no_window(_: &mut Command) {}

/// What Meow starts reads from a pipe, and ends by itself when Meow is gone.
pub fn tie_to_us(_: &Child) {}

/// Other programs may use this program's memory until it is needed again. What was changed in it goes to the swap space, if there is any.
pub fn rest() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
    for l in std::fs::read_to_string("/proc/self/maps").unwrap_or_default().lines() {
        let mut w = l.split_whitespace();
        let (Some((a, b)), Some(how)) = (w.next().and_then(|r| r.split_once('-')), w.next()) else { continue };
        if let (Ok(a), Ok(b), true) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16), how.starts_with("rw")) {
            // It only moves the memory: nothing in it is lost.
            unsafe { libc::madvise(a as *mut c_void, b - a, libc::MADV_PAGEOUT) };
        }
    }
}

pub fn moves() -> bool {
    true
}

fn autostart_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from).join(if cfg!(debug_assertions) { "autostart/meow-test.desktop" } else { "autostart/meow.desktop" })
}

pub fn starts_by_itself() -> bool {
    autostart_file().exists()
}

pub fn start_by_itself(on: bool) {
    let f = autostart_file();
    if !on {
        let _ = std::fs::remove_file(f);
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let _ = f.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(f, format!("[Desktop Entry]\nType=Application\nName=Meow\nExec=\"{}\" --quiet\n", exe.display()));
}

pub struct Library(*mut c_void);

impl Library {
    pub fn open(file: &Path) -> Option<Library> {
        let load = |p: &Path, how: i32| CString::new(p.as_os_str().as_encoded_bytes()).ok().map(|p| unsafe { libc::dlopen(p.as_ptr(), how) }).filter(|h| !h.is_null());
        // It needs this one, which lies next to it.
        load(&file.with_file_name("libonnxruntime.so"), libc::RTLD_NOW | libc::RTLD_GLOBAL);
        load(file, libc::RTLD_NOW).map(Library)
    }

    pub fn find(&self, name: &CStr) -> Option<unsafe extern "system" fn() -> isize> {
        let p = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        (!p.is_null()).then(|| unsafe { std::mem::transmute(p) })
    }
}
