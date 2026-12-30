//! Windows and the pixels on the screen, through X11.
use super::{wayland, Point, Rect, Win};
use crate::state::{self, News};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::OnceLock;
use x11rb::connection::Connection;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW, _NET_CLIENT_LIST_STACKING, _NET_WM_NAME, _NET_WM_STATE, _NET_WM_STATE_HIDDEN, _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK, _NET_WM_WINDOW_TYPE_DESKTOP, _NET_WM_PID, _NET_FRAME_EXTENTS, _GTK_FRAME_EXTENTS, _NET_WM_CM_S0,
        _XROOTPMAP_ID, UTF8_STRING, _MEOW_DO, _MEOW_BUILD, _MEOW_BAR, _MEOW_BAR_TEST,
    }
}

pub struct X {
    pub c: RustConnection,
    pub root: Window,
    pub size: (i32, i32),
    pub atoms: Atoms,
}

impl X {
    pub fn open() -> Result<X, String> {
        let (c, n) = x11rb::connect(None).map_err(|e| format!("Meow needs an X11 screen, and there is none: {e}"))?;
        let s = &c.setup().roots[n];
        let (root, size) = (s.root, (s.width_in_pixels as i32, s.height_in_pixels as i32));
        let atoms = Atoms::new(&c).ok().and_then(|a| a.reply().ok()).ok_or("the X11 screen does not answer")?;
        Ok(X { c, root, size, atoms })
    }

    pub fn numbers(&self, w: Window, a: Atom) -> Vec<u32> {
        let r = self.c.get_property(false, w, a, AtomEnum::ANY, 0, 4096).ok().and_then(|c| c.reply().ok());
        r.and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }

    fn text(&self, w: Window, a: Atom) -> String {
        let r = self.c.get_property(false, w, a, AtomEnum::ANY, 0, 1024).ok().and_then(|c| c.reply().ok());
        r.map(|r| String::from_utf8_lossy(&r.value).to_string()).unwrap_or_default()
    }

    /// Waits until the server has done everything so far.
    pub fn settle(&self) {
        let _ = self.c.get_input_focus().map(|c| c.reply());
    }

    pub fn message(&self, to: Window, about: Window, kind: Atom, data: [u32; 5]) {
        let e = ClientMessageEvent::new(32, about, kind, data);
        let mask = if to == self.root { EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY } else { EventMask::NO_EVENT };
        let _ = self.c.send_event(false, to, mask, e);
        let _ = self.c.flush();
    }
}

/// The connection that all threads share.
pub fn x() -> Result<&'static X, String> {
    static X11: OnceLock<Result<X, String>> = OnceLock::new();
    X11.get_or_init(X::open).as_ref().map_err(Clone::clone)
}

/// Whether the desktop only lends us an X11 screen, on which the user's own windows are missing.
pub fn on_wayland() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()))
}

pub fn tell_bar(n: News) {
    if let (Ok(x), false) = (x(), state::bar().is_invalid()) {
        x.message(state::bar().0, state::bar().0, x.atoms._MEOW_DO, [n as u32, 0, 0, 0, 0]);
    }
}

pub static BAR_SHOWS: AtomicBool = AtomicBool::new(false);

pub fn bar_shows() -> bool {
    BAR_SHOWS.load(SeqCst)
}

/// Takes the bar away for a moment, or brings it back.
pub fn show_bar(yes: bool) {
    // It may have been closed in the meantime.
    if let (Ok(x), true) = (x(), bar_shows()) {
        let _ = if yes { x.c.map_window(state::bar().0) } else { x.c.unmap_window(state::bar().0) };
        x.settle();
    }
}

pub fn front() -> Win {
    if on_wayland() {
        return wayland::front();
    }
    x().ok().and_then(|x| x.numbers(x.root, x.atoms._NET_ACTIVE_WINDOW).first().copied()).map_or(Win(0), Win)
}

