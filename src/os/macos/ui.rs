//! The bar on macOS: one panel that floats over everything and takes the keyboard without taking the place of the app in front.
//! Inside, places are in pixels of the sharpest screen. The system counts in points: `scale` pixels each.
use super::cf::{CGPoint, CGRect, Cf, Ref};
use super::input::{MARK, OURS};
use super::setup::{self, Act};
use super::{fonts, front, is_main, later, measure, text, Font, Point, Rect, Win};
use crate::bar::{self, *};
use crate::edit::Edit;
use crate::state::{self, lock, News, View, VIEW};
use crate::{act, agent, capture, log, store, voice};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{class, msg_send, sel};
use std::cell::RefCell;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};

type Id = *mut AnyObject;

/// The bar itself, in points, without the room around it for the shadow.
pub static BODY: Mutex<Rect> = Mutex::new(Rect { left: 0, top: 0, right: 0, bottom: 0 });
/// Whether the main thread has a loop that does what other threads ask for.
pub static RUNS: AtomicBool = AtomicBool::new(false);
/// While Meow clicks on what is under its own bar.
pub static LETS_THROUGH: AtomicBool = AtomicBool::new(false);
/// Whether the bar may have the keyboard now.
static MAY_TYPE: AtomicBool = AtomicBool::new(false);

const CMD: usize = 1 << 20;
const OPTION: usize = 1 << 19;
const CTRL: usize = 1 << 18;
const SHIFT: usize = 1 << 17;

const RETURN: u16 = 36;
const ENTER: u16 = 76;
const ESC: u16 = 53;

#[link(name = "AppKit", kind = "framework")]
extern "C" {}
#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}

type TimerCall = extern "C" fn(Ref, *mut c_void);
type TapCall = extern "C" fn(Ref, u32, Ref, *mut c_void) -> Ref;
type KeyCall = extern "C" fn(Ref, Ref, *mut c_void) -> i32;

#[repr(C)]
struct KeyId(u32, u32);

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRunLoopGetMain() -> Ref;
    fn CFRunLoopAddTimer(l: Ref, t: Ref, mode: Ref);
    fn CFRunLoopAddSource(l: Ref, s: Ref, mode: Ref);
    fn CFRunLoopTimerCreate(a: Ref, at: f64, every: f64, flags: usize, order: isize, call: TimerCall, context: *const c_void) -> Ref;
    fn CFRunLoopTimerSetNextFireDate(t: Ref, at: f64);
    fn CFAbsoluteTimeGetCurrent() -> f64;
    fn CFMachPortCreateRunLoopSource(a: Ref, port: Ref, order: isize) -> Ref;
    static kCFRunLoopCommonModes: Ref;
}
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, call: TapCall, user: *mut c_void) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGEventGetIntegerValueField(e: Ref, field: u32) -> i64;
    fn CGRequestScreenCaptureAccess() -> bool;
}
#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> Ref;
    fn InstallEventHandler(target: Ref, call: KeyCall, n: usize, kinds: *const [u32; 2], user: *mut c_void, to: *mut Ref) -> i32;
    fn RegisterEventHotKey(code: u32, mods: u32, id: KeyId, target: Ref, options: u32, to: *mut Ref) -> i32;
    fn UnregisterEventHotKey(k: Ref) -> i32;
    fn GetEventParameter(e: Ref, name: u32, kind: u32, got: *mut u32, room: usize, size: *mut usize, to: *mut c_void) -> i32;
    fn GetEventKind(e: Ref) -> u32;
}

fn build() -> u64 {
    let made = std::env::current_exe().and_then(std::fs::metadata).and_then(|m| m.modified()).ok();
    made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(1, |d| d.as_secs())
}

/// The shortcuts there are, with their key and what is held with it.
const WAYS: [(&str, u32, u32); 3] = [("Option+Space", 49, 0x800), ("Ctrl+Shift+Space", 49, 0x1200), ("Ctrl+Option+M", 46, 0x1800)];

/// The first shortcut that can be had, from this one on.
fn take_keys(from: usize) -> (usize, Option<Ref>, &'static str) {
    let n = WAYS.len();
    (0..n).map(|i| (from + i) % n).find_map(|i| hotkey(WAYS[i].1, WAYS[i].2, 1).map(|k| (i, Some(k), WAYS[i].0))).unwrap_or((0, None, "the mic button"))
}

struct Line {
    text: String,
    /// What it does. Nothing for a heading.
    what: Option<What>,
    checked: bool,
}

#[derive(Clone, Copy)]
enum What {
    Ask,
    Stop,
    NoCode,
    Shot,
    Record,
    Model(usize),
    Home,
    Auto,
    Setup,
    Log,
    Exit,
}

struct Bar {
    panel: Retained<AnyObject>,
    layer: Retained<AnyObject>,
    /// In the menu bar.
    _status: Retained<AnyObject>,
    timer: Cf,
    tap: Option<Cf>,
    /// Enter and Esc, while a question waits for its answer.
    answers: Vec<Ref>,
    fonts: [Font; 3],
    scale: i32,
    shortcut: &'static str,
    /// The same as the system knows it, and its place in `WAYS`.
    hotkey: Option<Ref>,
    way: usize,
    /// The buttons of the first steps.
    buttons: Vec<Rect>,
    /// The user has put the first steps somewhere, so they stay there.
    settled: bool,
    /// It is open, or still fading away.
    open: bool,
    shown: bool,
    /// Taken away for a moment.
    away: bool,
    /// Where the bar is, without the room around it.
    target: Rect,
    edit: Edit,
    lines: usize,
    last: String,
    close: Rect,
    action: Rect,
    yes: Rect,
    no: Rect,
    place: Option<(i32, i32)>,
    drag: Option<(Point, bool)>,
    selecting: bool,
    stage: Stage,
    asked: bool,
    noticing: bool,
    esc: Option<Instant>,
    pressed: Option<Instant>,
    next_frame: Option<Instant>,
    later: Instant,
    menu: Vec<Line>,
    build: u64,
    newest: u64,
    /// What the menu's lines say it to.
    listener: Retained<AnyObject>,
}

thread_local! {
    static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
}

/// Does something with the bar, and sees to it that the timer comes at the right time. Nothing if the bar is busy with something else.
fn with<R>(f: impl FnOnce(&mut Bar) -> R) -> Option<R> {
    BAR.with(|b| {
        let mut b = b.try_borrow_mut().ok()?;
        let b = b.as_mut()?;
        let r = autoreleasepool(|_| f(b));
        b.plan();
        Some(r)
    })
}

/// The height of the main screen, from which AppKit counts upwards.
fn height() -> f64 {
    super::monitors_main().map_or(0.0, |r| (r.bottom - r.top) as f64)
}

fn mouse() -> CGPoint {
    let p: CGPoint = unsafe { msg_send![class!(NSEvent), mouseLocation] };
    CGPoint { x: p.x, y: height() - p.y }
}

