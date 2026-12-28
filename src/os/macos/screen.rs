//! Windows and the pixels on the screen.
use super::cf::{CGRect, Cf, Ref};
use super::{is_main, later, on_main, text, ui, Point, Rect, Win};
use crate::state::{self, lock, News};
use block2::RcBlock;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[repr(C)]
struct Psn(u32, u32);

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(which: u32, about: u32) -> Ref;
    fn CGRectMakeWithDictionaryRepresentation(d: Ref, r: *mut CGRect) -> bool;
    fn CGGetActiveDisplayList(max: u32, to: *mut u32, n: *mut u32) -> i32;
    fn CGDisplayBounds(d: u32) -> CGRect;
    fn CGMainDisplayID() -> u32;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGDisplayCopyDisplayMode(d: u32) -> Ref;
    fn CGDisplayModeGetPixelWidth(m: Ref) -> usize;
    fn CGDisplayModeGetWidth(m: Ref) -> usize;
}
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn GetFrontProcess(p: *mut Psn) -> i32;
    fn GetProcessPID(p: *const Psn, pid: *mut i32) -> i32;
}
#[link(name = "ScreenCaptureKit", kind = "framework")]
extern "C" {}

const ON_SCREEN: u32 = 1;
const NO_DESKTOP: u32 = 16;
const THIS_ONE: u32 = 8;

/// What the system tells of a window without being asked for a permission. The title needs one.
#[derive(Clone)]
pub struct Info {
    pub id: u32,
    pub pid: i32,
    pub place: Rect,
    pub app: String,
    pub title: String,
    layer: i32,
    shown: bool,
}

fn infos(which: u32, about: u32) -> Vec<Info> {
    let Some(all) = Cf::own(unsafe { CGWindowListCopyWindowInfo(which, about) }) else { return vec![] };
    all.items().iter().filter_map(|w| {
        let n = |k: &str| w.get(k).and_then(|v| v.number());
        let t = |k: &str| w.get(k).and_then(|v| v.text()).unwrap_or_default();
        let mut r = CGRect::default();
        unsafe { CGRectMakeWithDictionaryRepresentation(w.get("kCGWindowBounds")?.raw(), &mut r) };
        let seen = n("kCGWindowAlpha").unwrap_or(1.0) > 0.05;
        Some(Info { id: n("kCGWindowNumber")? as u32, pid: n("kCGWindowOwnerPID")? as i32, place: r.rect(), app: t("kCGWindowOwnerName"), title: t("kCGWindowName"),
            layer: n("kCGWindowLayer").unwrap_or(0.0) as i32, shown: seen && n("kCGWindowIsOnscreen") == Some(1.0) })
    }).collect()
}

pub fn info(h: Win) -> Option<Info> {
    (h.0 > 0).then(|| infos(THIS_ONE, h.0 as u32).into_iter().find(|i| i.id as i64 == h.0)).flatten()
}

/// The user's windows on the screen, the one on top first. Bubbles and the like don't count.
fn shown() -> Vec<Info> {
    let own = std::process::id() as i32;
    let real = |i: &Info| i.layer == 0 && i.shown && i.pid != own && i.place.right - i.place.left >= 100 && i.place.bottom - i.place.top >= 50;
    infos(ON_SCREEN | NO_DESKTOP, 0).into_iter().filter(real).collect()
}

/// Whether macOS has a message on the screen that asks for a permission.
pub fn system_asks() -> bool {
    question().is_some()
}

fn question() -> Option<Info> {
    infos(ON_SCREEN | NO_DESKTOP, 0).into_iter().find(|i| i.shown && is_question(i))
}

/// Brings that message to the front. It is a plain window, and one click elsewhere hides it.
pub fn show_question() {
    if let Some(i) = question() {
        bring_forward(Win(i.id as i64));
    }
}

/// The program that shows those messages. Its name is the same in every language.
fn is_question(i: &Info) -> bool {
    i.app == "UserNotificationCenter" && i.place.right - i.place.left >= 100 && i.place.bottom - i.place.top >= 50
}

