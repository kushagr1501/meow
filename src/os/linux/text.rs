//! Pictures in memory, and text from the fonts of the system.
use crate::draw::Mask;
use crate::state::lock;
use fontdue::{Font as Face, FontSettings};
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

pub struct Surface(Vec<u32>);

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Surface> {
        Some(Surface(vec![0; (w * h) as usize]))
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        &mut self.0
    }
}

/// A size, in pixels. All text is in the one typeface of the desktop.
#[derive(Clone, Copy, PartialEq)]
pub struct Font(i32);

pub fn font_number(f: Font) -> isize {
    f.0 as isize
}

pub fn fonts(dpi: i32) -> [Font; 3] {
    [20, 17, 15].map(|s| Font(s * dpi / 96))
}

fn load(file: &str) -> Option<Face> {
    Face::from_bytes(std::fs::read(file).ok()?, FontSettings::default()).ok()
}

/// The font file that fits a wish best.
fn matching(wish: &str) -> Option<String> {
    let o = Command::new("fc-match").args(["-f", "%{file}", wish]).stdin(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|f| !f.is_empty())
}

fn main_face() -> &'static Face {
    static MAIN: OnceLock<Face> = OnceLock::new();
    MAIN.get_or_init(|| {
        let known = ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"];
        matching("system-ui").and_then(|f| load(&f)).or_else(|| known.iter().find_map(|f| load(f))).expect("no font was found: install fontconfig and a font such as DejaVu Sans")
    })
}

/// The font that has this character.
fn face_for(c: char) -> &'static Face {
    static OTHERS: Mutex<Option<HashMap<char, &'static Face>>> = Mutex::new(None);
    let main = main_face();
    if c.is_control() || main.lookup_glyph_index(c) != 0 {
        return main;
    }
    let mut o = lock(&OTHERS);
    let o = o.get_or_insert_with(HashMap::new);
    if let Some(f) = o.get(&c) {
        return f;
    }
    // Characters of one script mostly come from one font, so look there first.
    let f = o.values().copied().find(|f| f.lookup_glyph_index(c) != 0)
        .or_else(|| matching(&format!(":charset={:x}", c as u32)).and_then(|f| load(&f)).filter(|f| f.lookup_glyph_index(c) != 0).map(|f| &*Box::leak(Box::new(f))))
        .unwrap_or(main);
    o.insert(c, f);
    f
}

fn advance(c: char, f: Font) -> f32 {
    if c.is_control() { 0.0 } else { face_for(c).metrics(c, f.0 as f32).advance_width }
}

fn long(t: &str, f: Font) -> f32 {
    t.chars().map(|c| advance(c, f)).sum()
}

/// Height of a line, and where in it the letters stand.
fn line(f: Font) -> (i32, i32) {
    let l = main_face().horizontal_line_metrics(f.0 as f32);
    l.map_or((f.0 * 5 / 4, f.0), |l| ((l.ascent - l.descent + l.line_gap).ceil() as i32, l.ascent.round() as i32))
}

/// Where each line begins, as bytes, when the text is broken into lines of at most this width.
pub fn breaks(t: &str, f: Font, wide: i32) -> Vec<usize> {
    let mut out = vec![0];
    let (mut x, mut space) = (0.0, None);
    for (i, c) in t.char_indices() {
        if c == '\n' {
            out.push(i + 1);
            (x, space) = (0.0, None);
            continue;
        }
        let w = advance(c, f);
        if x + w > wide as f32 && c != ' ' && i > *out.last().unwrap_or(&0) {
            // After the last space, or in the middle of a word that is too long.
            let at = space.unwrap_or(i);
            out.push(at);
            x = long(&t[at..i], f);
            space = None;
        }
        x += w;
        if c == ' ' {
            space = Some(i + 1);
        }
    }
    out
}

/// Width and height of a text. With `wrap`, in lines of at most that width.
pub fn measure(text: &str, font: Font, wrap: Option<i32>) -> (i32, i32) {
    if text.is_empty() {
        return (0, 0);
    }
    let tall = line(font).0;
    let Some(wide) = wrap else { return (long(text, font).ceil() as i32, tall) };
    let b = breaks(text, font, wide);
    let widest = (0..b.len()).map(|i| long(text[b[i]..b.get(i + 1).copied().unwrap_or(text.len())].trim_end(), font)).fold(0.0, f32::max);
    (widest.ceil() as i32, tall * b.len() as i32)
}

pub fn write(text: &str, font: Font, wrap: Option<(i32, i32)>) -> Option<Mask> {
    let (w, h) = wrap.unwrap_or_else(|| measure(text, font, None));
    let (w, h) = (w.clamp(1, 6000) + 2, h.clamp(1, 2000));
    let mut ink = vec![0u8; (w * h) as usize];
    let (tall, stand) = line(font);
    let starts = if wrap.is_some() { breaks(text, font, w - 2) } else { vec![0] };
    let fit = ((h + tall / 4) / tall).max(1) as usize;
    for (n, from) in starts.iter().enumerate().take(fit) {
        let mut l = text[*from..starts.get(n + 1).copied().unwrap_or(text.len())].trim_end_matches(['\n', '\r']).to_string();
        if n + 1 == fit && starts.len() > fit {
            while !l.is_empty() && long(&l, font) + advance('…', font) > (w - 2) as f32 {
                l.pop();
            }
            l.push('…');
        }
        let (mut x, base) = (0f32, n as i32 * tall + stand);
        for c in l.chars().filter(|c| !c.is_control()) {
            let (m, bits) = face_for(c).rasterize(c, font.0 as f32);
            let (left, top) = (x.round() as i32 + m.xmin, base - m.ymin - m.height as i32);
            for (i, v) in bits.iter().enumerate().filter(|(_, v)| **v > 0) {
                let (px, py) = (left + (i % m.width) as i32, top + (i / m.width) as i32);
                if (0..w).contains(&px) && (0..h).contains(&py) {
                    let p = &mut ink[(py * w + px) as usize];
                    *p = (*p).max(*v);
                }
            }
            x += m.advance_width;
        }
    }
    Some(Mask { w, h, ink })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_between_words() {
        let f = Font(20);
        let t = "open youtube and search for lofi beats";
        let b = breaks(t, f, 200);
        assert!(b.len() > 1 && b[1..].iter().all(|i| &t[i - 1..*i] == " "), "{b:?}");
        assert_eq!(breaks("a\nb", f, 200), [0, 2]);
        assert!(breaks(&"w".repeat(60), f, 200).len() > 2);
        assert_eq!(measure(t, f, Some(200)).1, line(f).0 * b.len() as i32);
    }
}