/// The parts of the screens that menu bar and Dock leave free, the main one first, in pixels.
fn free_areas(scale: i32) -> Vec<Rect> {
    let (tall, s) = (height(), scale as f64);
    unsafe {
        let all: Id = msg_send![class!(NSScreen), screens];
        let n: usize = msg_send![all, count];
        (0..n).map(|i| {
            let one: Id = msg_send![all, objectAtIndex: i];
            let r: CGRect = msg_send![one, visibleFrame];
            CGRect::new(r.at.x * s, (tall - r.at.y - r.size.h) * s, r.size.w * s, r.size.h * s).rect()
        }).collect()
    }
}

fn sharpest() -> i32 {
    unsafe {
        let all: Id = msg_send![class!(NSScreen), screens];
        let n: usize = msg_send![all, count];
        (0..n).map(|i| {
            let one: Id = msg_send![all, objectAtIndex: i];
            let s: f64 = msg_send![one, backingScaleFactor];
            s.ceil() as i32
        }).max().unwrap_or(2).clamp(1, 3)
    }
}

impl Bar {
    fn dpi(&self) -> i32 {
        96 * self.scale
    }

    fn px(&self, n: i32) -> i32 {
        n * self.scale
    }

    fn mouse(&self) -> Point {
        let p = mouse();
        Point { x: (p.x * self.scale as f64) as i32, y: (p.y * self.scale as f64) as i32 }
    }

    fn focused(&self) -> bool {
        unsafe { msg_send![&self.panel, isKeyWindow] }
    }

    fn corner(&self, wide: i32, tall: i32) -> (i32, i32) {
        let all = free_areas(self.scale);
        let main = all.first().copied().unwrap_or_default();
        if let Some(settings) = setup::aside().filter(|_| setup::showing() && !self.settled) {
            // Beside the window the user is sent to, or at the edge, so that nothing of macOS is covered.
            let s = settings.map(|r| Rect { left: r.left * self.scale, top: r.top * self.scale, right: r.right * self.scale, bottom: r.bottom * self.scale });
            let area = s.and_then(|s| all.iter().find(|a| a.has(Point { x: (s.left + s.right) / 2, y: (s.top + s.bottom) / 2 })).copied()).unwrap_or(main);
            let gap = self.px(16);
            let at = match s {
                Some(s) if area.right - s.right > s.left - area.left => (s.right + gap, s.top),
                Some(s) => (s.left - gap - wide, s.top),
                None => (area.left + gap, area.top),
            };
            return within(area, at, wide, tall, above(self.dpi()));
        }
        let Some(at) = self.place else { return (main.left + (main.right - main.left - wide) / 2, main.top + self.px(TOP)) };
        let middle = Point { x: at.0 + wide / 2, y: at.1 };
        within(all.iter().find(|a| a.has(middle)).copied().unwrap_or(main), at, wide, tall, above(self.dpi()))
    }

    fn text_wide(&self) -> i32 {
        self.px(WIDE - 85) - text_left(self.dpi())
    }

    /// Where the lines of the field begin. The caret is kept in view.
    fn starts(&mut self) -> Vec<usize> {
        let s = text::breaks(&self.edit.text, self.fonts[0], self.text_wide());
        let caret = s.iter().rposition(|b| *b <= self.edit.at).unwrap_or(0);
        let shown = s.len().min(LINES as usize);
        self.edit.first = self.edit.first.clamp((caret + 1).saturating_sub(shown), caret).min(s.len() - shown);
        s
    }

    fn field(&mut self) -> Field {
        let starts = self.starts();
        let t = &self.edit.text;
        let units = |i: usize| t[..i].encode_utf16().count();
        let (a, b) = self.edit.chosen();
        Field { text: t.clone(), starts: starts.iter().map(|i| units(*i)).collect(), first: self.edit.first, shown: self.lines, from: units(a), to: units(b), line_tall: line_tall(self.fonts[0]) }
    }

    fn set_target(&mut self, r: Rect) {
        self.target = r;
        let s = self.scale;
        *lock(&BODY) = Rect { left: r.left / s, top: r.top / s, right: r.right / s, bottom: r.bottom / s };
    }

    /// Sizes and shows the bar for what it says now.
    fn refresh(&mut self) {
        if setup::showing() {
            *lock(&VIEW) = View::Setup(setup::card(self.shortcut));
        }
        let v = view();
        let running = matches!(v, View::Busy(_) | View::Confirm(_));
        let [font, small, tiny] = self.fonts;
        let (wide, row, pad, dpi) = (self.px(WIDE), self.px(ROW), self.px(LEFT), self.dpi());
        self.lines = if running { 1 } else { self.starts().len().min(LINES as usize) };
        let mut tall = row + line_tall(font) * (self.lines as i32 - 1);
        if let Some(text) = body(&v) {
            let (heard, answer) = parts(&text);
            tall += heard_tall(heard, tiny, wide - 2 * pad, dpi) + measure(answer, small, Some(wide - 2 * pad)).1.min(self.px(420)) + self.px(30);
            if matches!(v, View::Confirm(_)) {
                tall += self.px(50);
            }
        }
        self.buttons.clear();
        if let View::Setup(card) = &v {
            let at = places(card, self.fonts, dpi, wide);
            (tall, self.buttons) = (at.tall, at.buttons);
        }
        let (left, top) = self.corner(wide, tall);
        let p = |n: i32| n * self.scale;
        let button = |right: i32| Rect { left: right - p(116), top: tall - p(54), right, bottom: tall - p(18) };
        let side = |right: i32, size: i32| Rect { left: right - p(size), top: (row - p(38)) / 2, right, bottom: (row + p(38)) / 2 };
        (self.yes, self.no) = if matches!(v, View::Confirm(_)) { (button(wide - p(20)), button(wide - p(146))) } else { Default::default() };
        (self.close, self.action) = (side(wide - p(12), 30), side(wide - p(44), 38));
        self.set_target(Rect { left, top, right: left + wide, bottom: top + tall });
        // The first steps stay in view, but never over what macOS asks: its messages are plain windows.
        // Only where there is no room beside them the steps are one as well.
        let covers = setup::aside().flatten().is_some_and(|r| {
            let b = *lock(&BODY);
            b.left < r.right && r.left < b.right && b.top < r.bottom && r.top < b.bottom
        });
        let level = if !matches!(v, View::Setup(_)) { 25isize } else if covers { 0 } else { 3 };
        let _: () = unsafe { msg_send![&self.panel, setLevel: level] };
        if running || matches!(v, View::Reply(_)) {
            self.open = true;
        }
        if self.open {
            self.appear();
        }
        // A question is answered from the keyboard, whatever window has it: Enter is yes, Esc is no.
        let asked = matches!(v, View::Confirm(_));
        if asked != self.asked {
            self.asked = asked;
            for k in self.answers.drain(..) {
                unsafe { UnregisterEventHotKey(k) };
            }
            if asked {
                self.answers = [(RETURN, 2), (ENTER, 2), (ESC, 3)].into_iter().filter_map(|(code, id)| hotkey(code as u32, 0, id)).collect();
            }
        }
        if running && self.focused() {
            self.hand_over();
        }
    }

