//! GNOME on Wayland. Meow's extension for GNOME knows the windows and holds the shortcut. Seeing the screen, the mouse and
//! the keyboard go through the desktop's own permission, which the user gives once.
use super::{input, Point, Rect, Win, X};
use crate::state::{self, lock};
use crate::{act, log, store};
use serde_json::Value as Json;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Write;
use std::os::fd::IntoRawFd;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, SelectionNotifyEvent, SelectionRequestEvent, WindowClass, SELECTION_NOTIFY_EVENT};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{DynamicType, OwnedFd, OwnedObjectPath, OwnedValue, Value};
use zbus::MatchRule;

const NAME: &str = "io.github.kushagr1501.Meow";
const PATH: &str = "/io/github/kushagr1501/Meow";
const DESKTOP: &str = "io.github.kushagr1501.Meow.Desktop";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const REMOTE: &str = "org.freedesktop.portal.RemoteDesktop";
const CASTS: &str = "org.freedesktop.portal.ScreenCast";
const SESSION: &str = "org.freedesktop.portal.Session";

pub const NO_EXTENSION: &str = "On Wayland I need my GNOME extension, and it is not running. Run linux/install.sh again, then log out and in once. On other desktops than GNOME, choose the Xorg or X11 session when you log in.";
pub const FIRST_TIME: &str = "On the first task Ubuntu asks whether I may use the screen. Switch on \"Allow Remote Interaction\", then click Share. It asks only once.";
const NOT_ALLOWED: &str = "I may not use the screen yet. Ask again, and in the window that Ubuntu shows, choose your screen, switch on \"Allow Remote Interaction\", then click Share";

fn bus() -> Result<&'static Connection, String> {
    static BUS: OnceLock<Result<Connection, String>> = OnceLock::new();
    BUS.get_or_init(|| {
        let c = Connection::session().map_err(|e| format!("the desktop does not answer: {e}"))?;
        // The extension only answers to who has this name. 4: do not wait for it if another Meow does.
        let _ = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "RequestName", &(NAME, 4u32));
        Ok(c)
    }).as_ref().map_err(Clone::clone)
}

