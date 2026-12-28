//! What the bar looks like and how it behaves, the same on every system.
use crate::cat::{self, Life, Mood};
use crate::draw::{self, Canvas, Mask, DIM, GINGER, INK, WHITE};
use crate::os::{self, Font, Point, Rect};
use crate::state::{self, lock, Card, News, View, LEVEL, VIEW};
use crate::{act, agent, capture, log, voice};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering::SeqCst;
use std::time::Instant;

/// Room around the bar for its shadow and the cat, before scaling.
pub const M: i32 = 50;
/// From the top of the screen to the bar. The cat needs the space above it.
pub const TOP: i32 = 48;
pub const WIDE: i32 = 640;
pub const ROW: i32 = 60;
/// The text field grows up to this many lines, and scrolls after that.
pub const LINES: i32 = 6;
/// Where text begins below the first row.
pub const LEFT: i32 = 24;

/// The size of one of the cat's pixels: whole, or it would look torn.
pub fn cell(dpi: i32) -> i32 {
    ((dpi * 24 + 480) / 960).max(1)
}

/// Where the cat sits in the bar, and where text begins next to it.
pub fn cat_left(dpi: i32) -> i32 {
    14 * dpi / 96
}

pub fn text_left(dpi: i32) -> i32 {
    cat_left(dpi) + cat::W as i32 * cell(dpi) + 8 * dpi / 96
}

/// What moves.
#[derive(Default)]
pub struct Stage {
    pub canvas: Option<Canvas>,
    pub texts: HashMap<(String, isize, i32), Mask>,
    pub last: Option<Instant>,
    /// Seconds since the bar opened.
    pub age: f32,
    /// Seconds since it shows what it shows now.
    pub fresh: f32,
    pub open: f32,
    pub closing: bool,
    pub tall: f32,
    /// How far the bar still is below where it goes, when it grows upwards at the bottom of the screen.
    pub lag: f32,
    pub top: i32,
    pub glow: f32,
    pub cat: Life,
    /// What was typed when it was last looked at.
    pub typed: String,
    pub level: f32,
    pub wave: VecDeque<f32>,
    pub wave_age: f32,
    pub kind: u8,
    pub body: String,
    pub body_age: f32,
    pub fast: bool,
}

pub fn view() -> View {
    lock(&VIEW).clone()
}