    /// Gives the keyboard back to the window the user was in. Only a panel that goes away lets go of it, so it does, for no time at all.
    fn hand_over(&mut self) {
        MAY_TYPE.store(false, SeqCst);
        unsafe {
            let _: () = msg_send![&self.panel, orderOut: std::ptr::null::<AnyObject>()];
            if self.shown && !self.away {
                let _: () = msg_send![&self.panel, orderFrontRegardless];
            }
            // If Meow was just started, it may be the app in front itself.
            let app: Id = msg_send![class!(NSApplication), sharedApplication];
            let active: bool = msg_send![app, isActive];
            if active {
                later(|| {
                    let f = front();
                    std::thread::spawn(move || super::bring_forward(f));
                });
            }
        }
    }

    /// Starts the animation, from the beginning if the bar was away.
    fn appear(&mut self) {
        if self.stage.open < 0.02 {
            self.stage = Stage { tall: self.px(ROW) as f32, ..Default::default() };
        }
        (self.stage.closing, self.stage.fast) = (false, true);
        if !self.shown {
            self.frame(); // So that it comes up in the right place.
            self.shown = true;
            super::BAR_SHOWS.store(true, SeqCst);
            let _: () = unsafe { msg_send![&self.panel, orderFrontRegardless] };
        }
        self.soon();
    }

    /// Paints once everything that waits has been dealt with.
    fn soon(&mut self) {
        self.next_frame = Some(Instant::now());
    }

    fn take_keyboard(&mut self) {
        MAY_TYPE.store(true, SeqCst);
        let _: () = unsafe { msg_send![&self.panel, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()] };
    }

    fn open_bar(&mut self) {
        if matches!(view(), View::Busy(_) | View::Confirm(_)) {
            return;
        }
        if !self.open && matches!(view(), View::Input) && setup::needed() {
            self.settled = false;
            setup::begin(self.shortcut);
        }
        agent::get_ready();
        if store::talks() && !voice::chatting() {
            voice::warm();
        }
        self.open = true;
        self.refresh();
        self.take_keyboard();
    }

    fn hide_bar(&mut self) {
        // Whoever closes the first steps with all that is needed has seen enough of them.
        if setup::showing() {
            log::line("setup: closed");
            if setup::usable() {
                store::set_set_up(true);
            }
        }
        voice::cancel();
        lock(&state::ANSWERED_TEXT).clear();
        (self.stage.closing, self.stage.fast) = (true, true);
        self.open = false;
        *lock(&VIEW) = View::Input;
        self.edit.set("");
        self.soon();
        if self.focused() {
            self.hand_over();
        }
    }

    /// A button of the first steps.
    fn step_button(&mut self, i: usize) {
        match setup::button(i, self.shortcut) {
            Some(Act::OtherKeys) => {
                if let Some(k) = self.hotkey.take() {
                    unsafe { UnregisterEventHotKey(k) };
                }
                (self.way, self.hotkey, self.shortcut) = take_keys(self.way + 1);
                store::set_keys(self.way);
                self.refresh();
            }
            Some(Act::Try) => {
                *lock(&VIEW) = View::Input;
                self.submit("open calculator".into(), false);
            }
            Some(Act::Done) => self.hide_bar(),
            Some(a) => {
                self.settled = false;
                setup::act(a);
                self.refresh();
            }
            None => {}
        }
    }

    fn listen(&mut self, hold: bool) {
        self.edit.set("");
        lock(&state::ANSWERED_TEXT).clear();
        agent::get_ready();
        voice::listen(hold);
        self.refresh();
    }

    /// Back to typing.
    fn stop_listening(&mut self) {
        voice::cancel();
        let last = std::mem::take(&mut *lock(&state::ANSWERED_TEXT));
        *lock(&VIEW) = if last.is_empty() { View::Input } else { View::Reply(last) };
        self.refresh();
    }

    fn submit(&mut self, task: String, spoken: bool) {
        let task = task.trim().to_string();
        if task.is_empty() || matches!(view(), View::Busy(_) | View::Confirm(_)) {
            return;
        }
        // In voice mode the microphone stays open.
        let chat = voice::chatting();
        if !chat && !spoken {
            voice::cancel();
        }
        self.edit.set("");
        self.last.clone_from(&task);
        state::CANCEL.store(false, SeqCst);
        *lock(&VIEW) = View::Busy("Looking".into());
        self.refresh();
        bar::work_on(task, spoken, chat);
    }

    /// Moves everything on by the time that passed, and paints it.
    fn frame(&mut self) {
        let mut v = view();
        let text = body(&v).unwrap_or_default();
        if matches!(v, View::Listening(_)) && !self.edit.text.is_empty() {
            v = View::Input; // Typing in voice mode.
        }
        let field = self.field();
        let scene = Scene { fonts: self.fonts, dpi: self.dpi(), target: self.target, mouse: self.mouse(), dragged: self.drag.is_some_and(|d| d.1), shortcut: self.shortcut };
        match step(&mut self.stage, &v, text, &field, &scene) {
            Some(wait) => {
                self.put();
                self.see_mouse();
                self.next_frame = Some(Instant::now() + Duration::from_millis(wait as u64));
            }
            None => {
                self.next_frame = None;
                self.shown = false;
                super::BAR_SHOWS.store(false, SeqCst);
                let _: () = unsafe { msg_send![&self.panel, orderOut: std::ptr::null::<AnyObject>()] };
            }
        }
    }

    /// Clicks on the shadow go to what is under it.
    fn see_mouse(&self) {
        let (p, t, dpi) = (self.mouse(), self.target, self.dpi());
        let cat = Rect { left: t.left + cat_left(dpi) + 5 * cell(dpi), top: t.top - above(dpi), right: t.left + cat_left(dpi) + 52 * cell(dpi), bottom: t.top };
        let through = LETS_THROUGH.load(SeqCst) || !(self.drag.is_some() || self.selecting || t.has(p) || cat.has(p));
        let _: () = unsafe { msg_send![&self.panel, setIgnoresMouseEvents: through] };
    }

