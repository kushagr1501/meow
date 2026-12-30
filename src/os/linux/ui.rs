//! The bar on Linux: one X11 window that shows everything, takes the clicks and the typing, and holds the shortcut.
use super::input::{Keys, OWN_ESC};
use super::screen::{keep_pictures, on_wayland, one_of, x11_monitors, BAR_SHOWS, X};
use super::text::breaks;
use super::{fonts, front, measure, title, wayland, Font, Point, Rect, Win};
use crate::bar::{self, *};
use crate::draw::{write, Canvas, DIM, GINGER, WHITE};
use crate::edit::Edit;
use crate::state::{self, lock, View, VIEW};
use crate::{act, agent, capture, log, store, voice};
use std::os::fd::AsRawFd;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

/// The bar itself, without the room around it for the shadow.
pub static BODY: Mutex<Rect> = Mutex::new(Rect { left: 0, top: 0, right: 0, bottom: 0 });

/// Orders to the bar, after the numbers of `News`.
const SHOW: u32 = 10;
const EXIT: u32 = 11;
/// What the extension tells on Wayland.
const PRESSED: u32 = 12;
const RELEASED: u32 = 13;
const ESCAPE: u32 = 14;

const RETURN: u32 = 0xff0d;
const ESC: u32 = 0xff1b;
const KEYPAD_ENTER: u32 = 0xff8d;
/// Caps Lock and Num Lock do not count for shortcuts.
const LOCKS: [u16; 4] = [0, 2, 16, 18];

fn build() -> u32 {
    let made = std::env::current_exe().and_then(std::fs::metadata).and_then(|m| m.modified()).ok();
    made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(1, |d| d.as_secs() as u32)
}

/// Where the bar can be on each monitor, as X11 counts it. The main one first.
fn screens() -> Vec<Rect> {
    let all = super::x().ok().filter(|_| on_wayland()).map(wayland::areas).unwrap_or_default();
    if all.is_empty() { x11_monitors() } else { all }
}

fn monitor_at(p: Point) -> Option<Rect> {
    one_of(screens(), p)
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
    Log,
    Exit,
}

struct Menu {
    win: Window,
    at: Rect,
    lines: Vec<Line>,
    lit: Option<usize>,
}

struct Bar {
    x: X,
    win: Window,
    gc: Gcontext,
    map: Colormap,
    visual: Visualid,
    fonts: [Font; 3],
    dpi: i32,
    keys: Keys,
    code: u8,
    shortcut: &'static str,
    /// It is open, or still fading away.
    open: bool,
    mapped: bool,
    focused: bool,
    size: (u16, u16),
    /// Where the bar is, without the room around it.
    target: Rect,
    before: Win,
    edit: Edit,
    lines: usize,
    last: String,
    copied: String,
    close: Rect,
    action: Rect,
    yes: Rect,
    no: Rect,
    place: Option<(i32, i32)>,
    drag: Option<(Point, bool)>,
    selecting: bool,
    stage: Stage,
    menu: Option<Menu>,
    /// Whether the desktop can show windows that are partly see-through.
    glass: bool,
    outline: Vec<(i16, i16, u16, u16)>,
    asked: bool,
    /// Whether keys are noticed while another window has the keyboard, and when Esc was last one of them.
    noticing: bool,
    esc: Option<Instant>,
    pressed: Option<Instant>,
    /// Whether holding it has opened the microphone already. It may have failed, and is not tried again until the next time.
    tried: bool,
    /// On Wayland: whether the shortcut is held.
    held: bool,
    next_frame: Option<Instant>,
    build: u32,
    newest: u32,
    now: Timestamp,
}

fn inner(r: &Rect) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}