pub fn body(v: &View) -> Option<String> {
    match v {
        View::Reply(s) | View::Confirm(s) => Some(s.clone()),
        View::Listening(_) if voice::chatting() => Some(lock(&state::ANSWERED_TEXT).clone()),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

/// What ends a conversation, said on its own.
pub fn is_goodbye(words: &str) -> bool {
    let w = plain(words);
    let w = w.strip_suffix(" meow").unwrap_or(&w);
    ["stop listening", "stop the mic", "close the mic", "turn off the mic", "turn off the microphone", "mic off", "stop voice mode", "bye", "goodbye", "bye bye", "good bye", "go to sleep"].contains(&w)
}

/// What ends a task or an answer, but not voice mode.
pub fn is_stop(words: &str) -> bool {
    let w = plain(words);
    let w = w.strip_suffix(" meow").unwrap_or(&w);
    ["stop", "stop it", "stop stop", "wait stop", "cancel", "cancel it", "cancel that", "no stop", "be quiet", "quiet", "shut up", "enough"].contains(&w)
}

/// Sounds that are no request.
pub fn is_filler(words: &str) -> bool {
    plain(words).split(' ').all(|w| ["", "um", "uh", "hmm", "mm", "mhm", "ah", "oh", "er", "huh"].contains(&w))
}

pub fn plain(words: &str) -> String {
    let w: String = words.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    w.trim().to_string()
}

/// An answer to something spoken begins with the words that were heard.
pub fn parts(body: &str) -> (&str, &str) {
    match body.strip_prefix('\u{201c}').and_then(|b| b.find("\u{201d}\n")) {
        Some(i) => (&body[..i + 6], &body[i + 7..]),
        None => ("", body),
    }
}

/// How tall the heard words are, with the space below them.
pub fn heard_tall(heard: &str, font: Font, wide: i32, dpi: i32) -> i32 {
    if heard.is_empty() { 0 } else { draw::measure(heard, font, Some(wide)).1.min(40 * dpi / 96) + 6 * dpi / 96 }
}

fn kind(v: &View) -> u8 {
    match v {
        View::Input => 0,
        View::Listening(_) => 1,
        View::Busy(_) => 2,
        View::Confirm(_) => 3,
        View::Reply(_) => 4,
        View::Setup(_) => 5,
    }
}

/// The nearest place where all of the bar and the cat can be seen.
pub fn within(area: Rect, (x, y): (i32, i32), wide: i32, tall: i32, above: i32) -> (i32, i32) {
    let fit = |at: i32, from: i32, to: i32| at.min(to).max(from);
    (fit(x, area.left, area.right - wide), fit(y, area.top + above, area.bottom - tall))
}

/// How far the cat comes out over the bar.
pub fn above(dpi: i32) -> i32 {
    cat::H as i32 * cell(dpi) - (ROW - 10) * dpi / 96
}

pub fn line_tall(font: Font) -> i32 {
    draw::measure("Ag", font, None).1
}

/// What the text field holds and where. Asked before drawing, as the field answers through this window.
pub struct Field {
    pub text: String,
    /// Where each line begins, and the selection, counted as Windows does.
    pub starts: Vec<usize>,
    /// The first line that shows, and how many do.
    pub first: usize,
    pub shown: usize,
    pub from: usize,
    pub to: usize,
    pub line_tall: i32,
}

/// Where the parts of the first steps are, from the top left of the bar.
pub struct Places {
    pub tall: i32,
    /// The middle of each step's line.
    rows: Vec<i32>,
    text: i32,
    progress: i32,
    pub buttons: Vec<Rect>,
}

pub fn places(card: &Card, fonts: [Font; 3], dpi: i32, wide: i32) -> Places {
    let p = |n: i32| n * dpi / 96;
    let (left, right) = (p(LEFT + 28), wide - p(LEFT));
    let mut l = Places { tall: 0, rows: vec![], text: 0, progress: 0, buttons: vec![] };
    let mut y = p(ROW + 12);
    let about = |l: &mut Places, y: &mut i32| {
        l.text = *y;
        *y += draw::measure(&card.text, fonts[1], Some(right - left)).1 + p(12);
        if card.progress.is_some() {
            l.progress = *y + p(2);
            *y += p(18);
        }
        let mut x = left;
        for b in &card.buttons {
            let w = draw::measure(b, fonts[1], None).0 + p(32);
            l.buttons.push(Rect { left: x, top: *y, right: x + w, bottom: *y + p(34) });
            x += w + p(10);
        }
        if !card.buttons.is_empty() {
            *y += p(34 + 12);
        }
    };
    for r in &card.rows {
        l.rows.push(y + p(15));
        y += p(30);
        if r.now {
            about(&mut l, &mut y);
        }
    }
    if !card.rows.iter().any(|r| r.now) {
        y += p(8);
        about(&mut l, &mut y);
    }
    l.tall = y + p(14);
    l
}

/// What painting needs to know besides what moves.
pub struct How<'a> {
    pub fonts: [Font; 3],
    pub dpi: i32,
    pub wide: i32,
    /// The height the bar is growing to.
    pub full: i32,
    pub shortcut: &'a str,
    pub recording: Option<u64>,
    pub chat: bool,
}

pub fn paint(s: &mut Stage, v: &View, f: &Field, how: &How) {
    let ([font, small, tiny], k, wide) = (how.fonts, how.dpi as f32 / 96.0, how.wide);
    let m = (M as f32 * k) as i32;
    let (w, tall) = (wide + 2 * m, s.tall.max(how.full as f32).ceil() as i32 + 2 * m);
    if s.canvas.as_ref().map_or(true, |c| c.w != w || c.h != tall) {
        s.canvas = Canvas::new(w, tall);
    }
    let Some(c) = s.canvas.as_mut() else { return };
    if s.texts.len() > 40 {
        s.texts.clear();
    }
    let texts = &mut s.texts;
    let mut ink = |t: &str, f: Font, wrap: Option<(i32, i32)>| -> Option<*const Mask> {
        if t.is_empty() {
            return None;
        }
        let key = (t.to_string(), os::font_number(f), wrap.map_or(0, |w| w.1));
        if !texts.contains_key(&key) {
            texts.insert(key.clone(), draw::write(t, f, wrap)?);
        }
        texts.get(&key).map(|m| m as *const Mask)
    };
    // The masks stay where they are while this frame is painted.
    macro_rules! text {
        ($t:expr, $font:expr, $wrap:expr, $at:expr, $y:expr, $from:expr, $to:expr, $a:expr, $c:expr) => {
            if let Some(m) = ink($t, $font, $wrap) {
                let m = unsafe { &*m };
                let at: i32 = $at(m.w);
                c.text(m, at, $y - if $wrap.is_none() { m.h / 2 } else { 0 }, $from, $to, $a, $c);
            }
        };
    }

    c.clear();
    let (mf, row) = (m as f32, ROW as f32 * k);
    let b = [mf, mf, mf + wide as f32, mf + s.tall];
    c.body(b, 20.0 * k, k, s.glow);
    let mid = mf + row / 2.0;
    let none: Option<(i32, i32)> = None;
    let fade = (s.fresh * 6.0).min(1.0);

    // The cat sits in the bar with its keyboard, and looks out over the top.
    let one = cell(how.dpi);
    let (cat_x, cat_y) = (m + cat_left(how.dpi), m + row as i32 - (10.0 * k) as i32 - cat::H as i32 * one);
    c.pill([(cat_x + one) as f32, mf + row - 13.0 * k, (cat_x + 50 * one) as f32, mf + row - 7.0 * k], 3.0 * k, 0.35, |_| [0.0, 0.03, 0.04]);
    c.art(&cat::picture(&s.cat), cat_x, cat_y, one);

    let left = m + text_left(how.dpi);
    let (cx, ax) = (mf + wide as f32 - 27.0 * k, mf + wide as f32 - 63.0 * k);
    let mut right = (ax - 28.0 * k) as i32;
    let mid_i = mid as i32;
    match v {
        View::Input | View::Reply(_) => {
            if f.text.is_empty() {
                // The shortcut as keys, from right to left.
                let hint: Vec<(&str, bool)> = if how.recording.is_some() {
                    vec![("Type stop to end it", false)]
                } else if how.shortcut.contains('+') {
                    std::iter::once(("Hold", false)).chain(how.shortcut.split('+').map(|t| (t, true))).chain([("to talk", false)]).collect()
                } else {
                    vec![("Click the mic to talk", false)]
                };
                let long: i32 = hint.iter().filter_map(|(t, key)| ink(t, tiny, None).map(|m| unsafe { (*m).w } + (if *key { 19.0 } else { 5.0 } * k) as i32)).sum();
                let prompt = ink("Ask Meow anything", font, None).map_or(0, |m| unsafe { (*m).w });
                // Too long a shortcut goes without its words.
                let hint = if long + prompt + left > right { hint.into_iter().filter(|h| h.1).collect() } else { hint };
                let a = (s.age * 3.0 - 0.5).clamp(0.0, 1.0);
                let mut x = right;
                for (t, key) in hint.into_iter().rev() {
                    let Some(m) = ink(t, tiny, None) else { continue };
                    let m = unsafe { &*m };
                    let pad = if key { (7.0 * k) as i32 } else { 0 };
                    if key {
                        let r = [(x - m.w - 2 * pad) as f32, mid - 11.0 * k, x as f32, mid + 11.0 * k];
                        c.pill(r, 5.0 * k, 0.11 * a, |_| WHITE);
                    }
                    c.text(m, x - m.w - pad, mid_i - m.h / 2, left, right, a, |_| if key { WHITE } else { DIM });
                    x -= m.w + 2 * pad + (5.0 * k) as i32;
                }
                if let Some(t) = how.recording {
                    // It is only seen here: Meow leaves itself out of the recording.
                    c.pill([left as f32, mid - 6.0 * k, left as f32 + 12.0 * k, mid + 6.0 * k], 6.0 * k, 0.65 + 0.35 * (s.age * 4.0).sin(), |_| [1.0, 0.25, 0.28]);
                    text!(&format!("Recording {}:{:02}", t / 60, t % 60), font, none, |_| left + (22.0 * k) as i32, mid_i, left, right, 1.0, |_| WHITE);
                } else {
                    text!("Ask Meow anything", font, none, |_| left, mid_i, left, right, 0.95, |_| DIM);
                }
                c.pill([ax - 18.0 * k, mid - 18.0 * k, ax + 18.0 * k, mid + 18.0 * k], 18.0 * k, 0.08, |_| WHITE);
                c.mic(ax, mid, k, WHITE, 0.92);
            } else {
                right = (ax - 22.0 * k) as i32;
                let units: Vec<u16> = f.text.encode_utf16().collect();
                let part = |a: usize, b: usize| String::from_utf16_lossy(&units[a.min(units.len())..b.clamp(a.min(units.len()), units.len())]);
                // The caret is in the last line that begins before it.
                let caret = f.starts.iter().rposition(|b| *b <= f.to).unwrap_or(0);
                for (n, i) in (f.first..f.starts.len()).take(f.shown).enumerate() {
                    let (begin, end) = (f.starts[i], f.starts.get(i + 1).copied().unwrap_or(units.len()));
                    let y = mid_i + n as i32 * f.line_tall;
                    let (yf, half) = (y as f32, 11.0 * k);
                    let at = |to: usize| left + draw::measure(&part(begin, to), font, None).0;
                    let (a, b) = (f.from.max(begin), f.to.min(end));
                    if b > a {
                        c.pill([at(a) as f32, yf - half - 2.0 * k, (at(b) as f32).min(right as f32), yf + half + 2.0 * k], 4.0 * k, 0.30, |_| GINGER);
                    } else if f.from == f.to && i == caret && (s.age * 1.9) as i32 % 2 == 0 {
                        let x = (at(f.to) as f32 + 1.0).min(right as f32);
                        c.pill([x, yf - half, x + 2.0 * k, yf + half], k, 1.0, |_| GINGER);
                    }
                    text!(part(begin, end).trim_end_matches(['\r', '\n']), font, none, |_| left, y, left, right + (3.0 * k) as i32, 1.0, |_| WHITE);
                }
                // More lines than show: where in them this is.
                if f.starts.len() > f.shown {
                    let (all, top) = (f.starts.len() as f32, mid - f.line_tall as f32 / 2.0);
                    let long = (f.shown as i32 * f.line_tall) as f32;
                    let y = top + long * f.first as f32 / all;
                    let x = right as f32 + 6.0 * k;
                    let y = y.max(mid + 24.0 * k).min(top + long - 14.0 * k); // Below the button.
                    c.pill([x, y, x + 3.0 * k, (y + long * f.shown as f32 / all).min(top + long)], 1.5 * k, 0.35, |_| WHITE);
                }
                c.pill([ax - 18.0 * k, mid - 18.0 * k, ax + 18.0 * k, mid + 18.0 * k], 18.0 * k, 1.0, |_| GINGER);
                let up = |dx: f32, dy: f32| [ax + dx * k, mid + dy * k];
                c.line(up(0.0, 7.0), up(0.0, -6.5), 2.3 * k, INK, 1.0);
                c.line(up(0.0, -7.0), up(-5.6, -1.4), 2.3 * k, INK, 1.0);
                c.line(up(0.0, -7.0), up(5.6, -1.4), 2.3 * k, INK, 1.0);
            }
        }
        View::Listening(words) => {
            // The newest sound is in the middle and runs to both sides.
            let (step, bars) = (6.2 * k, 9i32);
            let centre = ax - 40.0 * k;
            for i in -bars..=bars {
                let far = i.unsigned_abs() as f32 / bars as f32;
                let l = s.wave.get(i.unsigned_abs() as usize).copied().unwrap_or(0.0);
                let idle = 0.05 + 0.03 * (s.age * 5.0 + i as f32 * 0.7).sin();
                let tall = (3.0 + 32.0 * (l.powf(1.4) * (1.0 - far * far * 0.75) + idle)).min(38.0) * k;
                let x = centre + i as f32 * step;
                c.pill([x - 1.6 * k, mid - tall / 2.0, x + 1.6 * k, mid + tall / 2.0], 1.6 * k, 1.0 - far * 0.65, |_| GINGER);
            }
            right = (centre - 9.5 * step - 10.0 * k) as i32;
            if words.is_empty() {
                if how.chat {
                    text!("Mic stays on", tiny, none, |w| right - w, mid_i, left, right, 0.75, |_| DIM);
                }
                text!("Listening…", font, none, |_| left, mid_i, left, right, 0.82 + 0.16 * (s.age * 4.0).sin(), |_| WHITE);
            } else {
                // The end of a long sentence is what matters.
                let from = left as f32;
                let cut = ink(words, font, None).is_some_and(|m| unsafe { (*m).w } > right - left);
                text!(words, font, none, |w: i32| if w > right - left { right - w } else { left }, mid_i, left, right, 1.0, |x| {
                    let a = if cut { ((x - from) / (26.0 * k)).clamp(0.35, 1.0) } else { 1.0 };
                    WHITE.map(|v| v * a)
                });
            }
        }
        View::Busy(t) => {
            if how.chat {
                // The microphone is still open.
                for i in -3i32..=3 {
                    let l = s.wave.get(i.unsigned_abs() as usize).copied().unwrap_or(0.0);
                    let (x, tall) = (right as f32 - 20.0 * k + i as f32 * 5.0 * k, (3.0 + 20.0 * l * (1.0 - i.abs() as f32 * 0.2)) * k);
                    c.pill([x - 1.3 * k, mid - tall / 2.0, x + 1.3 * k, mid + tall / 2.0], 1.3 * k, 0.9, |_| GINGER);
                }
                text!("Say stop", tiny, none, |w| right - w - (46.0 * k) as i32, mid_i, left, right, 0.75, |_| DIM);
            } else {
                text!("Esc twice to stop", tiny, none, |w| right - w, mid_i, left, right, 0.75, |_| DIM);
            }
            let light = left as f32 + ((s.age * 0.62) % 1.35 - 0.15) * 420.0 * k;
            text!(&format!("{t}…"), font, none, |_| left, mid_i, left, right - (110.0 * k) as i32, 0.35 + 0.65 * fade, |x| {
                let near = (1.0 - (x - light).abs() / (70.0 * k)).max(0.0);
                std::array::from_fn(|i| DIM[i] + (WHITE[i] - DIM[i]) * near)
            });
            c.pill([ax - 18.0 * k, mid - 18.0 * k, ax + 18.0 * k, mid + 18.0 * k], 18.0 * k, 0.10, |_| WHITE);
            c.pill([ax - 5.5 * k, mid - 5.5 * k, ax + 5.5 * k, mid + 5.5 * k], 2.5 * k, 0.95, |_| WHITE);
        }
        View::Confirm(_) => {
            text!("Just checking", font, none, |_| left, mid_i, left, right, 1.0, |_| GINGER);
        }
        View::Setup(card) => {
            text!(&card.title, font, none, |_| left, mid_i, left, right, 1.0, |_| WHITE);
            let far = mf as i32 + wide - (48.0 * k) as i32;
            text!(&card.count, tiny, none, |w| far - w, mid_i, left, far, 0.9, |_| DIM);
            let at = places(card, how.fonts, how.dpi, wide);
            let (x, end) = (m + (LEFT as f32 * k) as i32, m + wide - (LEFT as f32 * k) as i32);
            let inner = x + 28 * how.dpi / 96;
            c.pill([x as f32, mf + row - 0.5, end as f32, mf + row + 0.5], 0.5, 0.12, |_| WHITE);
            for (n, (r, y)) in card.rows.iter().zip(&at.rows).enumerate() {
                let y = m + y;
                let (ox, oy, half) = (x as f32 + 9.0 * k, y as f32, 9.0 * k);
                let round = [ox - half, oy - half, ox + half, oy + half];
                if r.done {
                    c.pill(round, half, 0.16, |_| WHITE);
                    let on = |dx: f32, dy: f32| [ox + dx * k, oy + dy * k];
                    c.line(on(-3.6, 0.2), on(-1.0, 2.9), 1.7 * k, WHITE, 0.95);
                    c.line(on(-1.0, 2.9), on(3.9, -2.9), 1.7 * k, WHITE, 0.95);
                } else {
                    if r.now { c.pill(round, half, 1.0, |_| GINGER) } else { c.pill(round, half, 0.08, |_| WHITE) }
                    text!(&(n + 1).to_string(), tiny, none, |w| ox.round() as i32 - w / 2, y, x, end, 1.0, |_| if r.now { INK } else { DIM });
                }
                text!(r.name, small, none, |_| inner, y, inner, end, 1.0, |_| if r.now { WHITE } else { DIM });
                text!(&r.note, tiny, none, |w| end - w, y, inner, end, 0.9, |_| DIM);
            }
            text!(&card.text, small, Some((end - inner, how.full)), |_| inner, m + at.text, inner, end, 0.4 + 0.6 * fade, |_| if card.rows.iter().any(|r| r.now) { DIM.map(|v| v + (1.0 - v) * 0.35) } else { WHITE });
            if let Some(p) = card.progress {
                let (y, w) = ((m + at.progress) as f32, (end - inner) as f32);
                c.pill([inner as f32, y, end as f32, y + 6.0 * k], 3.0 * k, 0.12, |_| WHITE);
                c.pill([inner as f32, y, inner as f32 + (w * p).max(6.0 * k), y + 6.0 * k], 3.0 * k, 1.0, |_| GINGER);
            }
            for (i, (b, r)) in card.buttons.iter().zip(&at.buttons).enumerate() {
                let main = i == 0 && card.main;
                let b4 = [(m + r.left) as f32, (m + r.top) as f32, (m + r.right) as f32, (m + r.bottom) as f32];
                if main { c.pill(b4, 10.0 * k, 1.0, |_| GINGER) } else { c.pill(b4, 10.0 * k, 0.10, |_| WHITE) }
                text!(b, small, none, |w| m + (r.left + r.right) / 2 - w / 2, m + (r.top + r.bottom) / 2, m, m + wide, 1.0, |_| if main { INK } else { WHITE });
            }
        }
    }
    let x = 4.6 * k;
    c.line([cx - x, mid - x], [cx + x, mid + x], 1.6 * k, DIM, 0.9);
    c.line([cx - x, mid + x], [cx + x, mid - x], 1.6 * k, DIM, 0.9);

    let t = s.body.clone();
    if !t.is_empty() {
        // Below everything that was typed.
        let row = row + ((f.shown as i32 - 1) * f.line_tall) as f32;
        // It comes in as the bar has grown, sliding a little.
        let a = ((s.body_age - 0.06) * 5.0).clamp(0.0, 1.0);
        let slide = ((1.0 - a) * 8.0 * k) as i32;
        let pad = (LEFT as f32 * k) as i32;
        c.pill([mf + pad as f32, mf + row - 0.5, mf + (wide - pad) as f32, mf + row + 0.5], 0.5, 0.12 * a, |_| WHITE);
        let ask = matches!(v, View::Confirm(_));
        let full = how.full;
        let (heard, answer) = parts(&t);
        let above = heard_tall(heard, tiny, wide - 2 * pad, how.dpi);
        let top = m + row as i32 + (14.0 * k) as i32 + slide;
        if above > 0 {
            text!(heard, tiny, Some((wide - 2 * pad, above)), |_| m + pad, top, m, m + wide, a, |_| DIM);
        }
        let space = full - row as i32 - above - ((30.0 + if ask { 50.0 } else { 0.0 }) * k) as i32;
        text!(answer, small, Some((wide - 2 * pad, space.max(1))), |_| m + pad, top + above, m, m + wide, a, |_| WHITE);
        if ask {
            for (r, t, yes) in [(116.0 + 20.0, "Yes  Enter", true), (116.0 * 2.0 + 30.0, "No  Esc", false)] {
                let x0 = mf + wide as f32 - r * k;
                let y0 = mf + full as f32 - 54.0 * k + slide as f32;
                let r = [x0, y0, x0 + 116.0 * k, y0 + 36.0 * k];
                if yes { c.pill(r, 10.0 * k, a, |_| GINGER) } else { c.pill(r, 10.0 * k, 0.10 * a, |_| WHITE) }
                text!(t, small, none, |w| ((r[0] + r[2]) / 2.0) as i32 - w / 2, ((r[1] + r[3]) / 2.0) as i32, m, m + wide, a, |_| if yes { INK } else { WHITE });
            }
        }
    }

}

/// Where the bar is and what else its picture depends on.
pub struct Scene<'a> {
    pub fonts: [Font; 3],
    pub dpi: i32,
    pub target: Rect,
    pub mouse: Point,
    /// The user is moving it.
    pub dragged: bool,
    pub shortcut: &'a str,
}