fn desktop<B: serde::Serialize + DynamicType>(what: &str, body: &B) -> Result<zbus::Message, String> {
    let c = bus()?;
    let ask = || c.call_method(Some("org.gnome.Shell"), PATH, Some(DESKTOP), what, body).map_err(|e| e.to_string());
    // The extension hears about Meow's name a moment after Meow has it.
    static KNOWN: AtomicBool = AtomicBool::new(false);
    let mut r = ask();
    for _ in 0..25 {
        if KNOWN.load(SeqCst) || !r.as_ref().is_err_and(|e| e.contains("AccessDenied")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        r = ask();
    }
    if r.is_ok() {
        KNOWN.store(true, SeqCst);
    }
    r
}

#[derive(Clone, Default)]
struct Window {
    id: u32,
    pid: u32,
    title: String,
    app: String,
    /// It uses X11, and so knows where on the screen it is.
    x11: bool,
    frame: Rect,
    /// How large the monitor it is on shows things.
    scale: f32,
    /// With the shadow that it draws itself.
    whole: Rect,
    hidden: bool,
    owner: u32,
}

#[derive(Clone, Default)]
struct Desk {
    size: (i32, i32),
    monitors: Vec<Rect>,
    /// The same without the desktop's own bars.
    areas: Vec<Rect>,
    pointer: Point,
    front: u32,
    /// The bar has the keyboard.
    bar: bool,
    windows: Vec<Window>,
}

fn rect(v: &Json) -> Rect {
    let n = |i: usize| v[i].as_i64().unwrap_or(0) as i32;
    Rect { left: n(0), top: n(1), right: n(0) + n(2), bottom: n(1) + n(3) }
}

fn read_desk(text: &str) -> Option<Desk> {
    let v: Json = serde_json::from_str(text).ok()?;
    let n = |v: &Json| v.as_f64().unwrap_or(0.0) as i64;
    let s = |v: &Json| v.as_str().unwrap_or("").to_string();
    Some(Desk {
        size: (n(&v["size"][0]) as i32, n(&v["size"][1]) as i32),
        monitors: v["monitors"].as_array()?.iter().map(rect).collect(),
        areas: v["areas"].as_array().map(|a| a.iter().map(rect).collect()).unwrap_or_default(),
        pointer: Point { x: n(&v["pointer"][0]) as i32, y: n(&v["pointer"][1]) as i32 },
        front: n(&v["front"]) as u32,
        bar: v["bar"] == true,
        windows: v["windows"].as_array()?.iter().map(|w| Window {
            id: n(&w["id"]) as u32, pid: n(&w["pid"]) as u32, title: s(&w["title"]), app: s(&w["app"]), x11: w["x11"] == true,
            frame: rect(&w["frame"]), whole: rect(&w["buffer"]), scale: w["scale"].as_f64().unwrap_or(1.0) as f32, hidden: w["hidden"] == true, owner: n(&w["owner"]) as u32,
        }).collect(),
    })
}

static DESK: Mutex<Option<(Instant, Arc<Desk>)>> = Mutex::new(None);

fn fresh() -> Result<Arc<Desk>, String> {
    let m = desktop("Windows", &())?;
    let text: String = m.body().deserialize().map_err(|e| e.to_string())?;
    let d = Arc::new(read_desk(&text).ok_or("the list of windows can't be read")?);
    *lock(&DESK) = Some((Instant::now(), d.clone()));
    Ok(d)
}

/// How things are. Several questions in a row are one question to the desktop.
fn desk() -> Arc<Desk> {
    if let Some((_, d)) = lock(&DESK).as_ref().filter(|d| d.0.elapsed().as_millis() < 30) {
        return d.clone();
    }
    fresh().unwrap_or_default()
}

pub fn has_extension() -> bool {
    fresh().is_ok()
}

fn window(h: Win) -> Option<Window> {
    desk().windows.iter().find(|w| w.id == h.0).cloned()
}

pub fn front() -> Win {
    Win(desk().front)
}

pub fn title(h: Win) -> String {
    window(h).map(|w| w.title).unwrap_or_default()
}

pub fn class(h: Win) -> String {
    window(h).map(|w| w.app).unwrap_or_default()
}

pub fn pid(h: Win) -> Option<u32> {
    window(h).map(|w| w.pid)
}

pub fn windows() -> Vec<Win> {
    desk().windows.iter().filter(|w| !w.title.is_empty()).map(|w| Win(w.id)).collect()
}

pub fn place(h: Win) -> Option<Rect> {
    window(h).filter(|w| !w.hidden).map(|w| w.frame)
}

/// Where the inside of a window begins that says it is this wide and only knows places in itself, and how much larger the
/// desktop counts than the window does. Nothing if it knows the screen.
pub fn inside(h: Win, wide: i32) -> Option<(Point, f32)> {
    window(h).filter(|w| !w.x11).map(|w| begins(&w, wide))
}

fn begins(w: &Window, wide: i32) -> (Point, f32) {
    let fits = |r: Rect, k: f32| ((r.right - r.left) as f32 - wide as f32 * k).abs() < 2.0 * k;
    let ways = [(w.frame, 1.0), (w.whole, 1.0), (w.frame, w.scale), (w.whole, w.scale)];
    let (r, k) = ways.into_iter().find(|(r, k)| fits(*r, *k)).unwrap_or((w.frame, 1.0));
    (Point { x: r.left, y: r.top }, k)
}

pub fn owner(h: Win) -> Win {
    window(h).filter(|w| w.owner != 0).map_or(h, |w| Win(w.owner))
}

pub fn monitors() -> Vec<Rect> {
    desk().monitors.clone()
}

pub fn bring_forward(h: Win) {
    if desktop("Activate", &(h.0,)).is_err() {
        return;
    }
    for _ in 0..30 {
        if fresh().is_ok_and(|d| d.front == h.0 && !d.bar) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Gives the bar the keyboard. It may only just have been opened, and not be known yet.
pub fn focus_bar() {
    std::thread::spawn(|| {
        for _ in 0..40 {
            if desktop("Activate", &(0u32,)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    });
}

/// A place on the screen as X11 counts it, which can be finer.
pub fn for_x11(x: &X, p: Point) -> Point {
    let (w, h) = desk().size;
    if w <= 0 || h <= 0 { p } else { Point { x: p.x * x.size.0 / w, y: p.y * x.size.1 / h } }
}

fn from_x11(r: Rect) -> Rect {
    let ((w, h), Ok(x)) = (desk().size, super::x()) else { return r };
    let to = |v: i32, a: i32, b: i32| if b > 0 { v * a / b } else { v };
    Rect { left: to(r.left, w, x.size.0), top: to(r.top, h, x.size.1), right: to(r.right, w, x.size.0), bottom: to(r.bottom, h, x.size.1) }
}

/// Where the bar can be, as X11 counts it: the desktop's own bars would lie over it.
pub fn areas(x: &X) -> Vec<Rect> {
    let to = |x0, y0| for_x11(x, Point { x: x0, y: y0 });
    desk().areas.iter().map(|r| {
        let (a, b) = (to(r.left, r.top), to(r.right, r.bottom));
        Rect { left: a.x, top: a.y, right: b.x, bottom: b.y }
    }).collect()
}

/// Which of these shortcuts is ours now.
pub fn shortcut(ways: &[&str]) -> Option<usize> {
    desktop("Shortcut", &(ways,)).ok()?.body().deserialize::<i32>().ok().and_then(|n| usize::try_from(n).ok())
}

static ESCAPE: Mutex<bool> = Mutex::new(false);

/// Whether Esc comes to Meow, whatever window has the keyboard.
pub fn watch_escape(on: bool) {
    let mut now = lock(&ESCAPE);
    if *now != on {
        *now = on;
        let _ = desktop("WatchEscape", &(on,));
    }
}

/// Calls `f` with what the extension tells: "Pressed", "Released" and "Escape".
pub fn listen(f: impl Fn(&str) + Send + 'static) {
    std::thread::spawn(move || {
        let Ok(c) = bus() else { return };
        let Ok(rule) = MatchRule::builder().msg_type(zbus::message::Type::Signal).path(PATH).and_then(|b| b.interface(DESKTOP)).map(|b| b.build()) else { return };
        let Ok(all) = MessageIterator::for_match_rule(rule, c, None) else { return };
        for m in all.flatten() {
            if let Some(what) = m.header().member() {
                f(what.as_str());
            }
        }
    });
}

// The permission: one session that sees the screen and has a mouse and a keyboard.

type Answer = HashMap<String, OwnedValue>;

struct Session {
    path: OwnedObjectPath,
    streams: Vec<Stream>,
    used: Instant,
}

struct Stream {
    place: Rect,
    film: Arc<Film>,
}

static OPEN: Mutex<Option<Session>> = Mutex::new(None);

/// A word nobody else uses at the moment.
fn word() -> String {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    format!("meow{}_{}", std::process::id(), N.fetch_add(1, SeqCst))
}

/// Asks the desktop for something that it may ask the user about first.
fn request<B: serde::Serialize + DynamicType>(face: &str, what: &str, token: &str, body: &B, wait: Duration) -> Result<Answer, String> {
    let c = bus()?;
    let me = c.unique_name().map(|n| n.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
    let path = format!("{PORTAL_PATH}/request/{me}/{token}");
    let bad = |e: zbus::Error| e.to_string();
    let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).path(path.as_str()).map_err(bad)?.interface("org.freedesktop.portal.Request").map_err(bad)?.member("Response").map_err(bad)?.build();
    let all = MessageIterator::for_match_rule(rule, c, Some(4)).map_err(bad)?;
    c.call_method(Some(PORTAL), PORTAL_PATH, Some(face), what, body).map_err(|e| format!("this desktop has no such permission: {e}"))?;
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for m in all.flatten() {
            if tell.send(m.body().deserialize::<(u32, Answer)>()).is_ok() {
                return;
            }
        }
    });
    let since = Instant::now();
    loop {
        match told.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok((0, a))) => return Ok(a),
            Ok(_) => return Err(NOT_ALLOWED.into()),
            Err(_) if since.elapsed() > wait || state::cancelled() => {
                let _ = c.call_method(Some(PORTAL), path.as_str(), Some("org.freedesktop.portal.Request"), "Close", &());
                return Err(if state::cancelled() { "stopped".into() } else { NOT_ALLOWED.into() });
            }
            Err(_) => {}
        }
    }
}

fn token_file() -> std::path::PathBuf {
    store::dir().join("wayland-permission")
}

/// Whether the user has allowed it before.
pub fn allowed() -> bool {
    token_file().exists()
}

fn open_session() -> Result<Session, String> {
    let quick = Duration::from_secs(10);
    let (t, name) = (word(), word());
    let a = request(REMOTE, "CreateSession", &t, &(HashMap::from([("handle_token", Value::from(t.as_str())), ("session_handle_token", Value::from(name.as_str()))]),), quick)?;
    let path = a.get("session_handle").and_then(|v| String::try_from(v.clone()).ok()).ok_or("the desktop gave no session")?;
    let path = OwnedObjectPath::try_from(path).map_err(|e| e.to_string())?;
    let shut = |e: String| {
        close_path(&path);
        e
    };
    let kept = std::fs::read_to_string(token_file()).unwrap_or_default();
    let t = word();
    let mut how = HashMap::from([("handle_token", Value::from(t.as_str())), ("types", 3u32.into()), ("persist_mode", 2u32.into())]);
    if !kept.trim().is_empty() {
        how.insert("restore_token", kept.trim().into());
    }
    request(REMOTE, "SelectDevices", &t, &(&path, how), quick).map_err(shut)?;
    let t = word();
    // Whole monitors, as many as the user picks, without the mouse pointer.
    let how = HashMap::from([("handle_token", Value::from(t.as_str())), ("types", 1u32.into()), ("multiple", true.into()), ("cursor_mode", 1u32.into())]);
    request(CASTS, "SelectSources", &t, &(&path, how), quick).map_err(shut)?;
    let t = word();
    let a = request(REMOTE, "Start", &t, &(&path, "", HashMap::from([("handle_token", Value::from(t.as_str()))])), Duration::from_secs(120)).map_err(shut)?;
    if a.get("devices").and_then(|v| u32::try_from(v).ok()).unwrap_or(0) & 3 != 3 {
        return Err(shut(NOT_ALLOWED.into()));
    }
    let found: Vec<(u32, Answer)> = a.get("streams").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
    if found.is_empty() {
        return Err(shut(NOT_ALLOWED.into()));
    }
    if let Some(t) = a.get("restore_token").and_then(|v| String::try_from(v.clone()).ok()) {
        keep_token(&t);
    }
    let mut streams = vec![];
    for (node, about) in found {
        let two = |k: &str| about.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| <(i32, i32)>::try_from(v).ok());
        let ((x, y), (w, h)) = (two("position").unwrap_or((0, 0)), two("size").unwrap_or(desk().size));
        let m = bus()?.call_method(Some(PORTAL), PORTAL_PATH, Some(CASTS), "OpenPipeWireRemote", &(&path, HashMap::<&str, Value>::new())).map_err(|e| shut(e.to_string()))?;
        let fd: OwnedFd = m.body().deserialize().map_err(|e| shut(e.to_string()))?;
        let film = Film::start(std::os::fd::OwnedFd::from(fd).into_raw_fd(), node).map_err(shut)?;
        streams.push(Stream { place: Rect { left: x, top: y, right: x + w, bottom: y + h }, film });
    }
    Ok(Session { path, streams, used: Instant::now() })
}