pub fn title(h: Win) -> String {
    if on_wayland() {
        return wayland::title(h);
    }
    let Ok(x) = x() else { return String::new() };
    if h.is_invalid() {
        return String::new();
    }
    let t = x.text(h.0, x.atoms._NET_WM_NAME);
    if t.is_empty() { x.text(h.0, AtomEnum::WM_NAME.into()) } else { t }
}

/// What kind of program a window belongs to, in lower case, with the names the rest of Meow knows.
pub fn program(h: Win) -> String {
    if h.is_invalid() {
        return String::new();
    }
    let class = if on_wayland() { wayland::class(h) } else { x().map(|x| x.text(h.0, AtomEnum::WM_CLASS.into())).unwrap_or_default() }.to_lowercase();
    let c = class.split('\0').filter(|p| !p.is_empty()).last().unwrap_or("");
    match c {
        "google-chrome" | "chromium" | "chromium-browser" => "chrome".into(),
        "microsoft-edge" => "msedge".into(),
        "brave-browser" => "brave".into(),
        "firefox_firefox" | "org.mozilla.firefox" | "navigator" => "firefox".into(),
        "vivaldi-stable" => "vivaldi".into(),
        // "org.gnome.Calculator" is a calculator.
        _ if c.matches('.').count() >= 2 => c.rsplit('.').next().unwrap_or(c).into(),
        _ => c.into(),
    }
}

/// The user's windows, the one on top first.
pub fn windows() -> Vec<Win> {
    if on_wayland() {
        return wayland::windows();
    }
    let Ok(x) = x() else { return vec![] };
    let mut all: Vec<Win> = x.numbers(x.root, x.atoms._NET_CLIENT_LIST_STACKING).into_iter().rev().map(Win).collect();
    let other = [x.atoms._NET_WM_WINDOW_TYPE_DOCK, x.atoms._NET_WM_WINDOW_TYPE_DESKTOP];
    all.retain(|h| *h != state::bar() && !x.numbers(h.0, x.atoms._NET_WM_WINDOW_TYPE).iter().any(|t| other.contains(t)) && !title(*h).is_empty());
    all
}

fn rect_of(x: &X, w: Window) -> Option<Rect> {
    let g = x.c.get_geometry(w).ok()?.reply().ok()?;
    let t = x.c.translate_coordinates(w, x.root, 0, 0).ok()?.reply().ok()?;
    let (left, top) = (t.dst_x as i32, t.dst_y as i32);
    Some(Rect { left, top, right: left + g.width as i32, bottom: top + g.height as i32 })
}

/// Where a window is, unless it is minimized.
pub fn place(h: Win) -> Option<Rect> {
    if on_wayland() {
        return wayland::place(h);
    }
    let x = x().ok()?;
    if h.is_invalid() || x.numbers(h.0, x.atoms._NET_WM_STATE).contains(&x.atoms._NET_WM_STATE_HIDDEN) {
        return None;
    }
    rect_of(x, h.0)
}

/// Where a window is seen: with its title bar, and without the shadow some draw themselves.
pub fn seen_place(h: Win) -> Option<Rect> {
    if on_wayland() {
        return wayland::place(h);
    }
    let (x, r) = (x().ok()?, place(h)?);
    let four = |a: Atom| <[u32; 4]>::try_from(x.numbers(h.0, a)).unwrap_or_default().map(|v| v as i32);
    let ([l, rt, t, b], [sl, sr, st, sb]) = (four(x.atoms._NET_FRAME_EXTENTS), four(x.atoms._GTK_FRAME_EXTENTS));
    Some(Rect { left: r.left - l + sl, top: r.top - t + st, right: r.right + rt - sr, bottom: r.bottom + b - sb })
}

/// The window that a small one, such as a dialog, belongs to.
pub fn owner(h: Win) -> Win {
    if on_wayland() {
        return wayland::owner(h);
    }
    x().ok().and_then(|x| x.numbers(h.0, AtomEnum::WM_TRANSIENT_FOR.into()).first().copied()).filter(|w| *w != 0).map_or(h, Win)
}