/// Moves everything on by the time that passed, and paints it. Gives the milliseconds until the next picture,
/// or nothing once the bar has gone.
pub fn step(s: &mut Stage, v: &View, text: String, f: &Field, scene: &Scene) -> Option<u32> {
    let Scene { fonts, dpi, target, mouse, dragged, shortcut } = *scene;
    let now = Instant::now();
    let dt = s.last.map_or(0.016, |l| (now - l).as_secs_f32()).min(0.05);
    s.last = Some(now);
    s.age += dt;
    s.fresh += dt;
    if s.kind != kind(v) {
        (s.kind, s.fresh) = (kind(v), 0.0);
        s.wave.clear();
    }
    s.body_age += dt;
    if s.body != text {
        (s.body, s.body_age) = (text, 0.0);
    }
    let near = |now: f32, to: f32, speed: f32| to + (now - to) * (-dt * speed).exp();
    let listening = matches!(v, View::Listening(_));
    let busy = matches!(v, View::Busy(_));
    let lively = listening || busy;
    s.level = near(s.level, if listening || voice::chatting() { f32::from_bits(LEVEL.load(SeqCst)) } else { 0.0 }, 14.0);
    s.open = if s.closing { (s.open - dt * 9.0).max(0.0) } else { near(s.open, 1.0, 13.0) };
    s.lag = near(if s.open < 0.05 || dragged || s.age < 0.1 { 0.0 } else { s.lag + (s.top - target.top) as f32 }, 0.0, 17.0);
    s.top = target.top;
    s.tall = near(s.tall, (target.bottom - target.top) as f32, 17.0);
    // The rim is lit when the microphone is open or a yes is needed.
    let shine = match v {
        View::Confirm(_) => 0.9,
        _ if listening || voice::chatting() => 0.45 + 0.55 * s.level,
        _ => 0.0,
    };
    s.glow = near(s.glow, shine, 9.0);

    // The cat types along, and watches the mouse, which is also where Meow is at work.
    s.cat.struck += dt;
    s.cat.still += dt;
    if s.typed != f.text {
        s.typed.clone_from(&f.text);
        (s.cat.struck, s.cat.still) = (0.0, 0.0);
        s.cat.strokes += 1;
    }
    let k = dpi as f32 / 96.0;
    let (dx, dy) = (mouse.x as f32 - target.left as f32 - 80.0 * k, mouse.y as f32 - target.top as f32);
    let far = dx.hypot(dy).max(260.0 * k);
    let look = [near(s.cat.look[0], dx / far, 14.0), near(s.cat.look[1], dy / far, 14.0)];
    let watching = (s.cat.look[0] - look[0]).abs() + (s.cat.look[1] - look[1]).abs() > 0.004;
    let mood = match v {
        View::Busy(_) => Mood::Work,
        View::Confirm(_) => Mood::Ask,
        _ if !s.body.is_empty() && s.body_age < 1.8 => Mood::Done,
        View::Listening(_) => Mood::Listen,
        View::Reply(_) if s.body_age < 12.0 && s.cat.struck > 1.0 => Mood::Done,
        _ => Mood::Rest,
    };
    if mood != s.cat.mood {
        (s.cat.mood, s.cat.t, s.cat.still) = (mood, 0.0, 0.0);
    }
    s.cat = Life { t: s.cat.t + dt, age: s.age, level: s.level, look, calm: !os::moves(), film: capture::recording().is_some(), ..s.cat };
    let restless = watching || cat::acts(&s.cat);
    s.wave_age += dt;
    while s.wave_age > 0.045 {
        s.wave_age -= 0.045;
        s.wave.push_front(s.level);
        s.wave.truncate(26);
    }
    if s.closing && s.open <= 0.0 {
        s.canvas = None;
        s.texts.clear();
        return None;
    }
    let how = How { fonts, dpi, wide: target.right - target.left, full: target.bottom - target.top, shortcut, recording: capture::recording(), chat: voice::chatting() };
    paint(s, v, f, &how);
    // Nothing moves any more: from now on only the caret and a blink.
    s.fast = lively || restless || dragged || s.lag.abs() > 0.3 || s.closing || s.fresh < 1.2 || s.age < 1.6 || (s.tall - (target.bottom - target.top) as f32).abs() > 0.3 || (s.glow - shine).abs() > 0.01;
    // Voice mode can stay on for hours: while nobody speaks, fewer pictures do.
    let quiet = listening && s.level < 0.06 && s.fresh > 1.2 && s.body_age > 2.0 && !restless;
    Some(if quiet { 45 } else if s.fast { 10 } else { 130 })
}