/// Where System Settings and the messages of macOS are, all together: the user has to get at them.
pub fn system_place() -> Option<Rect> {
    let pid = autoreleasepool(|_| unsafe {
        let id = Cf::string("com.apple.systempreferences");
        let all: *const AnyObject = msg_send![class!(NSRunningApplication), runningApplicationsWithBundleIdentifier: id.raw() as *const AnyObject];
        let one: *const AnyObject = msg_send![all, firstObject];
        if one.is_null() { None } else { Some::<i32>(msg_send![one, processIdentifier]) }
    });
    let big = |r: &Rect| r.right - r.left >= 100 && r.bottom - r.top >= 50;
    infos(ON_SCREEN | NO_DESKTOP, 0).into_iter().filter(|i| i.shown && (is_question(i) || Some(i.pid) == pid && i.layer == 0 && big(&i.place))).map(|i| i.place)
        .reduce(|a, b| Rect { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) })
}

/// The process whose menus are at the top of the screen.
pub fn front_pid() -> Option<i32> {
    let (mut p, mut pid) = (Psn(0, 0), 0);
    unsafe { (GetFrontProcess(&mut p) == 0 && GetProcessPID(&p, &mut pid) == 0).then_some(pid) }
}

pub fn front() -> Win {
    let all = shown();
    let pid = front_pid().filter(|p| *p != std::process::id() as i32);
    let Some(pid) = pid.or(all.first().map(|i| i.pid)) else { return Win(0) };
    // The one that has the keyboard need not be the one on top, but nearly always is.
    let mut own = all.iter().filter(|i| i.pid == pid);
    let first = own.next();
    let many = own.next().is_some();
    let focused = many.then(|| super::a11y::focused_window(pid)).flatten().filter(|w| all.iter().any(|i| i.id == *w));
    focused.or(first.map(|i| i.id)).map_or(Win(-(pid as i64)), |w| Win(w as i64))
}

fn app_name(pid: i32) -> String {
    autoreleasepool(|_| unsafe {
        let a: Option<Retained<AnyObject>> = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
        let Some(a) = a else { return String::new() };
        let n: *const AnyObject = msg_send![&a, localizedName];
        Cf::hold(n as Ref).and_then(|n| n.text()).unwrap_or_default()
    })
}

/// The process of a window, or of a program without one.
pub fn pid_of(h: Win) -> Option<i32> {
    if h.0 < 0 { Some(-h.0 as i32) } else { info(h).map(|i| i.pid) }
}

/// The title. For a window without one, the name of its app.
pub fn title(h: Win) -> String {
    if h.0 <= 0 {
        return if h.0 < 0 { app_name(-h.0 as i32) } else { String::new() };
    }
    let Some(i) = info(h) else { return String::new() };
    if !i.title.is_empty() {
        return i.title;
    }
    // Without the permission to see the screen, Accessibility may still tell.
    super::a11y::window_title(i.pid, i.id).filter(|t| !t.is_empty()).unwrap_or(i.app)
}

/// What kind of program a window belongs to, in lower case, with the names the rest of Meow knows.
pub fn program(h: Win) -> String {
    let name = if h.0 < 0 { app_name(-h.0 as i32) } else { info(h).map(|i| i.app).unwrap_or_default() };
    known(&name)
}

fn known(name: &str) -> String {
    let n = name.to_lowercase();
    match n.as_str() {
        "google chrome" | "chromium" | "google chrome canary" => "chrome".into(),
        "microsoft edge" => "msedge".into(),
        "brave browser" => "brave".into(),
        "zen browser" => "zen".into(),
        _ => n,
    }
}

pub fn windows() -> Vec<Win> {
    shown().iter().map(|i| Win(i.id as i64)).collect()
}

/// Where a window is, unless it is minimized or on another desktop.
pub fn place(h: Win) -> Option<Rect> {
    info(h).filter(|i| i.shown).map(|i| i.place)
}

/// The system leaves the shadow out by itself.
pub fn seen_place(h: Win) -> Option<Rect> {
    place(h)
}

/// Sheets and bubbles are a part of their window here.
pub fn owner(h: Win) -> Win {
    h
}

/// The screens with their numbers, the main one first.
fn displays() -> Vec<(u32, Rect)> {
    unsafe {
        let (mut ids, mut n) = ([0u32; 16], 0u32);
        CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n);
        let main = CGMainDisplayID();
        let mut all: Vec<_> = ids[..n as usize].iter().map(|d| (*d, CGDisplayBounds(*d).rect())).collect();
        all.sort_by_key(|d| d.0 != main);
        all
    }
}