/// Only for the user's own eyes: with it, the desktop does not ask again.
fn keep_token(t: &str) {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(token_file());
    if let Err(e) = f.and_then(|mut f| f.write_all(t.as_bytes())) {
        log::line(&format!("the permission could not be kept: {e}"));
    }
}

fn close_path(p: &OwnedObjectPath) {
    if let Ok(c) = bus() {
        let _ = c.call_method(Some(PORTAL), p, Some(SESSION), "Close", &());
    }
}

/// Runs `f` with the session, which is opened if it is not.
fn with<T>(f: impl FnOnce(&mut Session) -> Result<T, String>) -> Result<T, String> {
    let mut open = lock(&OPEN);
    if open.is_none() {
        let s = open_session()?;
        watch_over(s.path.clone());
        *open = Some(s);
    }
    let s = open.as_mut().ok_or("there is no session")?;
    s.used = Instant::now();
    f(s)
}

/// Ends the session when it was not used for a while, so that the desktop does not say all day that the screen is shared.
/// If the user ends it, by the button in the top bar, the task ends as well.
fn watch_over(path: OwnedObjectPath) {
    let mine = path.clone();
    std::thread::spawn(move || {
        let Ok(c) = bus() else { return };
        let Ok(rule) = MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(SESSION).and_then(|b| b.member("Closed")).and_then(|b| b.path(mine.clone())).map(|b| b.build()) else { return };
        let Ok(mut all) = MessageIterator::for_match_rule(rule, c, Some(2)) else { return };
        if all.next().is_some() {
            // Not while someone is in the middle of using it: that ends by itself, with an error.
            let gone = lock(&OPEN).take_if(|s| s.path == mine);
            if gone.is_some() {
                log::line("the user stopped sharing the screen");
                state::cancel();
            }
        }
    });
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(5));
        let mut open = lock(&OPEN);
        match open.as_ref() {
            Some(s) if s.path == path => {
                if s.used.elapsed().as_secs() > 45 && !FEEDS.load(SeqCst) && !matches!(crate::bar::view(), state::View::Busy(_) | state::View::Confirm(_)) {
                    *open = None; // First, so that it does not count as the user's doing.
                    drop(open);
                    close_path(&path);
                    return;
                }
            }
            _ => return,
        }
    });
}