    /// Shows the painted bar. It drops in from above as it fades in.
    fn put(&mut self) {
        let (m, k, s) = (self.px(M), self.scale as f32, self.scale as f64);
        let e = 1.0 - (1.0 - self.stage.open).powi(2);
        let top = self.target.top + self.stage.lag.round() as i32 - m - ((1.0 - e) * 16.0 * k) as i32;
        let left = self.target.left - m;
        let Some(c) = self.stage.canvas.as_mut() else { return };
        let (w, h) = (c.w, c.h);
        let Some(i) = text::image(c.pixels(), w, h) else { return };
        let (wide, tall) = (w as f64 / s, h as f64 / s);
        let at = CGRect::new(left as f64 / s, height() - top as f64 / s - tall, wide, tall);
        unsafe {
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            let _: () = msg_send![&self.panel, setFrame: at, display: false];
            let _: () = msg_send![&self.panel, setAlphaValue: e as f64];
            let _: () = msg_send![&self.layer, setContents: i.raw() as *const AnyObject];
            let _: () = msg_send![class!(CATransaction), commit];
        }
    }

    /// The lines of the menu, as things are now.
    fn menu_lines(&self) -> Vec<Line> {
        let running = matches!(view(), View::Busy(_) | View::Confirm(_));
        let mut lines = vec![];
        let mut add = |text: String, what: Option<What>, checked: bool| lines.push(Line { text, what, checked });
        if running { add("Stop (Esc twice)".into(), Some(What::Stop), false) } else { add(format!("Ask Meow   {}", self.shortcut), Some(What::Ask), false) }
        if let Some(l) = crate::code::line() {
            add(l, None, false);
            add("Stop coding".into(), Some(What::NoCode), false);
        }
        add("Take a screenshot".into(), Some(What::Shot), false);
        add(if capture::recording().is_some() { "Stop recording" } else { "Record the screen" }.into(), Some(What::Record), false);
        add(String::new(), None, false);
        add("Model".into(), None, false);
        let now = store::model();
        for (i, (id, name)) in store::MODELS.iter().enumerate() {
            add(name.to_string(), Some(What::Model(i)), *id == now);
        }
        add(String::new(), None, false);
        add("Used by Meow only".into(), None, false);
        store::own_usage().into_iter().for_each(|l| add(l, None, false));
        add(store::plan_title().into(), None, false);
        store::plan_limits().into_iter().for_each(|l| add(l, None, false));
        add(String::new(), None, false);
        add(if setup::usable() { "Set up Meow again" } else { "Finish setting up Meow" }.into(), Some(What::Setup), false);
        if self.place.is_some() {
            add("Put the bar back at the top".into(), Some(What::Home), false);
        }
        add("Start when I log in".into(), Some(What::Auto), super::starts_by_itself());
        add("Open log".into(), Some(What::Log), false);
        add("Exit Meow".into(), Some(What::Exit), false);
        lines
    }

    fn chosen(&mut self, w: What) {
        let running = matches!(view(), View::Busy(_) | View::Confirm(_));
        match w {
            What::Ask => self.open_bar(),
            What::Stop => state::cancel(),
            What::NoCode => drop(crate::code::stop()),
            What::Home => {
                self.place = None;
                store::set_place(None);
                self.refresh();
            }
            What::Shot | What::Record if !running => {
                let o = if matches!(w, What::Shot) { capture::Order::Shot } else if capture::recording().is_some() { capture::Order::Stop } else { capture::Order::Record };
                std::thread::spawn(move || {
                    act::pause(200);
                    state::show(View::Reply(capture::carry_out(o).unwrap_or_else(|e| e)));
                });
            }
            What::Shot | What::Record => {}
            What::Auto => super::start_by_itself(!super::starts_by_itself()),
            What::Setup if !running => {
                voice::cancel();
                self.settled = false;
                if setup::usable() { setup::begin_anew(self.shortcut) } else { setup::begin(self.shortcut) }
                self.open_bar();
            }
            What::Setup => {}
            What::Log => {
                super::open_file(&store::dir().join("meow.log"));
            }
            What::Model(i) => {
                store::set_model(store::MODELS[i].0);
                agent::get_ready(); // With the new model.
            }
            What::Exit => later(end),
        }
    }

    /// Where in the text a point of the bar is.
    fn spot(&mut self, p: Point) -> usize {
        let starts = self.starts();
        let one = line_tall(self.fonts[0]);
        let n = (p.y - (self.px(ROW) - one) / 2).div_euclid(one).clamp(0, self.lines as i32 - 1) as usize + self.edit.first;
        let n = n.min(starts.len() - 1);
        self.spot_in(&starts, n, p.x)
    }

    /// The place in one line that is nearest to this one from the left.
    fn spot_in(&self, starts: &[usize], n: usize, x: i32) -> usize {
        let line = &self.edit.text[starts[n]..starts.get(n + 1).copied().unwrap_or(self.edit.text.len())];
        // The end of a line that was broken is the beginning of the next.
        let line = if n + 1 < starts.len() { line.strip_suffix(['\n', ' ']).unwrap_or(line) } else { line };
        let x = x - text_left(self.dpi());
        let far = |i: usize| (measure(&line[..i], self.fonts[0], None).0 - x).abs();
        starts[n] + line.char_indices().map(|(i, _)| i).chain([line.len()]).min_by_key(|i| far(*i)).unwrap_or(0)
    }

    /// A key while the bar has the keyboard. False if it means nothing here.
    fn key(&mut self, code: u16, mods: usize, sign: &str) -> bool {
        let (shift, cmd, option, ctrl) = (mods & SHIFT != 0, mods & CMD != 0, mods & OPTION != 0, mods & CTRL != 0);
        if matches!(view(), View::Busy(_) | View::Confirm(_)) {
            return false;
        }
        if let View::Setup(card) = view() {
            match code {
                RETURN | ENTER if card.main => self.step_button(0),
                ESC => self.hide_bar(),
                _ => return false,
            }
            return true;
        }
        let end = self.edit.text.len();
        let listening = matches!(view(), View::Listening(_));
        let starts = self.starts();
        let line = starts.iter().rposition(|b| *b <= self.edit.at).unwrap_or(0);
        let line_end = starts.get(line + 1).map_or(end, |n| n - 1);
        match code {
            RETURN | ENTER if shift => self.edit.insert("\n"),
            RETURN | ENTER => {
                let t = self.edit.text.clone();
                if listening && t.trim().is_empty() { voice::finish() } else { self.submit(t, false) }
                return true;
            }
            ESC => {
                if listening { self.stop_listening() } else { self.hide_bar() }
                return true;
            }
            126 if cmd => self.edit.go(0, shift),
            125 if cmd => self.edit.go(end, shift),
            126 if starts.len() == 1 => {
                let last = self.last.clone();
                self.edit.set(&last);
            }
            126 | 125 => {
                let to = if code == 126 { line.checked_sub(1) } else { Some(line + 1).filter(|n| *n < starts.len()) };
                if let Some(n) = to {
                    let x = measure(&self.edit.text[starts[line]..self.edit.at], self.fonts[0], None).0 + text_left(self.dpi());
                    let to = self.spot_in(&starts, n, x);
                    self.edit.go(to, shift);
                }
            }
            123 | 124 => {
                let on = code == 124;
                let (a, b) = self.edit.chosen();
                let to = if cmd { if on { line_end } else { starts[line] } } else if !shift && a != b { if on { b } else { a } } else { self.edit.step(on, option) };
                self.edit.go(to, shift);
            }
            115 => self.edit.go(starts[line], shift),
            119 => self.edit.go(line_end, shift),
            51 if cmd => {
                if self.edit.at == self.edit.from {
                    self.edit.from = starts[line];
                }
                self.edit.insert("");
            }
            51 => self.edit.erase(false, option),
            117 => self.edit.erase(true, option),
            _ if cmd => match sign.to_lowercase().as_str() {
                "a" => (self.edit.from, self.edit.at) = (0, end),
                "c" | "x" => {
                    let (a, b) = self.edit.chosen();
                    if a != b {
                        super::copy_text(&self.edit.text[a..b]);
                        if sign.eq_ignore_ascii_case("x") {
                            self.edit.insert("");
                        }
                    }
                }
                "v" => {
                    let t = super::copied_text().unwrap_or_default().replace("\r\n", "\n").replace('\r', "\n");
                    self.typed(&t);
                }
                _ => return false,
            },
            _ => {
                // AppKit has numbers of its own for keys that write nothing.
                let t: String = sign.chars().filter(|c| !c.is_control() && !('\u{f700}'..='\u{f8ff}').contains(c)).collect();
                if ctrl || t.is_empty() {
                    return false;
                }
                self.typed(&t);
                return true;
            }
        }
        self.changed();
        true
    }

