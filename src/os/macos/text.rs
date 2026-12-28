//! Pictures in memory, and text drawn by Core Text in the font of the system.
use super::cf::{CGPoint, CGRect, Cf, Ref};
use crate::draw::Mask;
use crate::state::lock;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    fn CTFontCreateUIFontForLanguage(kind: u32, size: f64, language: Ref) -> Ref;
    fn CTFontGetAscent(f: Ref) -> f64;
    fn CTFontGetDescent(f: Ref) -> f64;
    fn CTFontGetLeading(f: Ref) -> f64;
    fn CTLineCreateWithAttributedString(s: Ref) -> Ref;
    fn CTLineGetTypographicBounds(l: Ref, up: *mut f64, down: *mut f64, gap: *mut f64) -> f64;
    fn CTLineDraw(l: Ref, c: Ref);
    fn CTTypesetterCreateWithAttributedString(s: Ref) -> Ref;
    fn CTTypesetterSuggestLineBreak(t: Ref, from: isize, wide: f64) -> isize;
    static kCTFontAttributeName: Ref;
    static kCTForegroundColorFromContextAttributeName: Ref;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFAttributedStringCreate(a: Ref, s: Ref, how: Ref) -> Ref;
}
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateDeviceGray() -> Ref;
    fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    fn CGContextSetGrayFillColor(c: Ref, gray: f64, alpha: f64);
    fn CGContextSetTextPosition(c: Ref, x: f64, y: f64);
}

pub struct Surface(Vec<u32>);

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Surface> {
        Some(Surface(vec![0; (w * h) as usize]))
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        &mut self.0
    }
}

/// A size, in pixels. All text is in the one typeface of the system.
#[derive(Clone, Copy, PartialEq)]
pub struct Font(i32);

pub fn font_number(f: Font) -> isize {
    f.0 as isize
}

pub fn fonts(dpi: i32) -> [Font; 3] {
    [20, 17, 15].map(|s| Font(s * dpi / 96))
}

/// How a text in this font looks, for Core Text, and the height of a line and where in it the letters stand.
fn face(f: Font) -> (Cf, i32, i32) {
    static KNOWN: Mutex<Option<HashMap<i32, (Cf, i32, i32)>>> = Mutex::new(None);
    lock(&KNOWN).get_or_insert_with(HashMap::new).entry(f.0).or_insert_with(|| unsafe {
        let font = Cf::own(CTFontCreateUIFontForLanguage(2, f.0 as f64, std::ptr::null())).expect("the system font");
        let (up, down, gap) = (CTFontGetAscent(font.raw()), CTFontGetDescent(font.raw()), CTFontGetLeading(font.raw()));
        (Cf::dict(&[(kCTFontAttributeName, font), (kCTForegroundColorFromContextAttributeName, Cf::yes())]), (up + down + gap).ceil() as i32, up.round() as i32)
    }).clone()
}

fn styled(t: &str, f: Font) -> Option<Cf> {
    Cf::own(unsafe { CFAttributedStringCreate(std::ptr::null(), Cf::string(t).raw(), face(f).0.raw()) })
}

fn set(t: &str, f: Font) -> Option<Cf> {
    Cf::own(unsafe { CTLineCreateWithAttributedString(styled(t, f)?.raw()) })
}

fn long(t: &str, f: Font) -> f64 {
    let none = std::ptr::null_mut();
    if t.is_empty() { 0.0 } else { set(t, f).map_or(0.0, |l| unsafe { CTLineGetTypographicBounds(l.raw(), none, none, none) }) }
}

/// Where each line begins, as bytes, when the text is broken into lines of at most this width.
pub fn breaks(t: &str, f: Font, wide: i32) -> Vec<usize> {
    let mut out = vec![0];
    if t.is_empty() {
        return out;
    }
    let Some(setter) = styled(t, f).and_then(|s| Cf::own(unsafe { CTTypesetterCreateWithAttributedString(s.raw()) })) else { return out };
    // Core Text counts in UTF-16.
    let mut bytes: Vec<usize> = t.char_indices().flat_map(|(i, c)| std::iter::repeat_n(i, c.len_utf16())).collect();
    let all = bytes.len();
    bytes.push(t.len());
    let mut at = 0;
    loop {
        at += (unsafe { CTTypesetterSuggestLineBreak(setter.raw(), at as isize, wide.max(1) as f64) }).max(1) as usize;
        if at >= all {
            break;
        }
        out.push(bytes[at]);
    }
    if t.ends_with('\n') {
        out.push(t.len());
    }
    out
}

/// Width and height of a text. With `wrap`, in lines of at most that width.
pub fn measure(text: &str, font: Font, wrap: Option<i32>) -> (i32, i32) {
    if text.is_empty() {
        return (0, 0);
    }
    let tall = face(font).1;
    let Some(wide) = wrap else { return (long(text, font).ceil() as i32, tall) };
    let b = breaks(text, font, wide);
    let widest = (0..b.len()).map(|i| long(text[b[i]..b.get(i + 1).copied().unwrap_or(text.len())].trim_end(), font)).fold(0.0, f64::max);
    (widest.ceil() as i32, tall * b.len() as i32)
}

