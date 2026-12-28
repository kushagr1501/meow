//! What Claude gets to see: one picture, and the controls of the window in front.
use crate::state;
use crate::os::{self, Point, Rect, Ui, Win};
pub use crate::os::{automation, pictures, program, title, windows};

const MAX_WIDTH: i32 = 1280;
pub const MAX_CONTROLS: usize = 130;
pub const MAX_TEXTS: usize = 50;

pub struct Control {
    pub kind: &'static str,
    pub name: String,
    /// Middle of the control, in real screen pixels.
    pub at: Point,
}

#[derive(Default)]
pub struct Look {
    pub jpeg: Vec<u8>,
    pub width: i32,
    pub height: i32,
    origin: Point,
    scale: f64,
    pub controls: Vec<Control>,
    pub text: String,
    /// Something was opened since: the numbers and the picture no longer count.
    pub stale: bool,
}

impl Look {
    pub fn to_screen(&self, x: f64, y: f64) -> Option<Point> {
        if x < 0.0 || y < 0.0 || x >= self.width as f64 || y >= self.height as f64 {
            return None;
        }
        Some(Point { x: self.origin.x + (x * self.scale) as i32, y: self.origin.y + (y * self.scale) as i32 })
    }
}

/// Password managers are never shown to Claude.
pub fn is_private(program: &str, title: &str) -> bool {
    const APPS: [&str; 9] = ["1password", "bitwarden", "keepass", "keepassxc", "dashlane", "lastpass", "enpass", "nordpass", "protonpass"];
    let (p, t) = (program.replace([' ', '-'], ""), title.to_lowercase().replace([' ', '-'], ""));
    // Apple's own have names that other windows may have in their title.
    ["passwords", "keychainaccess"].contains(&p.as_str()) || APPS.iter().any(|a| p.contains(a) || t.contains(a))
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

pub fn clip(s: &str, max: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max { one } else { one.chars().take(max).chain("…".chars()).collect() }
}

#[derive(Default)]
pub struct Found {
    pub controls: Vec<Control>,
    pub texts: Vec<String>,
    pub passwords: Vec<Rect>,
    pub values: Vec<String>,
}

/// Looks once a window that was just opened has something in it.
pub fn look_when_ready(ui: &Ui) -> Result<Look, String> {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    while controls_now(ui).len() < 3 && std::time::Instant::now() < end && !state::cancelled() {
        crate::act::pause(80);
    }
    look(ui)
}

/// The controls of the window in front as they are now.
pub fn controls_now(ui: &Ui) -> Vec<Control> {
    let front = os::front();
    os::area_of(front).map(|a| os::controls(ui, front, a).controls).unwrap_or_default()
}

/// The address of the page in the browser window in front.
pub fn address(ui: &Ui) -> Option<String> {
    let front = os::front();
    let read = |h: Win| {
        let f = os::controls(ui, h, os::area_of(h)?);
        let known = |c: &Control| { let n = c.name.to_lowercase(); n.contains("address") || n.contains("search or enter") || n.contains("smart search") };
        f.controls.iter().zip(f.values).find(|(c, v)| c.kind == "field" && known(c) && v.contains('.')).map(|(_, v)| v)
    };
    // A small bubble of the browser, such as "Restore pages", may be in front of its window.
    read(front).or_else(|| {
        let owner = os::owner(front);
        if owner != front && !owner.is_invalid() { read(owner) } else { None }
    }).or_else(|| {
        let name = program(front);
        windows().into_iter().find(|&h| h != front && program(h) == name).and_then(read)
    })
}

pub fn look(ui: &Ui) -> Result<Look, String> {
    look_at(ui, os::front())
}

/// Looks at the screen with this window as the one that counts.
pub fn look_at(ui: &Ui, front: Win) -> Result<Look, String> {
    let (app, name) = (program(front), title(front));
    if is_private(&app, &name) {
        return Err("A password manager is in front. I don't look at those.".into());
    }
    let area = os::area_of(front).ok_or("I can't see the screen.")?;
    let mut found = os::controls(ui, front, area);

    let (w, h) = (area.right - area.left, area.bottom - area.top);
    let scale = (w as f64 / MAX_WIDTH as f64).max(1.0);
    let (sw, sh) = ((w as f64 / scale) as i32, (h as f64 / scale) as i32);
    let mut px = os::grab(area, sw, sh)?;

    let mut hide = std::mem::take(&mut found.passwords);
    let mut open = vec![];
    for win in windows() {
        let (p, t) = (program(win), title(win));
        if is_private(&p, &t) {
            hide.extend(os::place(win));
        } else if p != "textinputhost" && t != "Program Manager" && open.len() < 20 {
            open.push(format!("\"{}\" ({p})", clip(&t, 80)));
        }
    }
    for r in hide {
        let to = |v: i32, from: i32, max: i32| (((v - from) as f64 / scale) as i32).clamp(0, max);
        for y in to(r.top, area.top, sh)..to(r.bottom, area.top, sh) {
            let row = (y * sw) as usize * 4;
            px[row + to(r.left, area.left, sw) as usize * 4..row + to(r.right, area.left, sw) as usize * 4].fill(0);
        }
    }
    let mut jpeg = vec![];
    jpeg_encoder::Encoder::new(&mut jpeg, 72)
        .encode(&px, sw as u16, sh as u16, jpeg_encoder::ColorType::Bgra)
        .map_err(|e| format!("The screenshot failed: {e}"))?;

    let mut text = format!("Window in front: \"{}\" ({app})\nOpen windows: {}\nControls of the window in front:\n", clip(&name, 120), open.join(", "));
    for (i, (c, v)) in found.controls.iter().zip(&found.values).enumerate() {
        let (x, y) = (((c.at.x - area.left) as f64 / scale) as i32, ((c.at.y - area.top) as f64 / scale) as i32);
        text += &format!("[{i}] {} \"{}\" @{x},{y}", c.kind, c.name);
        if !v.is_empty() {
            text += &format!(" = \"{v}\"");
        }
        text.push('\n');
    }
    if !found.texts.is_empty() {
        text += &format!("Text in it: {}\n", found.texts.join(" | "));
    }
    Ok(Look { jpeg, width: sw, height: sh, origin: Point { x: area.left, y: area.top }, scale, controls: found.controls, text, stale: false })
}

pub fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len() * 4 / 3 + 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}