/// What the window has to do about something that was said.
pub enum Next {
    Nothing,
    Refresh,
    StopListening,
    Submit(String),
}

/// Something was said. In voice mode this can be at any time, also while Meow works.
pub fn heard() -> Next {
    let chat = voice::chatting();
    let busy = matches!(view(), View::Busy(_) | View::Confirm(_));
    // While busy the newest words count, as the ones before them are waiting for their turn.
    let words = if busy { lock(&voice::HEARD).pop_back() } else { lock(&voice::HEARD).pop_front() };
    let Some(words) = words else { return Next::Nothing };
    if chat && is_goodbye(&words) {
        log::line("voice mode ended by voice");
        voice::cancel();
        return if busy { Next::Refresh } else { Next::StopListening };
    }
    if busy {
        if is_stop(&words) || (matches!(view(), View::Confirm(_)) && plain(&words) == "no") {
            lock(&voice::HEARD).clear();
            lock(&voice::MORE).clear();
            if matches!(view(), View::Confirm(_)) { state::answer(false) } else { state::cancel() }
        } else if !is_filler(&words) {
            // It joins the task that is being worked on.
            lock(&voice::MORE).push_back(words);
            if !matches!(view(), View::Busy(_) | View::Confirm(_)) {
                hand_back(); // The task ended this very moment.
            }
        }
        return Next::Nothing;
    }
    let empty = !words.chars().any(char::is_alphanumeric);
    if chat && (empty || is_filler(&words) || (is_stop(&words) && capture::order(&words).is_none())) {
        *lock(&VIEW) = View::Listening(String::new());
        if !lock(&voice::HEARD).is_empty() {
            os::tell_bar(News::Heard);
        }
        return Next::Refresh;
    }
    if empty {
        *lock(&state::ANSWERED_TEXT) = "I didn't catch that. Try once more.".into();
        return Next::StopListening;
    }
    *lock(&VIEW) = View::Input;
    Next::Submit(words)
}