    fn typed(&mut self, t: &str) {
        self.edit.insert(t);
        if matches!(view(), View::Listening(_)) && !voice::chatting() {
            let kept = std::mem::take(&mut self.edit);
            self.stop_listening(); // Typing instead.
            self.edit = kept;
        }
        self.changed();
    }

    fn changed(&mut self) {
        let n = self.starts().len().min(LINES as usize);
        self.stage.fast = true;
        if n != self.lines { self.refresh() } else { self.soon() }
    }

    fn shortcut(&mut self, down: bool) {
        let listening = matches!(view(), View::Listening(_));
        if !down {
            if self.pressed.take().is_some_and(|p| p.elapsed().as_millis() > 450) && listening && !voice::chatting() {
                voice::finish(); // Let go: that was all.
            }
            return;
        }
        if self.pressed.is_some() {
            return; // It is still held down.
        }
        match view() {
            View::Busy(_) | View::Confirm(_) => {}
            View::Setup(_) => {
                if self.open && setup::pressed() { self.refresh() } else { self.open_bar() }
            }
            // The shortcut never closes the microphone of voice mode.
            View::Listening(_) => {
                if !(self.open && self.focused()) && voice::chatting() { self.open_bar() } else { voice::finish() }
            }
            // Once for typing, held down or again for talking.
            _ => {
                if self.open && self.focused() { self.listen(false) } else { self.open_bar() }
                self.pressed = Some(Instant::now());
            }
        }
    }

    /// Held down for a moment, the shortcut is for talking.
    fn look_at_keys(&mut self) {
        if self.pressed.is_some_and(|p| p.elapsed().as_millis() > 260) && matches!(view(), View::Input | View::Reply(_)) {
            self.listen(true);
        }
    }

    /// Has the system tell of every key while a task or a conversation runs, and only then.
    fn notice(&mut self) {
        let on = self.watching();
        if self.noticing == on {
            return;
        }
        if on && self.tap.is_none() && super::trusted() {
            // Only listens, and only to keys that go down.
            self.tap = Cf::own(unsafe { CGEventTapCreate(1, 1, 1, 1 << 10, on_any_key, std::ptr::null_mut()) });
            if let Some(source) = self.tap.as_ref().and_then(|t| Cf::own(unsafe { CFMachPortCreateRunLoopSource(std::ptr::null(), t.raw(), 0) })) {
                unsafe { CFRunLoopAddSource(CFRunLoopGetMain(), source.raw(), kCFRunLoopCommonModes) };
            }
        }
        if let Some(t) = &self.tap {
            unsafe { CGEventTapEnable(t.raw(), on) };
        }
        self.noticing = on;
    }

    /// Esc twice stops, whatever window has the keyboard. Meow's own keys don't count.
    fn any_key(&mut self, code: u16) {
        if code != ESC {
            self.esc = None;
        } else if !self.asked && self.watching() {
            if self.esc.take().is_some_and(|t| t.elapsed().as_millis() < 700) {
                match view() {
                    View::Busy(_) | View::Confirm(_) => state::cancel(),
                    _ if voice::chatting() => self.stop_listening(),
                    _ => {}
                }
            } else {
                self.esc = Some(Instant::now());
            }
        }
    }

    fn watching(&self) -> bool {
        matches!(view(), View::Busy(_) | View::Confirm(_)) || voice::chatting()
    }

    fn mouse_down(&mut self, shift: bool) {
        let m = self.mouse();
        let p = Point { x: m.x - self.target.left, y: m.y - self.target.top };
        let running = matches!(view(), View::Busy(_) | View::Confirm(_));
        if !running && !self.focused() {
            self.take_keyboard();
        }
        let (l, r) = (text_left(self.dpi()), text_left(self.dpi()) + self.text_wide());
        let text_bottom = self.px(ROW) + line_tall(self.fonts[0]) * (self.lines as i32 - 1);
        // With nothing typed there is nothing to select: the bar can be taken there too.
        if !running && !self.edit.text.is_empty() && p.x >= l && p.x < r && p.y >= 0 && p.y < text_bottom {
            let to = self.spot(p);
            self.edit.go(to, shift);
            self.selecting = true;
            self.changed();
        } else {
            self.drag = Some((p, false));
        }
    }

    fn mouse_moved(&mut self) {
        let p = self.mouse();
        if self.selecting {
            let to = self.spot(Point { x: p.x - self.target.left, y: p.y - self.target.top });
            self.edit.go(to, true);
            return self.soon();
        }
        let Some((at, moved)) = self.drag else { return };
        let to = (p.x - at.x, p.y - at.y);
        if !moved && (to.0 - self.target.left).abs().max((to.1 - self.target.top).abs()) < self.px(6) {
            return; // A click with an unsteady hand.
        }
        (self.drag, self.place) = (Some((at, true)), Some(to));
        self.settled = true;
        let (w, h) = (self.target.right - self.target.left, self.target.bottom - self.target.top);
        let (left, top) = self.corner(w, h);
        self.set_target(Rect { left, top, right: left + w, bottom: top + h });
        self.soon();
    }

    fn mouse_up(&mut self) {
        if std::mem::take(&mut self.selecting) {
            return;
        }
        match self.drag.take() {
            Some((_, true)) => {
                self.place = Some((self.target.left, self.target.top));
                store::set_place(self.place);
            }
            Some(_) => {
                let m = self.mouse();
                self.clicked(Point { x: m.x - self.target.left, y: m.y - self.target.top });
            }
            None => {}
        }
    }