/// The program that a window belongs to.
pub fn pid_of(h: Win) -> Option<u32> {
    if on_wayland() {
        return wayland::pid(h);
    }
    x().ok().and_then(|x| x.numbers(h.0, x.atoms._NET_WM_PID).first().copied())
}

/// The monitors, the main one first.
pub fn monitors() -> Vec<Rect> {
    let all = if on_wayland() { wayland::monitors() } else { vec![] };
    if all.is_empty() { x11_monitors() } else { all }
}

/// The monitors as X11 counts them, which is what the bar goes by.
pub fn x11_monitors() -> Vec<Rect> {
    let Ok(x) = x() else { return vec![] };
    let mut m = x.c.randr_get_monitors(x.root, true).ok().and_then(|c| c.reply().ok()).map(|r| r.monitors).unwrap_or_default();
    m.sort_by_key(|m| !m.primary);
    let mut all: Vec<Rect> = m.iter().map(|m| Rect { left: m.x as i32, top: m.y as i32, right: m.x as i32 + m.width as i32, bottom: m.y as i32 + m.height as i32 }).collect();
    if all.is_empty() {
        all.push(Rect { left: 0, top: 0, right: x.size.0, bottom: x.size.1 });
    }
    all
}

pub fn monitor_at(p: Point) -> Option<Rect> {
    one_of(monitors(), p)
}

pub fn one_of(all: Vec<Rect>, p: Point) -> Option<Rect> {
    all.iter().find(|m| m.has(p)).or(all.first()).copied()
}