/// The main screen, from whose top left corner everything is counted.
pub fn monitors_main() -> Option<Rect> {
    displays().first().map(|d| d.1)
}

fn display_at(p: Point) -> Option<(u32, Rect)> {
    let all = displays();
    all.iter().find(|d| d.1.has(p)).or(all.first()).copied()
}

fn centre(r: Rect) -> Point {
    Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }
}

pub fn monitor_at(p: Point) -> Option<Rect> {
    display_at(p).map(|d| d.1)
}

/// The monitor a window is on.
pub fn area_of(h: Win) -> Option<Rect> {
    monitor_at(centre(place(h).unwrap_or_default()))
}

pub fn bring_forward(h: Win) {
    let Some(pid) = pid_of(h) else { return };
    if front() == h {
        return;
    }
    // Accessibility may do it from the background. AppKit, since macOS 14, only sometimes.
    super::a11y::raise(pid, h);
    autoreleasepool(|_| unsafe {
        if front_pid() != Some(pid) {
            let a: Option<Retained<AnyObject>> = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
            if let Some(a) = a {
                let _: bool = msg_send![&a, activateWithOptions: 2usize];
            }
        }
    });
    let t = Instant::now();
    while front() != h && t.elapsed() < Duration::from_millis(400) {
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub fn tell_bar(n: News) {
    if !state::bar().is_invalid() {
        later(move || ui::told(n));
    }
}

pub static BAR_SHOWS: AtomicBool = AtomicBool::new(false);

pub fn bar_shows() -> bool {
    BAR_SHOWS.load(SeqCst)
}

/// Takes the bar away for a moment, or brings it back.
pub fn show_bar(yes: bool) {
    if bar_shows() {
        on_main(move || ui::put_away(!yes));
    }
}

const NOT_ALLOWED: &str = "I am not allowed to see the screen. Open System Settings, Privacy & Security, Screen & System Audio Recording, turn on Meow, and start Meow again";

pub fn may_see() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// What is taken a picture of: a screen without Meow's own windows.
/// With it, whether Meow had a window to leave out.
struct Filter(Retained<AnyObject>, bool);
unsafe impl Send for Filter {}

/// It takes a moment to put together, and stays right for as long as the screens do.
static FILTERS: Mutex<Vec<(u32, Rect, Filter)>> = Mutex::new(vec![]);

fn problem(e: *mut AnyObject) -> String {
    if e.is_null() {
        return "no reason was given".into();
    }
    let s: *const AnyObject = unsafe { msg_send![e, localizedDescription] };
    Cf::hold(s as Ref).and_then(|s| s.text()).unwrap_or_default()
}

/// Something that the system hands over in another thread.
struct Handed(Result<Retained<AnyObject>, String>);
unsafe impl Send for Handed {}

/// Runs something that answers through a block, and waits for the answer.
fn answer(ask: impl FnOnce(&block2::Block<dyn Fn(*mut AnyObject, *mut AnyObject)>)) -> Result<Retained<AnyObject>, String> {
    let (tx, rx) = channel();
    let done = RcBlock::new(move |got: *mut AnyObject, e: *mut AnyObject| {
        let _ = tx.send(Handed(unsafe { Retained::retain(got) }.ok_or_else(|| problem(e))));
    });
    ask(&done);
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "the system gave no answer".to_string())?.0
}

fn filter(d: u32) -> Result<Filter, String> {
    unsafe {
        let all = answer(|b| {
            let _: () = msg_send![class!(SCShareableContent), getShareableContentExcludingDesktopWindows: false, onScreenWindowsOnly: false, completionHandler: b];
        })?;
        let each = |l: &AnyObject| -> Vec<Retained<AnyObject>> {
            let n: usize = msg_send![l, count];
            (0..n).map(|i| msg_send![l, objectAtIndex: i]).collect()
        };
        let screens: Retained<AnyObject> = msg_send![&all, displays];
        let screen = each(&screens).into_iter().find(|s| { let id: u32 = msg_send![&**s, displayID]; id == d }).ok_or("the screen is gone")?;
        let apps: Retained<AnyObject> = msg_send![&all, applications];
        let ours: Vec<Cf> = each(&apps).iter().filter(|a| { let p: i32 = msg_send![&***a, processID]; p == std::process::id() as i32 }).filter_map(|a| Cf::hold(Retained::as_ptr(a) as Ref)).collect();
        let found = !ours.is_empty();
        let (ours, none) = (Cf::array(&ours), Cf::array(&[]));
        let f: *mut AnyObject = msg_send![class!(SCContentFilter), alloc];
        let f: *mut AnyObject = msg_send![f, initWithDisplay: &*screen, excludingApplications: ours.raw() as *const AnyObject, exceptingWindows: none.raw() as *const AnyObject];
        Retained::from_raw(f).map(|f| Filter(f, found)).ok_or("the screen can't be read".into())
    }
}

/// Takes a picture of a part of one screen, in this many pixels.
fn shoot(r: Rect, size: Option<(i32, i32)>) -> Result<(i32, i32, Vec<u8>), String> {
    if !may_see() {
        return Err(NOT_ALLOWED.into());
    }
    let (d, screen) = display_at(centre(r)).ok_or("there is no screen")?;
    let r = Rect { left: r.left.max(screen.left), top: r.top.max(screen.top), right: r.right.min(screen.right), bottom: r.bottom.min(screen.bottom) };
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return Err("that is outside the screen".into());
    }
    let sharp = unsafe {
        Cf::own(CGDisplayCopyDisplayMode(d)).map_or(1.0, |m| CGDisplayModeGetPixelWidth(m.raw()) as f64 / CGDisplayModeGetWidth(m.raw()).max(1) as f64).max(1.0)
    };
    let (pw, ph) = size.unwrap_or(((w as f64 * sharp) as i32, (h as f64 * sharp) as i32));
    autoreleasepool(|_| {
        let mut again = false;
        loop {
            let got = {
                let mut known = lock(&FILTERS);
                // Meow can only be left out once it has a window.
                known.retain(|k| k.0 != d || (!again && k.1 == screen && (k.2 .1 || !bar_shows())));
                if !known.iter().any(|k| k.0 == d) {
                    known.push((d, screen, filter(d)?));
                }
                let f = &known.iter().find(|k| k.0 == d).ok_or("the screen can't be read")?.2 .0;
                unsafe {
                    let c: *mut AnyObject = msg_send![class!(SCStreamConfiguration), new];
                    let c = Retained::from_raw(c).ok_or("the screen can't be read")?;
                    let part = CGRect::new((r.left - screen.left) as f64, (r.top - screen.top) as f64, w as f64, h as f64);
                    let _: () = msg_send![&c, setSourceRect: part];
                    let _: () = msg_send![&c, setWidth: pw as usize];
                    let _: () = msg_send![&c, setHeight: ph as usize];
                    let _: () = msg_send![&c, setShowsCursor: false];
                    answer(|b| {
                        let _: () = msg_send![class!(SCScreenshotManager), captureImageWithFilter: &**f, configuration: &*c, completionHandler: b];
                    })
                }
            };
            match got {
                Ok(i) => return Cf::hold(Retained::as_ptr(&i) as Ref).and_then(|i| text::pixels_of(&i)).ok_or("the screen can't be read".into()),
                Err(e) if again => return Err(format!("the screen can't be read: {e}")),
                Err(_) => again = true,
            }
        }
    })
}

/// Has the first picture ready sooner.
pub fn warm_up() {
    if may_see() && !is_main() {
        let _ = shoot(Rect { left: 0, top: 0, right: 16, bottom: 16 }, None);
    }
}

fn exactly(r: Rect, w: i32, h: i32) -> Result<Vec<u8>, String> {
    shoot(r, Some((w, h))).and_then(|(gw, gh, px)| if (gw, gh) == (w, h) { Ok(px) } else { Err("the screen can't be read".into()) })
}

/// A part of the screen, four bytes for each point: blue, green, red and nothing. Without Meow's own bar.
pub fn pixels(r: Rect) -> Result<Vec<u8>, String> {
    exactly(r, r.right - r.left, r.bottom - r.top)
}

/// The same as sharp as the screen shows it: width, height and pixels.
pub fn picture(r: Rect) -> Result<(i32, i32, Vec<u8>), String> {
    shoot(r, None)
}

/// A part of the screen, made smaller.
pub fn grab(area: Rect, sw: i32, sh: i32) -> Result<Vec<u8>, String> {
    exactly(area, sw, sh)
}