    fn clicked(&mut self, p: Point) {
        let running = matches!(view(), View::Busy(_) | View::Confirm(_));
        if setup::showing() {
            if let Some(i) = self.buttons.iter().position(|b| b.has(p)) {
                self.step_button(i);
            } else if self.close.has(p) {
                self.hide_bar();
            }
        } else if self.yes.has(p) {
            state::answer(true);
        } else if self.no.has(p) {
            state::answer(false);
        } else if self.close.has(p) {
            if running { state::cancel() } else { self.hide_bar() }
        } else if self.action.has(p) {
            let t = self.edit.text.clone();
            match view() {
                View::Busy(_) => state::cancel(),
                View::Confirm(_) => {}
                View::Listening(_) if t.trim().is_empty() => self.stop_listening(),
                _ if t.trim().is_empty() => self.listen(false),
                _ => self.submit(t, false),
            }
        }
    }

    fn wheel(&mut self, up: bool) {
        let starts = self.starts();
        if starts.len() > self.lines {
            // The caret goes along, as it is always in view.
            let first = if up { self.edit.first.saturating_sub(1) } else { (self.edit.first + 1).min(starts.len() - self.lines) };
            self.edit.first = first;
            let to = starts[if up { first } else { (first + self.lines - 1).min(starts.len() - 1) }];
            self.edit.go(to, false);
            self.changed();
        }
    }

    fn told(&mut self, n: News) {
        match n {
            News::Refresh => self.refresh(),
            News::Heard => match bar::heard() {
                Next::Nothing => {}
                Next::Refresh => self.refresh(),
                Next::StopListening => self.stop_listening(),
                Next::Submit(words) => self.submit(words, true),
            },
            News::Talking => {
                let f = front();
                if voice::chatting() && !f.is_invalid() {
                    agent::look_ahead(super::to_number(f));
                }
            }
        }
    }