// The mouse and the keyboard.

fn notify<B: serde::Serialize + DynamicType>(what: &str, body: &B) -> Result<(), String> {
    bus()?.call_method(Some(PORTAL), PORTAL_PATH, Some(REMOTE), what, body).map(drop).map_err(|e| e.to_string())
}

fn none() -> HashMap<&'static str, Value<'static>> {
    HashMap::new()
}

pub fn move_to(p: Point) -> Result<(), String> {
    with(|s| {
        // On a scaled monitor the mouse goes further than it is told, so it is looked at how far it went.
        let mut k = 1.0;
        let mut at = fresh()?.pointer;
        for _ in 0..8 {
            if at == p {
                break;
            }
            let ask = ((p.x - at.x) as f64 / k, (p.y - at.y) as f64 / k);
            notify("NotifyPointerMotion", &(&s.path, none(), ask.0, ask.1))?;
            std::thread::sleep(Duration::from_millis(12));
            let now = fresh()?.pointer;
            // The longer way tells it better. A mouse that ran into the edge tells nothing.
            let (went, asked) = if ask.0.abs() > ask.1.abs() { (now.x - at.x, ask.0) } else { (now.y - at.y, ask.1) };
            let r = went as f64 / asked;
            if asked.abs() > 8.0 && (0.4..5.0).contains(&r) {
                k = r;
            }
            at = now;
        }
        if (at.x - p.x).abs() < 3 && (at.y - p.y).abs() < 3 { Ok(()) } else { Err("the mouse can't get there".into()) }
    })
}

pub fn button(right: bool) -> Result<(), String> {
    with(|s| {
        // The numbers Linux has for the left and the right button.
        let b = if right { 0x111i32 } else { 0x110 };
        notify("NotifyPointerButton", &(&s.path, none(), b, 1u32))?;
        std::thread::sleep(Duration::from_millis(12));
        notify("NotifyPointerButton", &(&s.path, none(), b, 0u32))
    })
}

pub fn wheel(up: bool) -> Result<(), String> {
    with(|s| notify("NotifyPointerAxisDiscrete", &(&s.path, none(), 0u32, if up { -1i32 } else { 1 })))
}

const ESC: u32 = 0xff1b;