pub fn write(text: &str, font: Font, wrap: Option<(i32, i32)>) -> Option<Mask> {
    let (w, h) = wrap.unwrap_or_else(|| measure(text, font, None));
    let (w, h) = (w.clamp(1, 6000) + 2, h.clamp(1, 2000));
    let mut ink = vec![0u8; (w * h) as usize];
    let (_, tall, stand) = face(font);
    let starts = if wrap.is_some() { breaks(text, font, w - 2) } else { vec![0] };
    let fit = ((h + tall / 4) / tall).max(1) as usize;
    unsafe {
        let gray = Cf::own(CGColorSpaceCreateDeviceGray())?;
        let c = Cf::own(CGBitmapContextCreate(ink.as_mut_ptr() as *mut c_void, w as usize, h as usize, 8, w as usize, gray.raw(), 0))?;
        CGContextSetGrayFillColor(c.raw(), 1.0, 1.0);
        for (n, from) in starts.iter().enumerate().take(fit) {
            let mut l = text[*from..starts.get(n + 1).copied().unwrap_or(text.len())].trim_end_matches(['\n', '\r']).to_string();
            if n + 1 == fit && starts.len() > fit {
                while !l.is_empty() && long(&format!("{l}…"), font) > (w - 2) as f64 {
                    l.pop();
                }
                l.push('…');
            }
            if let Some(l) = set(&l, font).filter(|_| !l.is_empty()) {
                CGContextSetTextPosition(c.raw(), 0.0, (h - n as i32 * tall - stand) as f64);
                CTLineDraw(l.raw(), c.raw());
            }
        }
    }
    Some(Mask { w, h, ink })
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGDataProviderCreateWithCFData(d: Ref) -> Ref;
    #[allow(clippy::too_many_arguments)]
    fn CGImageCreate(w: usize, h: usize, bits: usize, each: usize, row: usize, space: Ref, info: u32, from: Ref, decode: Ref, smooth: bool, intent: i32) -> Ref;
    fn CGImageGetWidth(i: Ref) -> usize;
    fn CGImageGetHeight(i: Ref) -> usize;
    fn CGContextDrawImage(c: Ref, r: CGRect, i: Ref);
    static kCGColorSpaceSRGB: Ref;
}

/// Alpha first, multiplied into the colours, as a little-endian number: 0xAARRGGBB.
const BGRA: u32 = 2 | 2 << 12;

/// A painted picture as one that the system can show.
pub fn image(px: &[u32], w: i32, h: i32) -> Option<Cf> {
    unsafe {
        let data = Cf::data(std::slice::from_raw_parts(px.as_ptr() as *const u8, px.len() * 4))?;
        let from = Cf::own(CGDataProviderCreateWithCFData(data.raw()))?;
        let space = Cf::own(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
        Cf::own(CGImageCreate(w as usize, h as usize, 8, 32, w as usize * 4, space.raw(), BGRA, from.raw(), std::ptr::null(), false, 0))
    }
}

/// The pixels of a picture that came from the system: its size, and blue, green, red and alpha of each.
pub fn pixels_of(i: &Cf) -> Option<(i32, i32, Vec<u8>)> {
    unsafe {
        let (w, h) = (CGImageGetWidth(i.raw()), CGImageGetHeight(i.raw()));
        let mut px = vec![0u8; w * h * 4];
        let space = Cf::own(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
        let c = Cf::own(CGBitmapContextCreate(px.as_mut_ptr() as *mut c_void, w, h, 8, w * 4, space.raw(), BGRA))?;
        CGContextDrawImage(c.raw(), CGRect { at: CGPoint::default(), size: super::cf::CGSize { w: w as f64, h: h as f64 } }, i.raw());
        drop(c);
        Some((w as i32, h as i32, px))
    }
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
        assert_eq!(breaks("a\n", f, 200), [0, 2]);
        assert!(breaks(&"w".repeat(60), f, 200).len() > 2);
        assert!(breaks(&"ਪੰਜਾਬ 🐈 ".repeat(20), f, 200).len() > 2);
        assert_eq!(measure(t, f, Some(200)).1, face(f).1 * b.len() as i32);
    }

    #[test]
    fn letters_are_the_right_way_up() {
        let m = write("L", Font(40), None).unwrap();
        let row = |y: i32| (0..m.w).filter(|x| m.ink[(y * m.w + x) as usize] > 128).count();
        let inked: Vec<i32> = (0..m.h).filter(|y| row(*y) > 0).collect();
        assert!(row(*inked.last().unwrap() - 1) > row(inked[2]) * 2, "the foot of an L is at the bottom");
    }

    #[test]
    fn pictures_come_back_as_they_were() {
        let px = [0xffff_0000u32, 0xff00_ff00, 0xff00_00ff, 0xff10_2030];
        let (w, h, b) = pixels_of(&image(&px, 2, 2).unwrap()).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(b, px.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>());
    }
}
