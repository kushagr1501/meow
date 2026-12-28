//! The C side of macOS: Core Foundation objects that free themselves, and the few functions Meow calls.
use super::{Point, Rect};
use std::ffi::{c_char, c_void};

pub type Ref = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct CGSize {
    pub w: f64,
    pub h: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct CGRect {
    pub at: CGPoint,
    pub size: CGSize,
}

unsafe impl objc2::Encode for CGPoint {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl objc2::Encode for CGSize {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl objc2::Encode for CGRect {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
}

impl CGRect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect { at: CGPoint { x, y }, size: CGSize { w, h } }
    }

    pub fn rect(&self) -> Rect {
        let (left, top) = (self.at.x.round() as i32, self.at.y.round() as i32);
        Rect { left, top, right: left + self.size.w.round() as i32, bottom: top + self.size.h.round() as i32 }
    }
}

impl From<Point> for CGPoint {
    fn from(p: Point) -> CGPoint {
        CGPoint { x: p.x as f64, y: p.y as f64 }
    }
}

const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(o: Ref);
    fn CFRetain(o: Ref) -> Ref;
    fn CFGetTypeID(o: Ref) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFStringCreateWithBytes(a: Ref, bytes: *const u8, n: isize, encoding: u32, external: u8) -> Ref;
    fn CFStringGetLength(s: Ref) -> isize;
    fn CFStringGetCString(s: Ref, to: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFNumberGetValue(n: Ref, kind: isize, to: *mut c_void) -> u8;
    fn CFBooleanGetValue(b: Ref) -> u8;
    fn CFArrayCreate(a: Ref, items: *const Ref, n: isize, calls: Ref) -> Ref;
    fn CFArrayGetCount(a: Ref) -> isize;
    fn CFArrayGetValueAtIndex(a: Ref, i: isize) -> Ref;
    fn CFDictionaryCreate(a: Ref, keys: *const Ref, values: *const Ref, n: isize, k: Ref, v: Ref) -> Ref;
    fn CFDictionaryGetValue(d: Ref, key: Ref) -> Ref;
    fn CFDataCreate(a: Ref, bytes: *const u8, n: isize) -> Ref;
    static kCFTypeArrayCallBacks: c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFBooleanTrue: Ref;
}

/// An object that Meow holds. It is let go when this ends.
pub struct Cf(Ref);

// What Meow keeps across threads does not change once it is made.
unsafe impl Send for Cf {}
unsafe impl Sync for Cf {}

impl Drop for Cf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

impl Clone for Cf {
    fn clone(&self) -> Cf {
        Cf(unsafe { CFRetain(self.0) })
    }
}

impl Cf {
    /// Takes over an object that came from a function with Create or Copy in its name.
    pub fn own(o: Ref) -> Option<Cf> {
        // Made only if it is there: letting go of nothing ends the program.
        (!o.is_null()).then(|| Cf(o))
    }

    /// Holds on to an object that belongs to someone else.
    pub fn hold(o: Ref) -> Option<Cf> {
        (!o.is_null()).then(|| Cf(unsafe { CFRetain(o) }))
    }

    pub fn raw(&self) -> Ref {
        self.0
    }

    pub fn string(s: &str) -> Cf {
        Cf::own(unsafe { CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, UTF8, 0) }).expect("a text")
    }

    pub fn yes() -> Cf {
        Cf::hold(unsafe { kCFBooleanTrue }).expect("yes")
    }

    pub fn array(items: &[Cf]) -> Cf {
        let raw: Vec<Ref> = items.iter().map(Cf::raw).collect();
        Cf::own(unsafe { CFArrayCreate(std::ptr::null(), raw.as_ptr(), raw.len() as isize, &raw const kCFTypeArrayCallBacks) }).expect("a list")
    }

    pub fn dict(items: &[(Ref, Cf)]) -> Cf {
        let (keys, values): (Vec<Ref>, Vec<Ref>) = items.iter().map(|(k, v)| (*k, v.raw())).unzip();
        Cf::own(unsafe { CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), keys.len() as isize, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks) }).expect("a table")
    }

    pub fn data(b: &[u8]) -> Option<Cf> {
        Cf::own(unsafe { CFDataCreate(std::ptr::null(), b.as_ptr(), b.len() as isize) })
    }

    pub fn get(&self, key: &str) -> Option<Cf> {
        Cf::hold(unsafe { CFDictionaryGetValue(self.0, Cf::string(key).raw()) })
    }

    fn is(&self, kind: unsafe extern "C" fn() -> usize) -> bool {
        unsafe { CFGetTypeID(self.0) == kind() }
    }

    pub fn is_type(&self, id: usize) -> bool {
        unsafe { CFGetTypeID(self.0) == id }
    }

    pub fn text(&self) -> Option<String> {
        if !self.is(CFStringGetTypeID) {
            return None;
        }
        unsafe {
            let mut b = vec![0u8; CFStringGetLength(self.0) as usize * 4 + 1];
            if CFStringGetCString(self.0, b.as_mut_ptr() as *mut c_char, b.len() as isize, UTF8) == 0 {
                return None;
            }
            let end = b.iter().position(|c| *c == 0).unwrap_or(0);
            Some(String::from_utf8_lossy(&b[..end]).to_string())
        }
    }

    pub fn number(&self) -> Option<f64> {
        if self.is(CFBooleanGetTypeID) {
            return Some(unsafe { CFBooleanGetValue(self.0) } as f64);
        }
        let mut v = 0f64;
        (self.is(CFNumberGetTypeID) && unsafe { CFNumberGetValue(self.0, 13, &mut v as *mut f64 as *mut c_void) } != 0).then_some(v)
    }

    pub fn items(&self) -> Vec<Cf> {
        if !self.is(CFArrayGetTypeID) {
            return vec![];
        }
        unsafe { (0..CFArrayGetCount(self.0)).filter_map(|i| Cf::hold(CFArrayGetValueAtIndex(self.0, i))).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_not_an_object() {
        assert!(Cf::own(std::ptr::null()).is_none() && Cf::hold(std::ptr::null()).is_none());
        assert_eq!(Cf::string("Meow").text().as_deref(), Some("Meow"));
    }
}