/// The monitor a window is on.
pub fn area_of(h: Win) -> Option<Rect> {
    let r = place(h).unwrap_or_default();
    monitor_at(Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
}

pub fn bring_forward(h: Win) {
    if on_wayland() {
        return wayland::bring_forward(h);
    }
    if let (Ok(x), false) = (x(), h.is_invalid()) {
        x.message(x.root, h.0, x.atoms._NET_ACTIVE_WINDOW, [2, 0, 0, 0, 0]);
        x.settle();
        for _ in 0..20 {
            if front() == h {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

fn image(x: &X, d: Drawable, left: i32, top: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    let r = x.c.get_image(ImageFormat::Z_PIXMAP, d, left as i16, top as i16, w as u16, h as u16, !0).ok()?.reply().ok()?;
    (r.data.len() == (w * h * 4) as usize).then_some(r.data)
}

/// Lets the server keep the picture of each window, so that what is under Meow's bar can be seen.
pub fn keep_pictures(x: &X) {
    let _ = x.c.composite_query_version(0, 4).map(|c| c.reply());
    let _ = x.c.composite_redirect_subwindows(x.root, Redirect::AUTOMATIC).map(|c| c.check());
}

/// Puts together what is under Meow's own bar, from the pictures of the windows there.
fn without_our_bar(x: &X, r: Rect, px: &mut [u8]) -> Option<()> {
    let bar = rect_of(x, state::bar().0)?;
    let hole = Rect { left: bar.left.max(r.left), top: bar.top.max(r.top), right: bar.right.min(r.right), bottom: bar.bottom.min(r.bottom) };
    if hole.left >= hole.right || hole.top >= hole.bottom {
        return Some(());
    }
    let (w, h) = (hole.right - hole.left, hole.bottom - hole.top);
    let paper = x.numbers(x.root, x.atoms._XROOTPMAP_ID).first().copied().filter(|p| *p != 0);
    let mut under = paper.and_then(|p| image(x, p, hole.left, hole.top, w, h)).unwrap_or_else(|| vec![0; (w * h * 4) as usize]);
    for win in x.c.query_tree(x.root).ok()?.reply().ok()?.children {
        let Some(a) = x.c.get_window_attributes(win).ok().and_then(|c| c.reply().ok()) else { continue };
        if win == state::bar().0 || a.map_state != MapState::VIEWABLE || a.class == WindowClass::INPUT_ONLY {
            continue;
        }
        let Some(g) = x.c.get_geometry(win).ok().and_then(|c| c.reply().ok()) else { continue };
        let b = g.border_width as i32;
        let o = Rect { left: g.x as i32, top: g.y as i32, right: g.x as i32 + g.width as i32 + 2 * b, bottom: g.y as i32 + g.height as i32 + 2 * b };
        let both = Rect { left: o.left.max(hole.left), top: o.top.max(hole.top), right: o.right.min(hole.right), bottom: o.bottom.min(hole.bottom) };
        if both.left >= both.right || both.top >= both.bottom {
            continue;
        }
        let (bw, bh) = (both.right - both.left, both.bottom - both.top);
        let Ok(pix) = x.c.generate_id() else { continue };
        if x.c.composite_name_window_pixmap(win, pix).ok().and_then(|c| c.check().ok()).is_none() {
            continue;
        }
        if let Some(p) = image(x, pix, both.left - o.left, both.top - o.top, bw, bh) {
            for y in 0..bh {
                for col in 0..bw {
                    let from = ((y * bw + col) * 4) as usize;
                    let to = (((both.top - hole.top + y) * w + both.left - hole.left + col) * 4) as usize;
                    let see = if g.depth == 32 { 255 - p[from + 3] as u32 } else { 0 };
                    for i in 0..3 {
                        under[to + i] = (p[from + i] as u32 + under[to + i] as u32 * see / 255).min(255) as u8;
                    }
                }
            }
        }
        let _ = x.c.free_pixmap(pix);
    }
    for y in 0..h {
        let to = (((hole.top - r.top + y) * (r.right - r.left) + hole.left - r.left) * 4) as usize;
        let from = (y * w * 4) as usize;
        px[to..to + (w * 4) as usize].copy_from_slice(&under[from..from + (w * 4) as usize]);
    }
    Some(())
}

/// A part of the screen, four bytes for each pixel: blue, green, red and nothing. Without Meow's own bar.
pub fn pixels(r: Rect) -> Result<Vec<u8>, String> {
    if on_wayland() {
        return grab(r, r.right - r.left, r.bottom - r.top);
    }
    let x = x()?;
    let r = Rect { left: r.left.max(0), top: r.top.max(0), right: r.right.min(x.size.0), bottom: r.bottom.min(x.size.1) };
    let mut px = image(x, x.root, r.left, r.top, r.right - r.left, r.bottom - r.top).ok_or("the screen can't be read")?;
    if bar_shows() {
        without_our_bar(x, r, &mut px);
    }
    Ok(px)
}

/// The same for a file: width, height and pixels.
pub fn picture(r: Rect) -> Result<(i32, i32, Vec<u8>), String> {
    if on_wayland() {
        return wayland::look(r).map(|(w, h, px)| (w as i32, h as i32, px));
    }
    pixels(r).map(|px| (r.right - r.left, r.bottom - r.top, px))
}

/// A part of the screen, made smaller.
pub fn grab(area: Rect, sw: i32, sh: i32) -> Result<Vec<u8>, String> {
    let (w, h, px) = if on_wayland() { wayland::look(area)? } else { ((area.right - area.left) as usize, (area.bottom - area.top) as usize, pixels(area)?) };
    let (sw, sh) = (sw as usize, sh as usize);
    if (w, h) == (sw, sh) || px.len() != w * h * 4 {
        return if px.len() == sw * sh * 4 { Ok(px) } else { Err("the window reaches over the edge of the screen".into()) };
    }
    let mut out = Vec::with_capacity(sw * sh * 4);
    for y in 0..sh {
        let (y0, y1) = (y * h / sh, ((y + 1) * h / sh).max(y * h / sh + 1));
        for x in 0..sw {
            let (x0, x1) = (x * w / sw, ((x + 1) * w / sw).max(x * w / sw + 1));
            let mut sum = [0u32; 3];
            for line in y0..y1 {
                for col in x0..x1 {
                    let i = (line * w + col) * 4;
                    (0..3).for_each(|c| sum[c] += px[i + c] as u32);
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            out.extend([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255]);
        }
    }
    Ok(out)
}