impl Bar {
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }

    fn mouse(&self) -> (Point, KeyButMask) {
        let p = self.x.c.query_pointer(self.x.root).ok().and_then(|c| c.reply().ok());
        p.map_or((Point::default(), KeyButMask::default()), |p| (Point { x: p.root_x as i32, y: p.root_y as i32 }, p.mask))
    }

    fn corner(&self, wide: i32, tall: i32) -> (i32, i32) {
        let main = screens().first().copied().unwrap_or_default();
        let Some(at) = self.place else { return (main.left + (main.right - main.left - wide) / 2, main.top + self.px(TOP)) };
        within(monitor_at(Point { x: at.0 + wide / 2, y: at.1 }).unwrap_or(main), at, wide, tall, above(self.dpi))
    }

    fn text_wide(&self) -> i32 {
        self.px(WIDE - 85) - text_left(self.dpi)
    }

    /// Where the lines of the field begin. The caret is kept in view.
    fn starts(&mut self) -> Vec<usize> {
        let s = breaks(&self.edit.text, self.fonts[0], self.text_wide());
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

    /// Sizes and shows the bar for what it says now.
    fn refresh(&mut self) {
        let v = view();
        let running = matches!(v, View::Busy(_) | View::Confirm(_));
        let [font, small, tiny] = self.fonts;
        let (wide, row, pad) = (self.px(WIDE), self.px(ROW), self.px(LEFT));
        self.lines = if running { 1 } else { self.starts().len().min(LINES as usize) };
        let mut tall = row + line_tall(font) * (self.lines as i32 - 1);
        if let Some(text) = body(&v) {
            let (heard, answer) = parts(&text);
            tall += heard_tall(heard, tiny, wide - 2 * pad, self.dpi) + measure(answer, small, Some(wide - 2 * pad)).1.min(self.px(420)) + self.px(30);
            if matches!(v, View::Confirm(_)) {
                tall += self.px(50);
            }
        }
        let (left, top) = self.corner(wide, tall);
        let p = |n: i32| n * self.dpi / 96;
        let button = |right: i32| Rect { left: right - p(116), top: tall - p(54), right, bottom: tall - p(18) };
        let side = |right: i32, size: i32| Rect { left: right - p(size), top: (row - p(38)) / 2, right, bottom: (row + p(38)) / 2 };
        (self.yes, self.no) = if matches!(v, View::Confirm(_)) { (button(wide - p(20)), button(wide - p(146))) } else { Default::default() };
        (self.close, self.action) = (side(wide - p(12), 30), side(wide - p(44), 38));
        self.target = Rect { left, top, right: left + wide, bottom: top + tall };
        *lock(&BODY) = self.target;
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
            if on_wayland() {
                // There a key can't be taken from another window, so the bar takes the keyboard for the answer.
                if asked {
                    self.take_keyboard();
                }
            } else { for code in [RETURN, KEYPAD_ENTER, ESC].iter().filter_map(|s| self.keys.find(*s)).map(|k| k.0) {
                let _ = if asked { self.x.c.grab_key(true, self.x.root, ModMask::ANY, code, GrabMode::ASYNC, GrabMode::ASYNC) } else { self.x.c.ungrab_key(code, self.x.root, ModMask::ANY) };
            } }
        }
        if running && self.focused && !(asked && on_wayland()) {
            self.hand_over();
        }
    }

    /// Gives the keyboard to the window the user was in.
    fn hand_over(&mut self) {
        self.focused = false;
        if on_wayland() {
            if !self.before.is_invalid() {
                super::bring_forward(self.before);
            }
            return;
        }
        if !self.before.is_invalid() && !title(self.before).is_empty() {
            super::bring_forward(self.before);
            let _ = self.x.c.set_input_focus(InputFocus::PARENT, self.before.0, self.now);
        } else {
            let _ = self.x.c.set_input_focus(InputFocus::POINTER_ROOT, InputFocus::POINTER_ROOT, self.now);
        }
        self.x.settle();
    }

    /// Starts the animation, from the beginning if the bar was away.
    fn appear(&mut self) {
        if self.stage.open < 0.02 {
            self.stage = Stage { tall: self.px(ROW) as f32, ..Default::default() };
        }
        (self.stage.closing, self.stage.fast) = (false, true);
        if !self.mapped {
            self.frame(); // So that it comes up in the right place.
            self.mapped = true;
            BAR_SHOWS.store(true, SeqCst);
            let _ = self.x.c.map_window(self.win);
            self.x.settle();
        }
        let _ = self.x.c.configure_window(self.win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        self.soon();
    }

    /// Paints once everything that waits has been dealt with.
    fn soon(&mut self) {
        self.next_frame = Some(Instant::now());
    }

    /// The answer to a question. The window it is about has the keyboard again before Meow goes on.
    fn answer(&mut self, yes: bool) {
        if on_wayland() && self.focused {
            self.hand_over();
        }
        state::answer(yes);
    }

    fn take_keyboard(&mut self) {
        if on_wayland() {
            wayland::focus_bar();
            self.focused = true;
            return;
        }
        let _ = self.x.c.set_input_focus(InputFocus::PARENT, self.win, x11rb::CURRENT_TIME);
        self.x.settle();
        self.focused = true;
    }

    fn open_bar(&mut self) {
        if matches!(view(), View::Busy(_) | View::Confirm(_)) {
            return;
        }
        let f = front();
        if !f.is_invalid() {
            self.before = f;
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
        voice::cancel();
        lock(&state::ANSWERED_TEXT).clear();
        (self.stage.closing, self.stage.fast) = (true, true);
        self.open = false;
        *lock(&VIEW) = View::Input;
        self.edit.set("");
        self.soon();
        if self.focused {
            self.hand_over();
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
        // Where the user is now is where the next task begins.
        let f = front();
        if !f.is_invalid() && !self.focused {
            self.before = f;
        }
        let mut v = view();
        let text = body(&v).unwrap_or_default();
        if matches!(v, View::Listening(_)) && !self.edit.text.is_empty() {
            v = View::Input; // Typing in voice mode.
        }
        let field = self.field();
        let scene = Scene { fonts: self.fonts, dpi: self.dpi, target: self.target, mouse: self.mouse().0, dragged: self.drag.is_some_and(|d| d.1), shortcut: self.shortcut };
        match step(&mut self.stage, &v, text, &field, &scene) {
            Some(wait) => {
                self.put();
                self.next_frame = Some(Instant::now() + Duration::from_millis(wait as u64));
            }
            None => {
                self.next_frame = None;
                self.mapped = false;
                BAR_SHOWS.store(false, SeqCst);
                let _ = self.x.c.unmap_window(self.win);
                let _ = self.x.c.flush();
            }
        }
    }

    /// Shows the painted bar. It drops in from above as it fades in.
    fn put(&mut self) {
        let (m, k) = (self.px(M), self.dpi as f32 / 96.0);
        let e = if self.glass { 1.0 - (1.0 - self.stage.open).powi(2) } else { 1.0 };
        let top = self.target.top + self.stage.lag.round() as i32 - m - ((1.0 - e) * 16.0 * k) as i32;
        let cat = Rectangle { x: (m + cat_left(self.dpi) + 5 * cell(self.dpi)) as i16, y: (m - above(self.dpi)) as i16, width: (47 * cell(self.dpi)) as u16, height: above(self.dpi) as u16 };
        let Some(c) = self.stage.canvas.as_mut() else { return };
        let (w, h) = (c.w as u16, c.h as u16);
        let outline = if self.glass { vec![] } else { solid(c) };
        let data: Vec<u8> = c.pixels().iter().flat_map(|p| {
            if e >= 0.999 { p.to_le_bytes() } else { p.to_le_bytes().map(|b| (b as f32 * e) as u8) }
        }).collect();
        let at = ConfigureWindowAux::new().x(self.target.left - m).y(top).width(w as u32).height(h as u32);
        let _ = self.x.c.configure_window(self.win, &at);
        let (wide, tall) = inner(&self.target);
        if self.size != (w, h) {
            self.size = (w, h);
            // Clicks on the shadow go to what is under it.
            let _ = self.x.c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, self.win, 0, 0, &[Rectangle { x: m as i16, y: m as i16, width: wide as u16, height: tall as u16 }, cat]);
        }
        let now: Vec<_> = outline.iter().map(|r| (r.x, r.y, r.width, r.height)).collect();
        if now != self.outline {
            let _ = self.x.c.shape_rectangles(SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, self.win, 0, 0, &outline);
            self.outline = now;
        }
        self.image(self.win, w, &data);
    }

    /// In pieces that fit into one message to the server.
    fn image(&self, win: Window, w: u16, data: &[u8]) {
        let line = w as usize * 4;
        let rows = ((self.x.c.maximum_request_bytes().min(1 << 20) - 64) / line).max(1);
        for (i, part) in data.chunks(rows * line).enumerate() {
            let _ = self.x.c.put_image(ImageFormat::Z_PIXMAP, win, self.gc, w, (part.len() / line) as u16, 0, (i * rows) as i16, 0, 32, part);
        }
        let _ = self.x.c.flush();
    }

    fn window(&self, name: &str, own: bool) -> Option<Window> {
        let w = self.x.c.generate_id().ok()?;
        let how = CreateWindowAux::new().background_pixel(0).border_pixel(0).colormap(self.map).override_redirect(own as u32).event_mask(
            EventMask::KEY_PRESS | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW | EventMask::FOCUS_CHANGE | EventMask::EXPOSURE);
        self.x.c.create_window(32, w, self.x.root, -10, -10, 10, 10, 0, WindowClass::INPUT_OUTPUT, self.visual, &how).ok()?.check().ok()?;
        let _ = self.x.c.change_property8(PropMode::REPLACE, w, AtomEnum::WM_NAME, AtomEnum::STRING, name.as_bytes());
        let _ = self.x.c.change_property8(PropMode::REPLACE, w, AtomEnum::WM_CLASS, AtomEnum::STRING, b"meow\0Meow\0");
        if !own {
            // Above the others and without a frame, but one that can have the keyboard.
            let _ = self.x.c.change_property32(PropMode::REPLACE, w, self.x.atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &[self.x.atoms._NET_WM_WINDOW_TYPE_DOCK]);
            // It takes input, and stays where it puts itself.
            let _ = self.x.c.change_property32(PropMode::REPLACE, w, AtomEnum::WM_HINTS, AtomEnum::WM_HINTS, &[1, 1, 0, 0, 0, 0, 0, 0, 0]);
            let _ = self.x.c.change_property32(PropMode::REPLACE, w, AtomEnum::WM_NORMAL_HINTS, AtomEnum::WM_SIZE_HINTS, &[1; 1].iter().chain(&[0; 17]).copied().collect::<Vec<u32>>());
        }
        Some(w)
    }

    fn open_menu(&mut self) {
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
        add("MODEL".into(), None, false);
        let now = store::model();
        for (i, (id, name)) in store::MODELS.iter().enumerate() {
            add(name.to_string(), Some(What::Model(i)), *id == now);
        }
        add("USED BY MEOW ONLY".into(), None, false);
        store::own_usage().into_iter().for_each(|l| add(l, None, false));
        add(store::plan_title().into(), None, false);
        store::plan_limits().into_iter().for_each(|l| add(l, None, false));
        add(String::new(), None, false);
        if self.place.is_some() {
            add("Put the bar back at the top".into(), Some(What::Home), false);
        }
        add("Start when I log in".into(), Some(What::Auto), super::starts_by_itself());
        add("Open log".into(), Some(What::Log), false);
        add("Exit Meow".into(), Some(What::Exit), false);

        let (row, pad) = (self.px(30), self.px(36));
        let wide = lines.iter().map(|l| measure(&l.text, self.fonts[2], None).0).max().unwrap_or(0) + 2 * pad;
        let tall = row * lines.len() as i32 + self.px(12);
        let (p, _) = self.mouse();
        let area = monitor_at(p).unwrap_or_default();
        let (left, top) = (p.x.min(area.right - wide).max(area.left), p.y.min(area.bottom - tall).max(area.top));
        let Some(win) = self.window("Meow menu", true) else { return };
        let _ = self.x.c.configure_window(win, &ConfigureWindowAux::new().x(left).y(top).width(wide as u32).height(tall as u32).stack_mode(StackMode::ABOVE));
        let _ = self.x.c.map_window(win);
        self.x.settle();
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        let _ = self.x.c.grab_pointer(false, win, mask, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, x11rb::CURRENT_TIME).map(|c| c.reply());
        self.menu = Some(Menu { win, at: Rect { left, top, right: left + wide, bottom: top + tall }, lines, lit: None });
        self.paint_menu();
    }

    fn close_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            let _ = self.x.c.ungrab_pointer(x11rb::CURRENT_TIME);
            let _ = self.x.c.destroy_window(m.win);
            self.x.settle();
        }
    }

    fn paint_menu(&self) {
        let Some(m) = &self.menu else { return };
        let ((w, h), row, k) = (inner(&m.at), self.px(30), self.dpi as f32 / 96.0);
        let Some(mut c) = Canvas::new(w, h) else { return };
        c.pixels().fill(0xff15_1b22);
        for (i, l) in m.lines.iter().enumerate() {
            let y = self.px(6) + i as i32 * row;
            if m.lit == Some(i) && l.what.is_some() {
                c.pill([5.0 * k, y as f32 + k, w as f32 - 5.0 * k, (y + row) as f32 - k], 6.0 * k, 0.12, |_| WHITE);
            }
            if l.checked {
                let (cx, cy) = (18.0 * k, y as f32 + row as f32 / 2.0);
                c.pill([cx - 4.0 * k, cy - 4.0 * k, cx + 4.0 * k, cy + 4.0 * k], 4.0 * k, 1.0, |_| GINGER);
            }
            if l.text.is_empty() {
                c.pill([12.0 * k, y as f32 + row as f32 / 2.0, w as f32 - 12.0 * k, y as f32 + row as f32 / 2.0 + 1.0], 0.5, 0.2, |_| WHITE);
            } else if let Some(t) = write(&l.text, self.fonts[2], None) {
                c.text(&t, self.px(36), y + (row - t.h) / 2, 0, w, 1.0, |_| if l.what.is_some() { WHITE } else { DIM });
            }
        }
        let data: Vec<u8> = c.pixels().iter().flat_map(|p| p.to_le_bytes()).collect();
        self.image(m.win, w as u16, &data);
    }

    /// False if Meow is to end.
    fn chosen(&mut self, w: What) -> bool {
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
            What::Log => {
                super::open_file(&store::dir().join("meow.log"));
            }
            What::Model(i) => {
                store::set_model(store::MODELS[i].0);
                agent::get_ready(); // With the new model.
            }
            What::Exit => return false,
        }
        true
    }

    /// Where in the text a point of the bar is.
    fn spot(&mut self, p: Point) -> usize {
        let starts = self.starts();
        let one = line_tall(self.fonts[0]);
        let n = (p.y - (self.px(ROW) - one) / 2).div_euclid(one).clamp(0, self.lines as i32 - 1) as usize + self.edit.first;
        let n = n.min(starts.len() - 1);
        let line = self.edit.text[starts[n]..starts.get(n + 1).copied().unwrap_or(self.edit.text.len())].trim_end_matches('\n');
        let x = p.x - text_left(self.dpi);
        let far = |i: usize| (measure(&line[..i], self.fonts[0], None).0 - x).abs();
        starts[n] + line.char_indices().map(|(i, _)| i).chain([line.len()]).min_by_key(|i| far(*i)).unwrap_or(0)
    }

    fn sign(&self, code: u8, state: u16) -> (u32, bool) {
        let (shift, caps, third) = (state & 1 != 0, state & 2 != 0, state & 0x80 != 0);
        let group = (state >> 13 & 3) as usize;
        let base = if third { 4 } else { group.min(1) * 2 };
        let at = |l: usize| self.keys.at(code, l);
        let (mut a, b) = (at(base), at(base + 1));
        if a == 0 {
            a = at(0);
        }
        // The number pad gives numbers while Num Lock is on.
        let pad = (0xff80..=0xffbd).contains(&b) && state & 16 != 0;
        let letter = char_of(a).is_some_and(char::is_alphabetic);
        let up = (shift ^ (caps && letter)) ^ pad;
        let s = if up && b != 0 { b } else { a };
        // Some keyboards list a letter only once.
        match char_of(s).filter(|c| up && b == 0 && c.is_lowercase()).and_then(|c| c.to_uppercase().next()) {
            Some(c) => (super::sign_of(c), shift),
            None => (s, shift),
        }
    }

    fn key(&mut self, e: &KeyPressEvent) {
        let state = u16::from(e.state);
        let (sign, shift) = self.sign(e.detail, state);
        let ctrl = state & 4 != 0;
        if self.menu.is_some() {
            if sign == ESC {
                self.close_menu();
            }
            return;
        }
        if matches!(view(), View::Busy(_) | View::Confirm(_)) {
            return;
        }
        let end = self.edit.text.len();
        let listening = matches!(view(), View::Listening(_));
        let starts = self.starts();
        let line = starts.iter().rposition(|b| *b <= self.edit.at).unwrap_or(0);
        match sign {
            RETURN | KEYPAD_ENTER => {
                let t = self.edit.text.clone();
                if listening && t.trim().is_empty() { voice::finish() } else { self.submit(t, false) }
                return;
            }
            ESC => return if listening { self.stop_listening() } else { self.hide_bar() },
            0xff52 | 0xff54 => {
                let to = if sign == 0xff52 { line.checked_sub(1) } else { Some(line + 1).filter(|n| *n < starts.len()) };
                if sign == 0xff52 && starts.len() == 1 {
                    let last = self.last.clone();
                    self.edit.set(&last);
                } else if let Some(n) = to {
                    let x = measure(&self.edit.text[starts[line]..self.edit.at], self.fonts[0], None).0 + text_left(self.dpi);
                    let one = line_tall(self.fonts[0]);
                    // The line may be out of view: count from the first that shows.
                    let y = (self.px(ROW) - one) / 2 + (n as i32 - self.edit.first as i32) * one + one / 2;
                    let first = self.edit.first;
                    let spot = if n < first { self.edit.first = n; self.spot(Point { x, y: self.px(ROW) / 2 }) } else if n >= first + self.lines {
                        let part = &self.edit.text[starts[n]..starts.get(n + 1).copied().unwrap_or(end)];
                        starts[n] + part.char_indices().map(|(i, _)| i).take_while(|i| measure(&part[..*i], self.fonts[0], None).0 + text_left(self.dpi) <= x).last().unwrap_or(0)
                    } else { self.spot(Point { x, y }) };
                    self.edit.go(spot, shift);
                }
            }
            0xff51 => { let to = if !shift && self.edit.at != self.edit.from { self.edit.chosen().0 } else { self.edit.step(false, ctrl) }; self.edit.go(to, shift) }
            0xff53 => { let to = if !shift && self.edit.at != self.edit.from { self.edit.chosen().1 } else { self.edit.step(true, ctrl) }; self.edit.go(to, shift) }
            0xff50 => self.edit.go(if ctrl { 0 } else { starts[line] }, shift),
            0xff57 => {
                let to = starts.get(line + 1).filter(|_| !ctrl).map_or(end, |n| n - 1);
                self.edit.go(to, shift)
            }
            0xff08 => self.edit.erase(false, ctrl),
            0xffff => self.edit.erase(true, ctrl),
            _ if ctrl => match char_of(sign).map(|c| c.to_ascii_lowercase()) {
                Some('a') => (self.edit.from, self.edit.at) = (0, end),
                Some(c @ ('c' | 'x')) if self.edit.at != self.edit.from => {
                    let (a, b) = self.edit.chosen();
                    self.copied = self.edit.text[a..b].into();
                    let _ = self.x.c.set_selection_owner(self.win, self.clipboard(), e.time);
                    if c == 'x' {
                        self.edit.insert("");
                    }
                }
                Some('v') => {
                    let _ = self.x.c.convert_selection(self.win, self.clipboard(), self.x.atoms.UTF8_STRING, self.x.atoms._MEOW_DO, e.time);
                }
                _ => return,
            },
            _ => {
                let Some(c) = char_of(sign).filter(|_| state & 8 == 0) else { return };
                self.typed(&c.to_string());
                return;
            }
        }
        self.changed();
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

    fn clipboard(&self) -> Atom {
        self.x.c.intern_atom(false, b"CLIPBOARD").ok().and_then(|c| c.reply().ok()).map_or(0, |a| a.atom)
    }

    /// Another program wants what was copied here.
    fn hand_out(&self, e: &SelectionRequestEvent) {
        let targets = self.x.c.intern_atom(false, b"TARGETS").ok().and_then(|c| c.reply().ok()).map_or(0, |a| a.atom);
        let to = if e.property == 0 { e.target } else { e.property };
        let ok = if e.target == targets {
            self.x.c.change_property32(PropMode::REPLACE, e.requestor, to, AtomEnum::ATOM, &[targets, self.x.atoms.UTF8_STRING]).is_ok()
        } else if e.target == self.x.atoms.UTF8_STRING {
            self.x.c.change_property8(PropMode::REPLACE, e.requestor, to, e.target, self.copied.as_bytes()).is_ok()
        } else {
            false
        };
        let answer = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time, requestor: e.requestor, selection: e.selection, target: e.target, property: if ok { to } else { 0 } };
        let _ = self.x.c.send_event(false, e.requestor, EventMask::NO_EVENT, answer);
        let _ = self.x.c.flush();
    }

    fn hotkey(&mut self) {
        if self.pressed.is_some() {
            return; // It is still held down.
        }
        match view() {
            View::Busy(_) | View::Confirm(_) => {}
            // The shortcut never closes the microphone of voice mode.
            View::Listening(_) => {
                if !(self.open && self.focused) && voice::chatting() { self.open_bar() } else { voice::finish() }
            }
            // Once for typing, held down or again for talking.
            _ => {
                if self.open && self.focused { self.listen(false) } else { self.open_bar() }
                (self.pressed, self.tried) = (Some(Instant::now()), false);
            }
        }
    }

    /// Whether the shortcut is still held.
    fn look_at_keys(&mut self) {
        if on_wayland() {
            return self.is_down(self.held);
        }
        let Some(k) = self.x.c.query_keymap().ok().and_then(|c| c.reply().ok()).map(|r| r.keys) else { return };
        self.is_down(k[self.code as usize / 8] >> (self.code % 8) & 1 != 0);
    }

    fn is_down(&mut self, down: bool) {
        if let Some(since) = self.pressed.map(|p| p.elapsed().as_millis()) {
            let listening = matches!(view(), View::Listening(_));
            if !down {
                self.pressed = None;
                if listening && since > 450 && !voice::chatting() {
                    voice::finish(); // Let go: that was all.
                }
            } else if since > 260 && !self.tried && !listening && matches!(view(), View::Input | View::Reply(_)) {
                self.tried = true;
                self.listen(true);
            }
        }
    }

    /// Has the server tell of every key while a task or a conversation runs, and only then.
    fn notice(&mut self, on: bool) {
        if self.noticing != on {
            self.noticing = on;
            if on_wayland() {
                return wayland::watch_escape(on);
            }
            let mask = if on { xinput::XIEventMask::RAW_KEY_PRESS } else { xinput::XIEventMask::default() };
            let all = xinput::EventMask { deviceid: xinput::Device::ALL_MASTER.into(), mask: vec![mask] };
            let _ = self.x.c.xinput_xi_select_events(self.x.root, &[all]);
        }
    }

    /// Esc twice stops, whatever window has the keyboard. Meow's own keys don't count.
    fn any_key(&mut self, code: u32) {
        let own = lock(&OWN_ESC).is_some_and(|t| t.elapsed().as_millis() < 200);
        if self.keys.find(ESC).is_none_or(|k| k.0 as u32 != code) {
            self.esc = None;
        } else if !own {
            self.escape();
        }
    }

    fn escape(&mut self) {
        if !self.asked && self.watching() {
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
        // On Wayland Esc does not reach the other windows meanwhile: only while Meow works, and not while it waits for a key.
        if on_wayland() {
            return matches!(view(), View::Busy(_));
        }
        matches!(view(), View::Busy(_) | View::Confirm(_)) || voice::chatting()
    }

    fn drag(&mut self, p: Point) {
        let Some((at, moved)) = self.drag else { return };
        let to = (p.x - at.x, p.y - at.y);
        if !moved && (to.0 - self.target.left).abs().max((to.1 - self.target.top).abs()) < self.px(6) {
            return; // A click with an unsteady hand.
        }
        (self.drag, self.place) = (Some((at, true)), Some(to));
        let (w, h) = inner(&self.target);
        let (left, top) = self.corner(w, h);
        self.target = Rect { left, top, right: left + w, bottom: top + h };
        *lock(&BODY) = self.target;
        self.soon();
    }

    fn clicked(&mut self, p: Point) {
        let running = matches!(view(), View::Busy(_) | View::Confirm(_));
        if self.yes.has(p) {
            self.answer(true);
        } else if self.no.has(p) {
            self.answer(false);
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

    /// False if Meow is to end.
    fn on(&mut self, e: Event) -> bool {
        match e {
            Event::KeyPress(e) => {
                self.now = e.time;
                if self.asked {
                    let s = self.keys.at(e.detail, 0);
                    if s == ESC || s == RETURN || s == KEYPAD_ENTER {
                        self.answer(s != ESC);
                    }
                } else if e.event == self.x.root {
                    self.hotkey();
                } else {
                    self.key(&e);
                }
            }
            Event::ButtonPress(e) if self.menu.is_some() => {
                self.now = e.time;
                let p = Point { x: e.root_x as i32, y: e.root_y as i32 };
                let row = self.px(30);
                let top = self.px(6);
                let picked = self.menu.as_ref().filter(|m| m.at.has(p)).map(|m| m.lines.get(((p.y - m.at.top - top) / row).max(0) as usize).and_then(|l| l.what));
                match picked {
                    Some(None) => {} // A heading.
                    Some(Some(w)) => {
                        self.close_menu();
                        return self.chosen(w);
                    }
                    None => self.close_menu(),
                }
            }
            Event::ButtonPress(e) if e.event == self.win => {
                self.now = e.time;
                let p = Point { x: e.root_x as i32 - self.target.left, y: e.root_y as i32 - self.target.top };
                match e.detail {
                    1 => {
                        if !matches!(view(), View::Busy(_) | View::Confirm(_)) && !self.focused {
                            self.take_keyboard();
                        }
                        let (l, r) = (text_left(self.dpi), text_left(self.dpi) + self.text_wide());
                        let text_bottom = self.px(ROW) + line_tall(self.fonts[0]) * (self.lines as i32 - 1);
                        let running = matches!(view(), View::Busy(_) | View::Confirm(_));
                        // With nothing typed there is nothing to select: the bar can be taken there too.
                        if !running && !self.edit.text.is_empty() && p.x >= l && p.x < r && p.y >= 0 && p.y < text_bottom {
                            let to = self.spot(p);
                            self.edit.go(to, u16::from(e.state) & 1 != 0);
                            self.selecting = true;
                            self.changed();
                        } else {
                            self.drag = Some((p, false));
                        }
                    }
                    3 => self.open_menu(),
                    4 | 5 => {
                        let all = self.starts().len();
                        if all > self.lines {
                            // The caret goes along, as it is always in view.
                            let first = if e.detail == 4 { self.edit.first.saturating_sub(1) } else { (self.edit.first + 1).min(all - self.lines) };
                            self.edit.first = first;
                            let to = breaks(&self.edit.text, self.fonts[0], self.text_wide())[if e.detail == 4 { first } else { (first + self.lines - 1).min(all - 1) }];
                            self.edit.go(to, false);
                            self.changed();
                        }
                    }
                    _ => {}
                }
            }
            Event::MotionNotify(e) => {
                let p = Point { x: e.root_x as i32, y: e.root_y as i32 };
                if let Some(m) = &mut self.menu {
                    let lit = m.at.has(p).then(|| ((p.y - m.at.top - 6 * self.dpi / 96) / (30 * self.dpi / 96)).max(0) as usize);
                    if m.lit != lit {
                        m.lit = lit;
                        self.paint_menu();
                    }
                } else if self.selecting {
                    let to = self.spot(Point { x: p.x - self.target.left, y: p.y - self.target.top });
                    self.edit.go(to, true);
                    self.soon();
                } else {
                    self.drag(p);
                }
            }
            Event::ButtonRelease(e) if e.detail == 1 && e.event == self.win => {
                if std::mem::take(&mut self.selecting) {
                    return true;
                }
                match self.drag.take() {
                    Some((_, true)) => {
                        self.place = Some((self.target.left, self.target.top));
                        store::set_place(self.place);
                    }
                    Some(_) => self.clicked(Point { x: e.root_x as i32 - self.target.left, y: e.root_y as i32 - self.target.top }),
                    None => {}
                }
            }
            Event::FocusIn(e) if e.event == self.win && e.mode != NotifyMode::GRAB && e.mode != NotifyMode::UNGRAB => self.focused = true,
            Event::FocusOut(e) if e.event == self.win && e.mode != NotifyMode::GRAB && e.mode != NotifyMode::UNGRAB => {
                self.focused = false;
                if on_wayland() {
                    self.close_menu(); // A click on another window is not told to the menu there.
                }
            }
            Event::Expose(e) if e.count == 0 => {
                if self.menu.as_ref().is_some_and(|m| m.win == e.window) { self.paint_menu() } else if self.mapped { self.put() }
            }
            Event::MappingNotify(_) => {
                if let Some(k) = Keys::read(&self.x) {
                    self.keys = k;
                }
            }
            Event::XinputRawKeyPress(e) if !e.flags.contains(xinput::KeyEventFlags::KEY_REPEAT) => self.any_key(e.detail),
            Event::SelectionRequest(e) => self.hand_out(&e),
            Event::SelectionNotify(e) if e.property != 0 => {
                let r = self.x.c.get_property(true, self.win, e.property, AtomEnum::ANY, 0, 1 << 16).ok().and_then(|c| c.reply().ok());
                if let Some(r) = r.filter(|r| r.type_ == self.x.atoms.UTF8_STRING) {
                    self.typed(&String::from_utf8_lossy(&r.value).replace("\r\n", "\n"));
                }
            }
            Event::ClientMessage(e) if e.type_ == self.x.atoms._MEOW_DO => match e.data.as_data32()[0] {
                0 => self.refresh(),
                1 => match bar::heard() {
                    Next::Nothing => {}
                    Next::Refresh => self.refresh(),
                    Next::StopListening => self.stop_listening(),
                    Next::Submit(words) => self.submit(words, true),
                },
                2 => {
                    let f = front();
                    let w = if self.focused || f.is_invalid() { self.before } else { f };
                    if voice::chatting() && !w.is_invalid() {
                        agent::look_ahead(super::to_number(w));
                    }
                }
                SHOW => self.open_bar(),
                EXIT => return false,
                PRESSED => {
                    self.held = true;
                    self.hotkey();
                }
                RELEASED => self.held = false,
                ESCAPE => self.escape(),
                _ => {}
            },
            _ => {}
        }
        true
    }

    fn now_and_then(&mut self) {
        voice::unstick();
        // A newer Meow was installed: it takes over, but never while this one is in use.
        let now = build();
        let whole = std::mem::replace(&mut self.newest, now) == now; // Not in the middle of being copied.
        let used = self.open || voice::chatting() || self.watching() || self.asked || capture::recording().is_some() || crate::code::running();
        if now > 1 && now != self.build && whole && !used {
            log::line("a newer Meow takes over");
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).arg("--quiet").spawn();
            }
        }
    }

    fn run(&mut self) {
        let fd = self.x.c.stream().as_raw_fd();
        let mut later = Instant::now() + Duration::from_secs(3);
        loop {
            loop {
                match self.x.c.poll_for_event() {
                    Ok(Some(e)) => {
                        if !self.on(e) {
                            return;
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        log::line(&format!("the screen is gone: {e}"));
                        return;
                    }
                }
            }
            let now = Instant::now();
            if self.next_frame.is_some_and(|t| t <= now) {
                self.frame();
            }
            if later <= now {
                self.now_and_then();
                later = now + Duration::from_secs(3);
            }
            self.notice(self.watching());
            let keys = self.pressed.is_some();
            if keys {
                self.look_at_keys();
            }
            let _ = self.x.c.flush();
            // Asking the server may have brought events along, which waiting would not notice.
            if let Ok(Some(e)) = self.x.c.poll_for_event() {
                if !self.on(e) {
                    return;
                }
                continue;
            }
            let mut until = self.next_frame.map_or(later, |t| t.min(later));
            if keys {
                until = until.min(Instant::now() + Duration::from_millis(25));
            }
            let wait = until.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as i32;
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            unsafe { libc::poll(&mut p, 1, wait) };
        }
    }
}

/// The parts of the picture that are not see-through, for a desktop that can't show the rest.
fn solid(c: &mut Canvas) -> Vec<Rectangle> {
    let w = c.w as usize;
    let mut out: Vec<Rectangle> = vec![];
    for (y, line) in c.pixels().chunks_exact(w).enumerate() {
        let mut x = 0;
        while x < w {
            let Some(a) = line[x..].iter().position(|p| p >> 24 > 200).map(|i| x + i) else { break };
            let b = line[a..].iter().position(|p| p >> 24 <= 200).map_or(w, |i| a + i);
            // The same as in the line above: one box that is higher.
            match out.iter_mut().rev().take(12).find(|r| r.x as usize == a && r.width as usize == b - a && r.y as usize + r.height as usize == y) {
                Some(r) => r.height += 1,
                None => out.push(Rectangle { x: a as i16, y: y as i16, width: (b - a) as u16, height: 1 }),
            }
            x = b;
        }
    }
    out
}

/// The character that a sign of the keyboard stands for.
fn char_of(s: u32) -> Option<char> {
    match s {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(s),
        0xffaa..=0xffb9 => char::from_u32(s - 0xff80),
        0xff80 => Some(' '),
        0x20ac => Some('€'),
        0x0100_0100..=0x0110_ffff => char::from_u32(s - 0x0100_0000),
        _ => None,
    }
}

/// The scale the desktop is set to, as dots per inch.
fn scale(x: &X) -> i32 {
    let all = x.c.get_property(false, x.root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, 1 << 14).ok().and_then(|c| c.reply().ok());
    let all = all.map(|r| String::from_utf8_lossy(&r.value).to_string()).unwrap_or_default();
    let dpi = all.lines().find_map(|l| l.strip_prefix("Xft.dpi:")).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(96.0);
    // A little smaller than the desktop draws its own things.
    (dpi.clamp(96.0, 384.0) as i32 * 7 / 8).max(84)
}

fn name(x: &X) -> Atom {
    if cfg!(debug_assertions) { x.atoms._MEOW_BAR_TEST } else { x.atoms._MEOW_BAR }
}

fn running(x: &X) -> Option<Window> {
    x.c.get_selection_owner(name(x)).ok()?.reply().ok().map(|r| r.owner).filter(|w| *w != 0)
}

fn order(x: &X, w: Window, what: u32) {
    x.message(w, w, x.atoms._MEOW_DO, [what, 0, 0, 0, 0]);
    x.settle();
}

pub fn prepare() {}

/// Closes the Meow that runs.
pub fn exit_running() {
    if let Ok(x) = X::open() {
        if let Some(w) = running(&x) {
            order(&x, w, EXIT);
        }
    }
}

/// Shows the bar of the Meow that runs, or becomes it.
pub fn start() -> Result<(), String> {
    let x = X::open().inspect_err(|e| eprintln!("{e}"))?;
    if let Some(w) = running(&x) {
        if x.numbers(w, x.atoms._MEOW_BUILD).first() == Some(&build()) {
            order(&x, w, SHOW);
            return Ok(());
        }
        // An older Meow makes room for this one.
        order(&x, w, EXIT);
        for _ in 0..100 {
            if running(&x).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let screen = x.c.setup().roots.iter().find(|r| r.root == x.root).ok_or("there is no screen")?;
    let _ = x.c.xinput_xi_query_version(2, 2).map(|c| c.reply());
    let visual = screen.allowed_depths.iter().filter(|d| d.depth == 32).flat_map(|d| &d.visuals).find(|v| v.class == VisualClass::TRUE_COLOR && v.red_mask == 0xff0000).ok_or("this screen can't show the bar")?.visual_id;
    let bad = |e: &dyn std::fmt::Display| e.to_string();
    let map = x.c.generate_id().map_err(|e| bad(&e))?;
    x.c.create_colormap(ColormapAlloc::NONE, map, x.root, visual).map_err(|e| bad(&e))?;
    let glass = x.c.get_selection_owner(x.atoms._NET_WM_CM_S0).ok().and_then(|c| c.reply().ok()).is_some_and(|r| r.owner != 0);
    let dpi = scale(&x);
    let keys = Keys::read(&x).ok_or("the keyboard can't be read")?;

    // The first shortcut that no other app has taken.
    let ways = [("Alt+Space", ModMask::M1), ("Ctrl+Shift+Space", ModMask::CONTROL | ModMask::SHIFT), ("Ctrl+Alt+M", ModMask::CONTROL | ModMask::M1)];
    let theirs = ["<Alt>space", "<Control><Shift>space", "<Control><Alt>m"];
    let works = on_wayland() && wayland::has_extension();
    let found = if on_wayland() { wayland::shortcut(&theirs).map(|i| (ways[i].0, 0)) } else { ways.into_iter().find_map(|(name, mods)| {
        let code = keys.find(if name.ends_with('M') { 'm' as u32 } else { ' ' as u32 })?.0;
        let grab = |locks: &u16| x.c.grab_key(false, x.root, ModMask::from(u16::from(mods) | locks), code, GrabMode::ASYNC, GrabMode::ASYNC).ok().and_then(|c| c.check().ok());
        if LOCKS.iter().filter_map(grab).count() == LOCKS.len() {
            return Some((name, code));
        }
        for l in LOCKS {
            let _ = x.c.ungrab_key(code, x.root, ModMask::from(u16::from(mods) | l));
        }
        None
    }) };
    let (shortcut, code) = found.unwrap_or(("the mic button", 0));

    let mut b = Bar {
        win: 0, gc: 0, map, visual, fonts: fonts(dpi), dpi, keys, code, shortcut,
        open: false, mapped: false, focused: false, size: (0, 0), target: Rect::default(), before: front(),
        edit: Edit::default(), lines: 1, last: String::new(), copied: String::new(),
        close: Rect::default(), action: Rect::default(), yes: Rect::default(), no: Rect::default(),
        place: store::place(), drag: None, selecting: false, stage: Stage::default(), menu: None,
        glass, outline: vec![], asked: false, noticing: false, esc: None, pressed: None, tried: false, held: false, next_frame: None,
        build: build(), newest: 0, now: x11rb::CURRENT_TIME, x,
    };
    b.win = b.window("Meow", !on_wayland()).ok_or("the bar can't be made")?;
    b.gc = b.x.c.generate_id().map_err(|e| bad(&e))?;
    b.x.c.create_gc(b.gc, b.win, &CreateGCAux::new()).map_err(|e| bad(&e))?;
    let _ = b.x.c.change_property32(PropMode::REPLACE, b.win, b.x.atoms._MEOW_BUILD, AtomEnum::CARDINAL, &[b.build]);
    let _ = b.x.c.set_selection_owner(b.win, name(&b.x), x11rb::CURRENT_TIME);
    b.x.settle();
    state::set_bar(Win(b.win));
    if let Ok(x) = super::x() {
        keep_pictures(x);
    }
    // Ready before the first question: Claude, the names of controls, and the ears.
    std::thread::spawn(super::automation);
    agent::get_ready();
    if store::talks() {
        voice::warm();
    }
    if on_wayland() {
        let win = b.win;
        wayland::listen(move |what| {
            let n = match what { "Pressed" => PRESSED, "Released" => RELEASED, "Escape" => ESCAPE, _ => return };
            if let Ok(x) = super::x() {
                order(x, win, n);
            }
        });
        if !works {
            log::line("this desktop runs on Wayland, and Meow's extension for GNOME does not answer");
            *lock(&VIEW) = View::Reply(wayland::NO_EXTENSION.into());
        } else if !wayland::allowed() {
            *lock(&VIEW) = View::Reply(wayland::FIRST_TIME.into());
        }
    }
    if !std::env::args().any(|a| a == "--quiet") {
        b.open_bar();
    }
    b.run();
    if capture::recording().is_some() {
        let _ = capture::stop(); // So the video is not lost.
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_are_characters() {
        for c in ['a', 'É', '₹', 'ह'] {
            assert_eq!(char_of(super::super::sign_of(c)), Some(c));
        }
        assert_eq!((char_of(0xffb5), char_of(0xff1b)), (Some('5'), None));
    }
}
