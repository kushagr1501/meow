//! Everything Meow needs from macOS: AppKit for the bar, Accessibility for the controls and the input,
//! ScreenCaptureKit for the pictures. Places are in points, counted from the top left of the main screen.
mod a11y;
mod capture;
mod cf;
mod input;
pub mod mic;
mod screen;
pub mod setup;
mod text;
pub mod ui;
pub use a11y::*;
pub use capture::*;
pub use input::*;
pub use screen::*;
pub use text::{font_number, fonts, measure, write, Font, Surface};

use std::ffi::{c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

pub const NAME: &str = "macOS";
pub const VOICE_LIBRARY: &str = "libsherpa-onnx-c-api.dylib";
/// As in macos/install.sh.
const ID: &str = "io.github.kushagr1501.meow";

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

/// A window, by its number. Below zero it is a program that shows no window, by its process.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Win(pub i64);

impl Win {
    pub fn is_invalid(&self) -> bool {
        self.0 == 0
    }
}

pub fn to_number(h: Win) -> isize {
    h.0 as isize
}

pub fn from_number(n: isize) -> Win {
    Win(n as i64)
}

/// What a thread borrows from AppKit is given back when this ends.
pub struct Session(*mut c_void);

extern "C" {
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(p: *mut c_void);
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_sync_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn proc_listchildpids(of: i32, to: *mut i32, size: i32) -> i32;
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
}

impl Session {
    pub fn new() -> Session {
        Session(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

fn is_main() -> bool {
    unsafe { libc::pthread_main_np() == 1 }
}

/// Has the main thread do something later.
fn later(f: impl FnOnce() + Send + 'static) {
    extern "C" fn go(p: *mut c_void) {
        let f = unsafe { Box::from_raw(p as *mut Box<dyn FnOnce() + Send>) };
        // A panic must not run into the C code around this.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    }
    let f: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(f));
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(f) as *mut c_void, go) };
}

/// Does something on the main thread and waits for it. Nothing comes of it if the main thread has no loop, as in a --run.
fn on_main<T: Send>(f: impl FnOnce() -> T + Send) -> Option<T> {
    if is_main() {
        return Some(f());
    }
    if !ui::RUNS.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    struct Job<F, T>(Option<F>, Option<T>);
    extern "C" fn go<T, F: FnOnce() -> T>(p: *mut c_void) {
        let j = unsafe { &mut *(p as *mut Job<F, T>) };
        if let Some(f) = j.0.take() {
            j.1 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok();
        }
    }
    fn send<T, F: FnOnce() -> T>(j: &mut Job<F, T>) {
        unsafe { dispatch_sync_f(&raw const _dispatch_main_q, j as *mut Job<F, T> as *mut c_void, go::<T, F>) };
    }
    let mut j = Job(Some(f), None);
    send(&mut j);
    j.1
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

/// The app that this program is in, if it is in one.
fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    app.extension().is_some_and(|e| e == "app").then(|| app.to_path_buf())
}

/// Nothing may be written into an app, or its signature breaks and macOS takes its permissions away.
fn support() -> PathBuf {
    home().join("Library/Application Support/Meow")
}

/// `data` next to the program, or in the user's library for the app.
pub fn data_dir() -> PathBuf {
    if bundle().is_some() {
        return support().join("data");
    }
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("data"))).unwrap_or_default()
}

/// `voice` next to the program, or in the user's library for the app.
pub fn voice_dir() -> PathBuf {
    if bundle().is_some() {
        return support().join("voice");
    }
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("voice"))).unwrap_or_default()
}

pub fn folders() -> (PathBuf, PathBuf) {
    (home().join("Documents"), home().join("Desktop"))
}

/// Ends a program that Meow started, and everything it started itself.
pub fn end_tree(child: &Child) {
    let (mut all, mut at) = (vec![child.id() as i32], 0);
    while at < all.len() {
        let mut kids = [0i32; 256];
        let n = unsafe { proc_listchildpids(all[at], kids.as_mut_ptr(), size_of_val(&kids) as i32) };
        all.extend(kids.iter().take(n.max(0) as usize).filter(|k| **k > 0));
        at += 1;
    }
    for p in all.into_iter().rev() {
        unsafe { libc::kill(p, libc::SIGKILL) };
    }
}

/// An app that is started from the Finder is not told where the user's tools are.
fn find_tools() {
    let now = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<PathBuf> = std::env::split_paths(&now).collect();
    for d in [home().join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()] {
        if !all.contains(&d) {
            all.push(d);
        }
    }
    if let Ok(p) = std::env::join_paths(all) {
        std::env::set_var("PATH", p);
    }
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join(name)).find(|p| p.is_file())
}

/// DeepSeek Harness, as its installer puts it on the path.
pub fn dsh() -> Option<Command> {
    find_program("dsh").map(Command::new)
}

/// Where Claude Code puts itself.
pub fn own_claude() -> PathBuf {
    let own = home().join(".local/bin/claude");
    if own.exists() { own } else { find_program("claude").unwrap_or(own) }
}

pub fn no_window(_: &mut Command) {}

/// What Meow starts reads from a pipe, and ends by itself when Meow is gone.
pub fn tie_to_us(_: &Child) {}

/// Gives memory back that is not in use.
pub fn rest() {
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

/// Whether the user wants things to move.
pub fn moves() -> bool {
    let calm: bool = unsafe {
        let all: *mut objc2::runtime::AnyObject = objc2::msg_send![objc2::class!(NSWorkspace), sharedWorkspace];
        objc2::msg_send![all, accessibilityDisplayShouldReduceMotion]
    };
    !calm
}

fn agent_name() -> String {
    format!("{ID}{}", if cfg!(debug_assertions) { ".test" } else { "" })
}

fn agent_file() -> PathBuf {
    home().join("Library/LaunchAgents").join(format!("{}.plist", agent_name()))
}

pub fn starts_by_itself() -> bool {
    agent_file().exists()
}

pub fn start_by_itself(on: bool) {
    let f = agent_file();
    if !on {
        let _ = std::fs::remove_file(f);
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default().to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    let _ = f.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(f, format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{}</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--quiet</string></array>
<key>RunAtLoad</key><true/>
<key>ProcessType</key><string>Interactive</string>
</dict></plist>
"#, agent_name()));
}

pub struct Library(*mut c_void);

impl Library {
    pub fn open(file: &Path) -> Option<Library> {
        let load = |p: &Path, how: i32| CString::new(p.as_os_str().as_encoded_bytes()).ok().map(|p| unsafe { libc::dlopen(p.as_ptr(), how) }).filter(|h| !h.is_null());
        load(file, libc::RTLD_NOW).map(Library)
    }

    pub fn find(&self, name: &CStr) -> Option<unsafe extern "system" fn() -> isize> {
        let p = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        (!p.is_null()).then(|| unsafe { std::mem::transmute(p) })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ends_what_a_program_started() {
        let mut c = std::process::Command::new("/bin/sh").args(["-c", "sleep 98.7 & sleep 98.7; true"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        super::end_tree(&c);
        let _ = c.wait();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let left = std::process::Command::new("pgrep").args(["-f", "sleep 98.7"]).output().unwrap();
        assert!(left.stdout.is_empty(), "something is still running");
    }
}