/// What came too late for the last task becomes the next one.
fn hand_back() {
    if let Some(m) = voice::more() {
        lock(&voice::HEARD).push_front(m);
    }
    if !lock(&voice::HEARD).is_empty() {
        os::tell_bar(News::Heard);
    }
}

/// Does a task in a thread of its own, and shows what came of it.
pub fn work_on(task: String, spoken: bool, chat: bool) {
    std::thread::spawn(move || {
        act::pause(if spoken { 30 } else { 150 });
        let out = std::panic::catch_unwind(|| agent::run(&task, spoken, spoken && chat)).unwrap_or_else(|_| Err("Something went wrong inside Meow.".into()));
        let mut say = out.unwrap_or_else(|e| e);
        if spoken {
            // What was heard is always shown, so that nobody has to wonder.
            say = format!("\u{201c}{}\u{201d}\n{}", task.trim(), if say.is_empty() { "That did not sound like it was for me, so I did nothing." } else { &say });
        }
        if !say.is_empty() {
            *lock(&state::ANSWERED_TEXT) = say.clone();
        }
        if voice::chatting() {
            state::show(View::Listening(String::new()));
            hand_back();
        } else {
            state::show(View::Reply(say));
        }
    });
}

/// Paints every state into pictures, to check the look without using the screen, and the icon.
#[cfg(debug_assertions)]
pub fn looks(dir: &str) {
    let save = |name: &str, w: i32, h: i32, rgba: Vec<u8>| {
        let mut e = png::Encoder::new(std::fs::File::create(format!("{dir}/{name}.png")).unwrap(), w as u32, h as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&rgba).unwrap();
    };
    let dpi = std::env::var("LOOK_DPI").ok().and_then(|d| d.parse().ok()).unwrap_or(96);
    {
        let fonts = os::fonts(dpi);
        let wave: VecDeque<f32> = (0..26).map(|i| (0.55 + 0.45 * (i as f32 * 1.3).sin()) * (1.0 - i as f32 / 30.0)).collect();
        let long = "\u{201c}What is on my calendar and what should I do first tomorrow morning before the call\u{201d}\nYou have three meetings tomorrow. The first is at 10:00 with the design team, so start with the slides: they are still missing the pricing page and two screenshots.\n\nAfter that you are free until 15:30.";
        type Row<'a> = (&'a str, View, &'a str, &'a str, bool, Option<u64>, Life);
        let cat = Life { age: 3.5, t: 3.5, still: 3.5, struck: 9.0, look: [0.5, 0.6], level: 0.5, ..Default::default() };
        let states: Vec<Row> = vec![
            ("1", View::Input, "", "", false, None, cat),
            ("2", View::Input, "Find me a flight to Goa on Friday", "", false, None, Life { struck: 0.0, strokes: 3, ..cat }),
            ("3", View::Listening(String::new()), "", "", true, None, Life { mood: Mood::Listen, level: 0.1, ..cat }),
            ("4", View::Listening("open youtube and search for lofi beats to study".into()), "", "", true, None, Life { mood: Mood::Listen, ..cat }),
            ("5", View::Busy("Searching YouTube".into()), "", "", false, None, Life { mood: Mood::Work, t: 0.6, ..cat }),
            ("6", View::Busy("Looking".into()), "", "", true, None, Life { mood: Mood::Work, t: 5.2, ..cat }),
            ("7", View::Reply(String::new()), "", "The capital of Japan is Tokyo.", false, None, Life { mood: Mood::Done, t: 0.1, ..cat }),
            ("8", View::Reply(String::new()), "", long, false, None, Life { mood: Mood::Done, ..cat }),
            ("9", View::Confirm(String::new()), "", "Delete \u{201c}old photos\u{201d} for good?", false, None, Life { mood: Mood::Ask, ..cat }),
            ("10", View::Input, "", "", false, Some(83), Life { still: 99.0, age: 5.0, film: true, ..cat }),
            ("11", View::Busy("Searching YouTube".into()), "", "", false, Some(83), Life { mood: Mood::Work, t: 0.6, age: 5.0, film: true, ..cat }),
            ("12", View::Reply(String::new()), "", "Recording the screen. Say or type \"stop recording\" to end it.", false, Some(1), Life { mood: Mood::Done, t: 0.1, age: 5.0, film: true, ..cat }),
        ];
        for (name, v, typed, body, chat, recording, cat) in states {
            let wide = WIDE * dpi / 96;
            let mut full = ROW * dpi / 96;
            if !body.is_empty() {
                let (heard, answer) = parts(body);
                let inner = wide - 2 * (LEFT * dpi / 96);
                full += heard_tall(heard, fonts[2], inner, dpi) + draw::measure(answer, fonts[1], Some(inner)).1 + 30 * dpi / 96 + if matches!(v, View::Confirm(_)) { 50 * dpi / 96 } else { 0 };
            }
            let glow = if matches!(v, View::Confirm(_)) { 0.9 } else if chat { 0.75 } else { 0.0 };
            let mut s = Stage { age: 9.0, fresh: 9.0, open: 1.0, tall: full as f32, glow, cat, level: 0.5, wave: wave.clone(), body: body.into(), body_age: 9.0, ..Default::default() };
            let end = typed.encode_utf16().count();
            paint(&mut s, &v, &Field { text: typed.into(), starts: vec![0], first: 0, shown: 1, from: end, to: end, line_tall: line_tall(fonts[0]) }, &How { fonts, dpi, wide, full, shortcut: if cfg!(target_os = "macos") { "Option+Space" } else { "Alt+Space" }, recording, chat });
            let c = s.canvas.as_mut().unwrap();
            save(name, c.w, c.h, c.rgba());
        }
        #[cfg(target_os = "macos")]
        for (n, card) in os::setup::samples().into_iter().enumerate() {
            let wide = WIDE * dpi / 96;
            let full = places(&card, fonts, dpi, wide).tall;
            let mut s = Stage { age: 9.0, fresh: 9.0, open: 1.0, tall: full as f32, cat, ..Default::default() };
            paint(&mut s, &View::Setup(card), &Field { text: String::new(), starts: vec![0], first: 0, shown: 1, from: 0, to: 0, line_tall: line_tall(fonts[0]) }, &How { fonts, dpi, wide, full, shortcut: "Option+Space", recording: None, chat: false });
            let c = s.canvas.as_mut().unwrap();
            save(&format!("setup{}", n + 1), c.w, c.h, c.rgba());
        }
        let mut c = Canvas::new(cat::W as i32, cat::H as i32).unwrap();
        c.clear();
        c.art(&cat::head(), 0, 0, 1);
        save("icon", c.w, c.h, c.rgba());
        // Films of the cat alone, 20 pictures a second.
        for (name, mood) in [("rest", Mood::Rest), ("listen", Mood::Listen), ("work", Mood::Work), ("ask", Mood::Ask), ("done", Mood::Done)] {
            for n in 0..if mood == Mood::Rest { 640 } else { 124 } {
                let t = n as f32 / 20.0;
                let still = if t > 28.0 { 99.0 } else { 0.0 };
                c.clear();
                c.art(&cat::picture(&Life { mood, t, age: t, still, struck: 9.0, look: [(t * 0.8).sin(), 0.5], level: (t * 3.0).sin().max(0.0), ..Default::default() }), 0, 0, 1);
                save(&format!("film/{name}{n:03}"), c.w, c.h, c.rgba());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_stays_on_the_screen() {
        let screen = Rect { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert_eq!(within(screen, (600, 500), 640, 60, 28), (600, 500));
        assert_eq!(within(screen, (-90, -90), 640, 60, 28), (0, 28));
        assert_eq!(within(screen, (5000, 5000), 640, 60, 28), (1280, 972));
        // An answer at the bottom grows upwards, and one too tall keeps its top.
        assert_eq!(within(screen, (600, 972), 640, 300, 28), (600, 732));
        assert_eq!(within(screen, (600, 972), 640, 2000, 28), (600, 28));
        // A screen to the left of the first.
        assert_eq!(within(Rect { left: -1920, right: 0, ..screen }, (-300, 400), 640, 60, 28), (-640, 400));
    }

    #[test]
    fn conversation_words() {
        assert!(is_goodbye("Stop listening.") && is_goodbye("Bye, Meow!") && is_stop("Stop.") && !is_goodbye("Stop."));
        assert!(!is_goodbye("Stop the music") && !is_goodbye("Say goodbye to Sam"));
        assert!(is_filler("Um.") && is_filler("Mm, uh") && !is_filler("Oh open Notepad") && !is_filler("No."));
    }
}