/// Presses keys together.
pub fn strike(signs: &[u32]) -> Result<(), String> {
    // Meow's own Esc is for the window in front.
    let watched = signs.contains(&ESC) && *lock(&ESCAPE);
    if watched {
        watch_escape(false);
    }
    let r = with(|s| {
        let mut out = Ok(());
        let mut down = 0;
        for k in signs {
            out = notify("NotifyKeyboardKeysym", &(&s.path, none(), *k as i32, 1u32));
            if out.is_err() {
                break;
            }
            down += 1;
        }
        // Whatever happens, no key stays down.
        for k in signs[..down].iter().rev() {
            out = out.and(notify("NotifyKeyboardKeysym", &(&s.path, none(), *k as i32, 0u32)));
        }
        out
    });
    if watched {
        std::thread::sleep(Duration::from_millis(40));
        watch_escape(true);
    }
    r
}

/// Puts in what the user's keyboard has no keys for, by way of the clipboard. What was on it comes back.
pub fn paste(text: &str) -> Result<(), String> {
    let clip = Clip::take(text)?;
    // The desktop itself looks at it first. That must not be taken for the window that it is meant for.
    clip.hand_out(Duration::from_millis(120), Duration::from_millis(60));
    let terminal = ["terminal", "console", "kgx", "ptyxis", "kitty", "alacritty", "konsole", "tilix", "xterm"].iter().any(|t| class(front()).to_lowercase().contains(t));
    let v = 'v' as u32;
    let r = if terminal { strike(&[0xffe3, 0xffe1, v]) } else { strike(&[0xffe3, v]) };
    clip.give_back();
    r
}

struct Clip {
    x: X,
    win: u32,
    atoms: [Atom; 4],
    text: Vec<u8>,
    before: Option<Vec<u8>>,
}

impl Clip {
    fn take(text: &str) -> Result<Clip, String> {
        let x = X::open()?;
        let win = x.c.generate_id().map_err(|e| e.to_string())?;
        x.c.create_window(0, win, x.root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE)).map_err(|e| e.to_string())?;
        let atom = |n: &[u8]| x.c.intern_atom(false, n).ok().and_then(|c| c.reply().ok()).map_or(0, |a| a.atom);
        let atoms = [atom(b"CLIPBOARD"), atom(b"TARGETS"), x.atoms.UTF8_STRING, atom(b"text/plain;charset=utf-8")];
        let mut c = Clip { x, win, atoms, text: text.into(), before: None };
        c.before = c.read();
        c.x.c.set_selection_owner(win, atoms[0], x11rb::CURRENT_TIME).map_err(|e| e.to_string())?;
        c.x.settle();
        Ok(c)
    }

    fn next(&self, until: Instant) -> Option<Event> {
        loop {
            if let Ok(Some(e)) = self.x.c.poll_for_event() {
                return Some(e);
            }
            if Instant::now() >= until {
                return None;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    fn read(&self) -> Option<Vec<u8>> {
        self.x.c.convert_selection(self.win, self.atoms[0], self.atoms[2], self.atoms[2], x11rb::CURRENT_TIME).ok()?;
        self.x.settle();
        let until = Instant::now() + Duration::from_millis(400);
        while let Some(e) = self.next(until) {
            if let Event::SelectionNotify(e) = e {
                if e.property == 0 {
                    return None;
                }
                let r = self.x.c.get_property(true, self.win, e.property, AtomEnum::ANY, 0, 1 << 20).ok()?.reply().ok()?;
                return (r.type_ == self.atoms[2] && r.bytes_after == 0).then_some(r.value);
            }
        }
        None
    }

    /// Gives the text to whoever asks, until nobody has for a moment.
    fn hand_out(&self, first: Duration, then: Duration) {
        let mut until = Instant::now() + first;
        while let Some(e) = self.next(until) {
            if let Event::SelectionRequest(e) = e {
                if self.give(&e) {
                    until = Instant::now() + then;
                }
            }
        }
    }

    /// True if it was the text itself that was asked for.
    fn give(&self, e: &SelectionRequestEvent) -> bool {
        let [_, targets, utf8, plain] = self.atoms;
        let to = if e.property == 0 { e.target } else { e.property };
        let text = e.target == utf8 || e.target == plain;
        let ok = if e.target == targets {
            self.x.c.change_property32(PropMode::REPLACE, e.requestor, to, AtomEnum::ATOM, &[targets, utf8, plain]).is_ok()
        } else {
            text && self.x.c.change_property8(PropMode::REPLACE, e.requestor, to, e.target, &self.text).is_ok()
        };
        let a = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time, requestor: e.requestor, selection: e.selection, target: e.target, property: if ok { to } else { 0 } };
        let _ = self.x.c.send_event(false, e.requestor, EventMask::NO_EVENT, a);
        let _ = self.x.c.flush();
        text
    }

    fn give_back(mut self) {
        self.hand_out(Duration::from_millis(500), Duration::from_millis(150));
        // The desktop keeps what is on the clipboard when the window that had it goes. It has to have asked for it before.
        let Some(b) = self.before.take() else { return };
        self.text = b;
        let _ = self.x.c.set_selection_owner(self.win, self.atoms[0], x11rb::CURRENT_TIME);
        self.x.settle();
        self.hand_out(Duration::from_millis(400), Duration::from_millis(60));
    }
}

// The screen, as a film that GStreamer takes from the desktop. GNOME itself needs the library, so it is there.

type Ptr = *mut c_void;

/// How GStreamer describes memory it lends.
#[repr(C)]
struct Lent {
    memory: Ptr,
    flags: c_int,
    data: *mut u8,
    size: usize,
    max: usize,
    more: [Ptr; 8],
}

struct Gst {
    launch: unsafe extern "C" fn(*const c_char, *mut Ptr) -> Ptr,
    by_name: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    set_state: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    pull: unsafe extern "C" fn(Ptr, u64) -> Ptr,
    buffer: unsafe extern "C" fn(Ptr) -> Ptr,
    caps: unsafe extern "C" fn(Ptr) -> Ptr,
    structure: unsafe extern "C" fn(Ptr, u32) -> Ptr,
    int: unsafe extern "C" fn(Ptr, *const c_char, *mut c_int) -> c_int,
    map: unsafe extern "C" fn(Ptr, *mut Lent, c_int) -> c_int,
    unmap: unsafe extern "C" fn(Ptr, *mut Lent),
    drop_sample: unsafe extern "C" fn(Ptr),
    drop_object: unsafe extern "C" fn(Ptr),
}

fn gst() -> Result<&'static Gst, String> {
    static GST: OnceLock<Option<Gst>> = OnceLock::new();
    GST.get_or_init(|| unsafe {
        let open = |n: &CStr| Some(libc::dlopen(n.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL)).filter(|h| !h.is_null());
        let (core, app) = (open(c"libgstreamer-1.0.so.0")?, open(c"libgstapp-1.0.so.0")?);
        let find = |h: Ptr, n: &CStr| Some(libc::dlsym(h, n.as_ptr())).filter(|p| !p.is_null());
        macro_rules! f {
            ($h:expr, $n:literal) => { std::mem::transmute::<Ptr, _>(find($h, $n)?) };
        }
        let init: unsafe extern "C" fn(Ptr, Ptr) = f!(core, c"gst_init");
        init(std::ptr::null_mut(), std::ptr::null_mut());
        Some(Gst {
            launch: f!(core, c"gst_parse_launch"), by_name: f!(core, c"gst_bin_get_by_name"), set_state: f!(core, c"gst_element_set_state"),
            pull: f!(app, c"gst_app_sink_try_pull_sample"), buffer: f!(core, c"gst_sample_get_buffer"), caps: f!(core, c"gst_sample_get_caps"),
            structure: f!(core, c"gst_caps_get_structure"), int: f!(core, c"gst_structure_get_int"), map: f!(core, c"gst_buffer_map"),
            unmap: f!(core, c"gst_buffer_unmap"), drop_sample: f!(core, c"gst_mini_object_unref"), drop_object: f!(core, c"gst_object_unref"),
        })
    }).as_ref().ok_or("GStreamer is missing. Install gstreamer1.0-pipewire".into())
}