    fn now_and_then(&mut self) {
        voice::unstick();
        // A newer Meow was installed: it takes over, but never while this one is in use.
        let now = build();
        let whole = std::mem::replace(&mut self.newest, now) == now; // Not in the middle of being copied.
        let used = self.open || voice::chatting() || self.watching() || capture::recording().is_some() || crate::code::running();
        if now > 1 && now != self.build && whole && !used {
            self.build = now; // Once is enough.
            log::line("a newer Meow takes over");
            // Started as an app of its own, so that it has its own permissions.
            let _ = match (super::bundle(), std::env::current_exe()) {
                (Some(app), _) => std::process::Command::new("/usr/bin/open").arg("-n").arg(app).args(["--args", "--quiet"]).spawn(),
                (None, Ok(exe)) => std::process::Command::new(exe).arg("--quiet").spawn(),
                (None, Err(e)) => Err(e),
            };
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.next_frame.is_some_and(|t| t <= now) {
            self.frame();
        }
        if self.later <= now {
            self.now_and_then();
            self.later = now + Duration::from_secs(3);
        }
        self.look_at_keys();
    }

    /// Sets the timer to what comes next.
    fn plan(&mut self) {
        self.notice();
        let mut at = self.next_frame.map_or(self.later, |t| t.min(self.later));
        if self.pressed.is_some() {
            at = at.min(Instant::now() + Duration::from_millis(25));
        }
        let wait = at.saturating_duration_since(Instant::now()).as_secs_f64();
        unsafe { CFRunLoopTimerSetNextFireDate(self.timer.raw(), CFAbsoluteTimeGetCurrent() + wait) };
    }
}

/// Another thread has news for the bar.
pub fn told(n: News) {
    if with(|b| b.told(n)).is_none() && RUNS.load(SeqCst) {
        later(move || {
            with(|b| b.told(n));
        });
    }
}

/// The bar goes out of the way for a moment, or comes back.
pub fn put_away(yes: bool) {
    with(|b| {
        b.away = yes;
        unsafe {
            if yes {
                let _: () = msg_send![&b.panel, orderOut: std::ptr::null::<AnyObject>()];
            } else if b.shown {
                let _: () = msg_send![&b.panel, orderFrontRegardless];
            }
        }
    });
}

pub fn see_mouse() {
    with(|b| b.see_mouse());
}

extern "C" fn on_timer(_: Ref, _: *mut c_void) {
    with(Bar::tick);
}

extern "C" fn on_any_key(_: Ref, kind: u32, e: Ref, _: *mut c_void) -> Ref {
    if kind != 10 {
        // The system turned it off, as it was too slow for once.
        with(|b| if let Some(t) = b.tap.as_ref().filter(|_| b.noticing) { unsafe { CGEventTapEnable(t.raw(), true) } });
        return e;
    }
    let (code, again, mark) = unsafe { (CGEventGetIntegerValueField(e, 9), CGEventGetIntegerValueField(e, 8), CGEventGetIntegerValueField(e, MARK)) };
    if again == 0 && mark != OURS {
        with(|b| b.any_key(code as u16));
    }
    e
}

const fn four(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

/// A shortcut for the whole system.
fn hotkey(code: u32, mods: u32, id: u32) -> Option<Ref> {
    let mut k = std::ptr::null();
    (unsafe { RegisterEventHotKey(code, mods, KeyId(four(b"meow"), id), GetApplicationEventTarget(), 0, &mut k) } == 0).then_some(k)
}

extern "C" fn on_hotkey(_: Ref, e: Ref, _: *mut c_void) -> i32 {
    let mut id = KeyId(0, 0);
    let none = std::ptr::null_mut();
    unsafe { GetEventParameter(e, four(b"----"), four(b"hkid"), none, size_of::<KeyId>(), std::ptr::null_mut(), &mut id as *mut KeyId as *mut c_void) };
    let down = unsafe { GetEventKind(e) } == 5;
    match id.1 {
        1 => drop(with(|b| b.shortcut(down))),
        2 | 3 if down => state::answer(id.1 == 2),
        _ => {}
    }
    0
}

/// Puts Meow on the list of those that may see the screen, and has macOS ask the user, the first time.
pub fn ask_to_see() {
    unsafe { CGRequestScreenCaptureAccess() };
}

fn event_text(e: Id) -> String {
    let s: *const AnyObject = unsafe { msg_send![e, characters] };
    Cf::hold(s as Ref).and_then(|s| s.text()).unwrap_or_default()
}

fn pressed(e: Id) -> bool {
    let (code, mods): (u16, usize) = unsafe { (msg_send![e, keyCode], msg_send![e, modifierFlags]) };
    let sign = event_text(e);
    with(|b| b.key(code, mods, &sign)).unwrap_or(false)
}

extern "C-unwind" fn yes(_: &AnyObject, _: Sel) -> Bool {
    Bool::YES
}
extern "C-unwind" fn first_mouse(_: &AnyObject, _: Sel, _: Id) -> Bool {
    Bool::YES
}
extern "C-unwind" fn may_type(_: &AnyObject, _: Sel) -> Bool {
    Bool::new(MAY_TYPE.load(SeqCst))
}
extern "C-unwind" fn key_down(_: &AnyObject, _: Sel, e: Id) {
    pressed(e);
}
extern "C-unwind" fn key_equivalent(_: &AnyObject, _: Sel, e: Id) -> Bool {
    let mods: usize = unsafe { msg_send![e, modifierFlags] };
    Bool::new(mods & CMD != 0 && pressed(e))
}
extern "C-unwind" fn mouse_down(_: &AnyObject, _: Sel, e: Id) {
    let mods: usize = unsafe { msg_send![e, modifierFlags] };
    if mods & CTRL != 0 {
        return pop_up();
    }
    with(|b| b.mouse_down(mods & SHIFT != 0));
}
extern "C-unwind" fn mouse_dragged(_: &AnyObject, _: Sel, _: Id) {
    with(Bar::mouse_moved);
}
extern "C-unwind" fn mouse_up(_: &AnyObject, _: Sel, _: Id) {
    with(Bar::mouse_up);
}
extern "C-unwind" fn right_down(_: &AnyObject, _: Sel, _: Id) {
    pop_up();
}
extern "C-unwind" fn wheel(_: &AnyObject, _: Sel, e: Id) {
    let y: f64 = unsafe { msg_send![e, scrollingDeltaY] };
    if y.abs() > 0.9 {
        with(|b| b.wheel(y > 0.0));
    }
}
extern "C-unwind" fn menu_opens(_: &AnyObject, _: Sel, menu: Id) {
    with(|b| {
        b.menu = b.menu_lines();
        fill(menu, &b.menu, &b.listener);
    });
}
extern "C-unwind" fn menu_chosen(_: &AnyObject, _: Sel, item: Id) {
    let n: isize = unsafe { msg_send![item, tag] };
    with(|b| if let Some(w) = b.menu.get(n as usize).and_then(|l| l.what) { b.chosen(w) });
}
/// Meow was opened once more, from the Finder or the Dock.
extern "C-unwind" fn reopened(_: &AnyObject, _: Sel, _: Id, _: Bool) -> Bool {
    with(Bar::open_bar);
    Bool::NO
}
extern "C-unwind" fn may_end(_: &AnyObject, _: Sel, _: Id) -> usize {
    finish();
    1
}

fn fill(menu: Id, lines: &[Line], listener: &AnyObject) {
    unsafe {
        let _: () = msg_send![menu, removeAllItems];
        for (i, l) in lines.iter().enumerate() {
            if l.text.is_empty() {
                let line: Id = msg_send![class!(NSMenuItem), separatorItem];
                let _: () = msg_send![menu, addItem: line];
                continue;
            }
            let action = l.what.map(|_| sel!(meowChosen:));
            let item: Id = msg_send![menu, addItemWithTitle: Cf::string(&l.text).raw() as *const AnyObject, action: action, keyEquivalent: Cf::string("").raw() as *const AnyObject];
            let _: () = msg_send![item, setTarget: listener];
            let _: () = msg_send![item, setTag: i as isize];
            let _: () = msg_send![item, setState: l.checked as isize];
        }
    }
}

/// The menu at the mouse. It runs on its own until it is closed, so nothing may be held meanwhile.
fn pop_up() {
    let Some(listener) = with(|b| b.listener.clone()) else { return };
    unsafe {
        let menu: Id = msg_send![class!(NSMenu), new];
        let Some(menu) = Retained::from_raw(menu) else { return };
        let _: () = msg_send![&menu, setDelegate: &*listener];
        let at: CGPoint = msg_send![class!(NSEvent), mouseLocation];
        let none: *const AnyObject = std::ptr::null();
        let _: bool = msg_send![&menu, popUpMenuPositioningItem: none, atLocation: at, inView: none];
    }
}

fn new_class(name: &std::ffi::CStr, parent: &AnyClass, add: impl FnOnce(&mut ClassBuilder)) -> &'static AnyClass {
    let mut c = ClassBuilder::new(name, parent).expect("a class that is not there yet");
    add(&mut c);
    c.register()
}

fn make(class: &AnyClass) -> Result<Retained<AnyObject>, String> {
    unsafe { Retained::from_raw(msg_send![class, new]) }.ok_or("the bar can't be made".into())
}

/// Puts the parts of the bar together.
fn assemble() -> Result<Bar, String> {
    unsafe {
        let panel_class = new_class(c"MeowPanel", class!(NSPanel), |c| c.add_method(sel!(canBecomeKeyWindow), may_type as extern "C-unwind" fn(_, _) -> _));
        let view_class = new_class(c"MeowView", class!(NSView), |c| {
            c.add_method(sel!(acceptsFirstResponder), yes as extern "C-unwind" fn(_, _) -> _);
            c.add_method(sel!(acceptsFirstMouse:), first_mouse as extern "C-unwind" fn(_, _, _) -> _);
            c.add_method(sel!(keyDown:), key_down as extern "C-unwind" fn(_, _, _));
            c.add_method(sel!(performKeyEquivalent:), key_equivalent as extern "C-unwind" fn(_, _, _) -> _);
            c.add_method(sel!(mouseDown:), mouse_down as extern "C-unwind" fn(_, _, _));
            c.add_method(sel!(mouseDragged:), mouse_dragged as extern "C-unwind" fn(_, _, _));
            c.add_method(sel!(mouseUp:), mouse_up as extern "C-unwind" fn(_, _, _));
            c.add_method(sel!(rightMouseDown:), right_down as extern "C-unwind" fn(_, _, _));
            c.add_method(sel!(scrollWheel:), wheel as extern "C-unwind" fn(_, _, _));
        });
        let listener_class = new_class(c"MeowListener", class!(NSObject), |c| {
            c.add_method(sel!(menuNeedsUpdate:), menu_opens as extern "C-unwind" fn(_, _, _));
            c.add_method(sel!(meowChosen:), menu_chosen as extern "C-unwind" fn(_, _, _));
            c.add_method(sel!(applicationShouldHandleReopen:hasVisibleWindows:), reopened as extern "C-unwind" fn(_, _, _, _) -> _);
            c.add_method(sel!(applicationShouldTerminate:), may_end as extern "C-unwind" fn(_, _, _) -> _);
        });
        let listener = make(listener_class)?;
        let app: Id = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, setDelegate: &*listener];

        let p: Id = msg_send![panel_class, alloc];
        // Without a frame, and without making Meow the app in front.
        let p: Id = msg_send![p, initWithContentRect: CGRect::new(0.0, 0.0, 10.0, 10.0), styleMask: 1usize << 7, backing: 2usize, defer: false];
        let panel = Retained::from_raw(p).ok_or("the bar can't be made")?;
        let clear: Id = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![&panel, setReleasedWhenClosed: false];
        let _: () = msg_send![&panel, setOpaque: false];
        let _: () = msg_send![&panel, setBackgroundColor: clear];
        let _: () = msg_send![&panel, setHasShadow: false];
        let _: () = msg_send![&panel, setHidesOnDeactivate: false];
        let _: () = msg_send![&panel, setTitle: Cf::string("Meow").raw() as *const AnyObject];
        let _: () = msg_send![&panel, setLevel: 25isize]; // As high as the menu bar's own things.
        let _: () = msg_send![&panel, setAnimationBehavior: 2isize]; // None: it has its own.
        // On every desktop, over apps that fill the screen, and not among the windows one switches between.
        let _: () = msg_send![&panel, setCollectionBehavior: 1usize | 1 << 4 | 1 << 6 | 1 << 8];
        // Meow leaves itself out of recordings. While it is being worked on, it can be seen.
        if !cfg!(debug_assertions) {
            let _: () = msg_send![&panel, setSharingType: 0usize];
        }
        let view = make(view_class)?;
        let layer = make(class!(CALayer))?;
        let _: () = msg_send![&view, setLayer: &*layer];
        let _: () = msg_send![&view, setWantsLayer: true];
        let _: () = msg_send![&panel, setContentView: &*view];
        let _: bool = msg_send![&panel, makeFirstResponder: &*view];

        let bar: Id = msg_send![class!(NSStatusBar), systemStatusBar];
        let status: Id = msg_send![bar, statusItemWithLength: -2f64];
        let status = Retained::retain(status).ok_or("the menu bar has no room")?;
        let button: Id = msg_send![&status, button];
        if let Some(d) = Cf::data(include_bytes!("../../icon.png")) {
            let i: Id = msg_send![class!(NSImage), alloc];
            let i: Id = msg_send![i, initWithData: d.raw() as *const AnyObject];
            if let Some(i) = Retained::from_raw(i) {
                let _: () = msg_send![&i, setSize: super::cf::CGSize { w: 20.0, h: 20.0 }];
                let _: () = msg_send![button, setImage: &*i];
            }
        }
        let _: () = msg_send![button, setToolTip: Cf::string("Meow").raw() as *const AnyObject];
        let menu = make(class!(NSMenu))?;
        let _: () = msg_send![&menu, setDelegate: &*listener];
        let _: () = msg_send![&status, setMenu: &*menu];

        let timer = Cf::own(CFRunLoopTimerCreate(std::ptr::null(), CFAbsoluteTimeGetCurrent() + 1.0, 1e9, 0, 0, on_timer, std::ptr::null())).ok_or("there is no timer")?;
        CFRunLoopAddTimer(CFRunLoopGetMain(), timer.raw(), kCFRunLoopCommonModes);

        // The keys going down and up again.
        let kinds = [[four(b"keyb"), 5], [four(b"keyb"), 6]];
        InstallEventHandler(GetApplicationEventTarget(), on_hotkey, 2, kinds.as_ptr(), std::ptr::null_mut(), std::ptr::null_mut());
        let (way, hotkey, shortcut) = take_keys(store::keys());

        let scale = sharpest();
        Ok(Bar {
            panel, layer, _status: status, timer, tap: None, answers: vec![], fonts: fonts(96 * scale), scale, shortcut, hotkey, way, buttons: vec![], settled: false,
            open: false, shown: false, away: false, target: Rect::default(), edit: Edit::default(), lines: 1, last: String::new(),
            close: Rect::default(), action: Rect::default(), yes: Rect::default(), no: Rect::default(),
            place: store::place(), drag: None, selecting: false, stage: Stage::default(), asked: false, noticing: false,
            esc: None, pressed: None, next_frame: None, later: Instant::now() + Duration::from_secs(3), menu: vec![],
            build: build(), newest: 0, listener,
        })
    }
}