/// What a monitor shows, always the newest picture.
struct Film {
    now: Mutex<Option<(Instant, Sample)>>,
    end: AtomicBool,
}

struct Sample(Ptr);

// A sample is only read, and GStreamer counts its owners itself.
unsafe impl Send for Sample {}

impl Drop for Sample {
    fn drop(&mut self) {
        if let Ok(g) = gst() {
            unsafe { (g.drop_sample)(self.0) };
        }
    }
}

impl Sample {
    /// Width, height and pixels, four bytes each.
    fn read<T>(&self, f: impl FnOnce(usize, usize, &[u8]) -> T) -> Option<T> {
        let g = gst().ok()?;
        unsafe {
            let (b, c) = ((g.buffer)(self.0), (g.caps)(self.0));
            if b.is_null() || c.is_null() {
                return None;
            }
            let s = (g.structure)(c, 0);
            let (mut w, mut h) = (0, 0);
            if (g.int)(s, c"width".as_ptr(), &mut w) == 0 || (g.int)(s, c"height".as_ptr(), &mut h) == 0 {
                return None;
            }
            let mut m: Lent = std::mem::zeroed();
            if (g.map)(b, &mut m, 1) == 0 {
                return None;
            }
            let (w, h) = (w as usize, h as usize);
            let out = (m.size >= w * h * 4).then(|| f(w, h, std::slice::from_raw_parts(m.data, w * h * 4)));
            (g.unmap)(b, &mut m);
            out
        }
    }
}

impl Film {
    fn start(fd: i32, node: u32) -> Result<Arc<Film>, String> {
        let g = gst()?;
        let line = format!("pipewiresrc fd={fd} path={node} always-copy=true do-timestamp=true ! videoconvert ! video/x-raw,format=BGRx ! appsink name=out sync=false max-buffers=1 drop=true");
        let line = CString::new(line).map_err(|e| e.to_string())?;
        let (pipe, out) = unsafe {
            let mut e = std::ptr::null_mut();
            let pipe = (g.launch)(line.as_ptr(), &mut e);
            if pipe.is_null() {
                return Err("the screen can't be read: GStreamer has no way to PipeWire".into());
            }
            let out = (g.by_name)(pipe, c"out".as_ptr());
            (g.set_state)(pipe, 4); // Playing.
            (pipe as usize, out as usize)
        };
        let film = Arc::new(Film { now: Mutex::new(None), end: AtomicBool::new(false) });
        let f = film.clone();
        std::thread::spawn(move || unsafe {
            while !f.end.load(SeqCst) {
                let s = (g.pull)(out as Ptr, 100_000_000);
                if !s.is_null() {
                    let old = lock(&f.now).replace((Instant::now(), Sample(s)));
                    drop(old);
                } else {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            *lock(&f.now) = None;
            (g.set_state)(pipe as Ptr, 1); // Off.
            (g.drop_object)(out as Ptr);
            (g.drop_object)(pipe as Ptr);
        });
        let t = Instant::now();
        while lock(&film.now).is_none() {
            if t.elapsed().as_secs() >= 6 {
                film.end.store(true, SeqCst);
                return Err("the desktop sends no picture of the screen".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(film)
    }

    /// Every fourth pixel of a part of the newest picture.
    fn sketch(&self, part: Rect, place: Rect) -> Vec<[u8; 3]> {
        let read = |w: usize, h: usize, px: &[u8]| {
            let (x0, y0, x1, y1) = fine(part, place, w, h);
            (y0..y1).step_by(4).flat_map(|y| (x0..x1).step_by(4).map(move |x| (y * w + x) * 4)).map(|i| [px[i], px[i + 1], px[i + 2]]).collect()
        };
        lock(&self.now).as_ref().and_then(|n| n.1.read(read)).unwrap_or_default()
    }

    /// Hides the bar, and waits until the picture shows what was under it: the ones on the way are from before.
    fn without_bar(&self, place: Rect) -> NoBar {
        let body = from_x11(*lock(&super::ui::BODY));
        let before = self.sketch(body, place);
        let _ = desktop("HideBar", &(true,));
        let out = NoBar;
        let t = Instant::now();
        while !before.is_empty() && t.elapsed().as_millis() < 250 {
            let now = self.sketch(body, place);
            if now.len() != before.len() || now.iter().zip(&before).filter(|(a, b)| a != b).count() * 2 > before.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        out
    }
}

/// Where a part of the screen is in the picture of a monitor: left, top, right and bottom.
fn fine(r: Rect, place: Rect, w: usize, h: usize) -> (usize, usize, usize, usize) {
    let to = |v: i32, from: i32, end: i32, fine: usize| ((v - from).max(0) as usize * fine / (end - from).max(1) as usize).min(fine);
    let (x0, y0) = (to(r.left, place.left, place.right, w), to(r.top, place.top, place.bottom, h));
    (x0, y0, to(r.right, place.left, place.right, w).max(x0), to(r.bottom, place.top, place.bottom, h).max(y0))
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.film.end.store(true, SeqCst);
    }
}

/// Hides the bar as long as it lives.
struct NoBar;

impl Drop for NoBar {
    fn drop(&mut self) {
        let _ = desktop("HideBar", &(false,));
    }
}

/// A part of the screen as fine as the monitor shows it: width, height and pixels.
pub fn look(r: Rect) -> Result<(usize, usize, Vec<u8>), String> {
    let mut unseen = false;
    let out = with(|s| {
        let middle = Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        let Some(s) = s.streams.iter().find(|s| s.place.has(middle)) else {
            unseen = true;
            return Err("I may not see that monitor yet. Ask again, and choose it as well in the window that Ubuntu shows".into());
        };
        let hidden = super::bar_shows().then(|| s.film.without_bar(s.place));
        let now = lock(&s.film.now);
        let out = now.as_ref().and_then(|n| n.1.read(|w, h, px| {
            let (x0, y0, x1, y1) = fine(r, s.place, w, h);
            let (cw, ch) = (x1 - x0, y1 - y0);
            let mut out = Vec::with_capacity(cw * ch * 4);
            (0..ch).for_each(|y| out.extend_from_slice(&px[((y0 + y) * w + x0) * 4..][..cw * 4]));
            (cw, ch, out)
        }));
        drop(now);
        drop(hidden);
        out.filter(|o| o.0 > 0 && o.1 > 0).ok_or("the screen can't be read".into())
    });
    if unseen {
        // The desktop would go on giving the same monitors without asking.
        let _ = std::fs::remove_file(token_file());
        let gone = lock(&OPEN).take();
        if let Some(s) = gone {
            close_path(&s.path);
        }
    }
    out
}

// Recording: the same film, handed to ffmpeg.

static FEEDS: AtomicBool = AtomicBool::new(false);

/// The main monitor, or what the user lets Meow see instead.
fn main_film(s: &Session) -> Arc<Film> {
    let main = desk().monitors.first().map(|m| Point { x: m.left, y: m.top }).unwrap_or_default();
    s.streams.iter().find(|s| s.place.has(main)).unwrap_or(&s.streams[0]).film.clone()
}

/// Size of what `feed` sends, as ffmpeg wants to hear it.
pub fn recorder_input() -> Result<Vec<String>, String> {
    let (w, h) = with(|s| lock(&main_film(s).now).as_ref().and_then(|n| n.1.read(|w, h, _| (w, h))).ok_or("the screen can't be read".into()))?;
    Ok(["-f", "rawvideo", "-pixel_format", "bgr0", "-video_size", &format!("{w}x{h}"), "-framerate", "30", "-i", "pipe:0"].map(String::from).into())
}

/// Sends the screen to the recorder, thirty times a second, until `stop_feed` or until it has enough.
pub fn feed(child: &mut Child) {
    let Some(mut to) = child.stdin.take() else { return };
    let Ok(film) = with(|s| Ok(main_film(s))) else { return };
    FEEDS.store(true, SeqCst);
    std::thread::spawn(move || {
        let (began, mut n, mut px) = (Instant::now(), 0u64, vec![]);
        while FEEDS.load(SeqCst) && !film.end.load(SeqCst) {
            // Read first and sent later: the recorder may be slow, and nobody should wait for it.
            if let Some((_, s)) = lock(&film.now).as_ref() {
                s.read(|_, _, p| {
                    px.clear();
                    px.extend_from_slice(p);
                });
            }
            // As many as belong to the time that passed, so that the video is as long as it took.
            let due = began.elapsed().as_millis() as u64 * 30 / 1000 + 1;
            while n < due {
                if to.write_all(&px).is_err() {
                    FEEDS.store(false, SeqCst);
                    return;
                }
                n += 1;
            }
            std::thread::sleep((Duration::from_millis(n * 1000 / 30)).saturating_sub(began.elapsed()));
        }
        FEEDS.store(false, SeqCst);
    });
}

pub fn stop_feed() {
    FEEDS.store(false, SeqCst);
}

/// Types what the keyboard has, and pastes the rest.
pub fn type_text(s: &str) -> Result<(), String> {
    let x = super::x()?;
    let keys = input::Keys::read(x).ok_or("the keyboard can't be read")?;
    let known = |c: &char| matches!(c, '\n' | '\t') || keys.find(input::sign_of(*c)).is_some();
    let all: Vec<char> = s.replace("\r\n", "\n").chars().collect();
    let mut i = 0;
    while i < all.len() {
        if state::cancelled() {
            return Err("stopped".into());
        }
        if !known(&all[i]) {
            // With the words around it, as far as they need no Enter.
            let n = all[i..].iter().take_while(|c| !matches!(c, '\n' | '\t')).count();
            paste(&all[i..i + n].iter().collect::<String>())?;
            i += n;
            continue;
        }
        match all[i] {
            // A plain Enter would send a half-written message in chat apps.
            '\n' => strike(&[0xffe1, 0xff0d])?,
            '\t' => strike(&[0xff09])?,
            c => strike(&[input::sign_of(c)])?,
        }
        i += 1;
        act::pause(3);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_desk() {
        let d = read_desk(r#"{"size":[1366,768],"monitors":[[0,0,1366,768]],"pointer":[5,6.5],"front":7,"bar":true,"windows":[{"id":7,"pid":12,"title":"Notes","app":"org.gnome.TextEditor","x11":false,"frame":[332,103,700,520],"buffer":[271,48,822,642],"hidden":false,"owner":0}]}"#).unwrap();
        assert_eq!((d.front, d.bar, d.pointer), (7, true, Point { x: 5, y: 6 }));
        assert_eq!(d.windows[0].frame, Rect { left: 332, top: 103, right: 1032, bottom: 623 });
        assert_eq!((d.windows[0].pid, d.windows[0].title.as_str(), d.windows[0].x11), (12, "Notes", false));
        assert!(read_desk("nothing").is_none());
    }

    #[test]
    fn knows_where_a_window_begins() {
        let w = |k: i32| Window {
            scale: 2.0, frame: Rect { left: 100, top: 50, right: 100 + 700 * k, bottom: 50 + 500 * k },
            whole: Rect { left: 100 - 60 * k, top: 50 - 55 * k, right: 100 + 760 * k, bottom: 50 + 565 * k }, ..Default::default()
        };
        assert_eq!(begins(&w(1), 700), (Point { x: 100, y: 50 }, 1.0));
        assert_eq!(begins(&w(1), 820), (Point { x: 40, y: -5 }, 1.0));
        // The desktop counts the pixels of the monitor, and the window its own.
        assert_eq!(begins(&w(2), 700), (Point { x: 100, y: 50 }, 2.0));
        assert_eq!(begins(&w(2), 820), (Point { x: -20, y: -60 }, 2.0));
    }

    #[test]
    fn finds_places_in_a_finer_picture() {
        let place = Rect { left: 1000, top: 0, right: 2000, bottom: 500 };
        // The monitor shows two pixels for each one that the desktop counts.
        assert_eq!(fine(Rect { left: 1100, top: 50, right: 1300, bottom: 600 }, place, 2000, 1000), (200, 100, 600, 1000));
        assert_eq!(fine(Rect { left: 0, top: 0, right: 500, bottom: 10 }, place, 2000, 1000), (0, 0, 0, 20));
    }
}