/// Where a second Meow finds the first.
fn door() -> std::path::PathBuf {
    std::env::temp_dir().join(if cfg!(debug_assertions) { "meow-test.sock" } else { "meow.sock" })
}

/// Tells the Meow that runs something. Gives its answer, or nothing if there is none.
fn tell(what: &str) -> Option<String> {
    let mut s = UnixStream::connect(door()).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    s.write_all(what.as_bytes()).ok()?;
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut b = String::new();
    let _ = s.read_to_string(&mut b);
    Some(b)
}

fn open_door() -> Result<(), String> {
    let _ = std::fs::remove_file(door()); // Nobody answered there.
    let l = UnixListener::bind(door()).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let mut b = String::new();
            let _ = s.read_to_string(&mut b);
            let _ = match b.as_str() {
                "build" => s.write_all(build_at_start().to_string().as_bytes()),
                "show" => {
                    later(|| {
                        with(Bar::open_bar);
                    });
                    s.write_all(b"ok")
                }
                "exit" => {
                    later(end);
                    s.write_all(b"ok")
                }
                _ => Ok(()),
            };
        }
    });
    Ok(())
}

/// Which Meow this is, even if the file has been replaced since.
fn build_at_start() -> u64 {
    static AT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *AT.get_or_init(build)
}

fn finish() {
    setup::stop_fetching();
    if capture::recording().is_some() {
        let _ = capture::stop(); // So the video is not lost.
    }
    let _ = std::fs::remove_file(door());
}

pub fn end() {
    finish();
    std::process::exit(0);
}

pub fn prepare() {
    super::find_tools();
}

/// Closes the Meow that runs.
pub fn exit_running() {
    tell("exit");
}

/// Shows the bar of the Meow that runs, or becomes it.
pub fn start() -> Result<(), String> {
    prepare();
    debug_assert!(is_main());
    let quiet = std::env::args().any(|a| a == "--quiet");
    if let Some(b) = tell("build") {
        if b == build_at_start().to_string() {
            if !quiet {
                tell("show");
            }
            return Ok(());
        }
        // An older Meow makes room for this one.
        tell("exit");
        for _ in 0..100 {
            if UnixStream::connect(door()).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    open_door()?;
    let _pool = super::Session::new();
    let app: Id = unsafe { msg_send![class!(NSApplication), sharedApplication] };
    // No place in the Dock, and no menus of its own.
    let _: bool = unsafe { msg_send![app, setActivationPolicy: 1isize] };
    let b = assemble()?;
    let number: isize = unsafe { msg_send![&b.panel, windowNumber] };
    state::set_bar(Win(number.max(1) as i64));
    BAR.with(|x| *x.borrow_mut() = Some(b));
    RUNS.store(true, SeqCst);
    // Ready before the first question: Claude, the screen, and the ears.
    std::thread::spawn(super::automation);
    agent::get_ready();
    if store::talks() {
        voice::warm();
    }
    if !setup::usable() {
        log::line(&format!("not allowed yet: to click {}, to see {}", !super::trusted(), !super::may_see()));
    }
    with(|b| if quiet { b.plan() } else { b.open_bar() });
    let _: () = unsafe { msg_send![app, run] };
    Ok(())
}
