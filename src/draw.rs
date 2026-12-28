//! Paints the bar pixel by pixel, with real transparency: body, shadow, text, waveform and the cat.
use crate::os::Surface;
pub use crate::os::{measure, write};

pub type Rgb = [f32; 3];
pub const WHITE: Rgb = [0.98, 0.95, 0.90];
pub const DIM: Rgb = [0.56, 0.67, 0.70];
pub const INK: Rgb = [0.16, 0.08, 0.04];
/// The cat's fur, and the one colour that asks for attention.
pub const GINGER: Rgb = [1.0, 0.53, 0.37];

/// Where in a text there is ink, 0 to 255.
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub ink: Vec<u8>,
}

/// A picture in memory, each pixel as 0xAARRGGBB with the colours already multiplied by the alpha.
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub surface: Surface,
    shape: ([f32; 4], Vec<Dot>),
}

/// How far a point is outside (or, below zero, inside) a rounded box.
fn distance(x: f32, y: f32, b: [f32; 4], r: f32) -> f32 {
    let qx = (x - (b[0] + b[2]) / 2.0).abs() - (b[2] - b[0]) / 2.0 + r;
    let qy = (y - (b[1] + b[3]) / 2.0).abs() - (b[3] - b[1]) / 2.0 + r;
    (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt() + qx.max(qy).min(0.0) - r
}

/// A pixel of the bar: how it looks at rest, and how much of the accent it can take.
struct Dot {
    plain: u32,
    light: f32,
}

fn shape(w: i32, h: i32, b: [f32; 4], r: f32, s: f32) -> Vec<Dot> {
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let fy = y as f32 + 0.5;
        let down = ((fy - b[1]) / (b[3] - b[1])).clamp(0.0, 1.0);
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let d = distance(fx, fy, b, r);
            let inside = (0.5 - d).clamp(0.0, 1.0);
            // A close shadow and a wide one, with nothing left at the edge of the picture.
            let edge = (1.0 - d.max(0.0) / (38.0 * s)).clamp(0.0, 1.0);
            let far = |dy: f32, size: f32| (-distance(fx, fy - dy * s, b, r).max(0.0) / (size * s)).exp();
            let shadow = (0.26 * far(2.0, 3.0) + 0.30 * far(9.0, 12.0)) * edge;
            let line = (1.0 - (d + 0.8 * s).abs() / (1.0 * s)).clamp(0.0, 1.0);
            let rim = [0.21 - 0.07 * down, 0.33 - 0.10 * down, 0.37 - 0.11 * down];
            let base = [0.071 - 0.012 * down, 0.145 - 0.026 * down, 0.176 - 0.030 * down];
            let body: Rgb = std::array::from_fn(|i| base[i] + (rim[i] - base[i]) * line);
            let solid = 0.985 * inside;
            let a = solid + shadow * (1.0 - solid);
            let q = |v: f32| (v * 255.0 + 0.5) as u32;
            out.push(Dot { plain: q(a) << 24 | q(body[0] * solid) << 16 | q(body[1] * solid) << 8 | q(body[2] * solid), light: line * inside });
        }
    }
    out
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Canvas> {
        Some(Canvas { w, h, surface: Surface::new(w, h)?, shape: ([0.0; 4], vec![]) })
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        self.surface.pixels()
    }

    pub fn clear(&mut self) {
        self.pixels().fill(0);
    }

    /// Lays a colour over a pixel.
    fn over(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.002 {
            return;
        }
        let i = (y * self.w + x) as usize;
        let p = &mut self.pixels()[i];
        let a = a.min(1.0);
        let ch = |shift: u32, v: f32| ((*p >> shift & 255) as f32 * (1.0 - a) + v * a * 255.0 + 0.5) as u32;
        *p = ch(24, 1.0) << 24 | ch(16, c[0]) << 16 | ch(8, c[1]) << 8 | ch(0, c[2]);
    }

    /// The bar with its shadow. `s` is the display scale, `glow` how much its rim takes the accent, 0 to 1.
    pub fn body(&mut self, b: [f32; 4], r: f32, s: f32, glow: f32) {
        // What does not change with the light is worked out once for each size.
        if self.shape.0 != b {
            self.shape = (b, shape(self.w, self.h, b, r, s));
        }
        let shape = std::mem::take(&mut self.shape.1);
        for (p, d) in self.pixels().iter_mut().zip(&shape) {
            let l = d.light * glow.min(1.0);
            if l <= 0.0 {
                *p = d.plain;
                continue;
            }
            let ch = |shift: u32, v: f32| ((d.plain >> shift & 255) as f32 * (1.0 - l) + v * l * 255.0 + 0.5) as u32;
            *p = ch(24, 1.0) << 24 | ch(16, GINGER[0]) << 16 | ch(8, GINGER[1]) << 8 | ch(0, GINGER[2]);
        }
        self.shape.1 = shape;
    }

    /// Pixel art, each of its pixels `cell` wide.
    pub fn art(&mut self, g: &crate::cat::Grid, x: i32, y: i32, cell: i32) {
        for (row, r) in g.iter().enumerate() {
            for (col, c) in r.iter().enumerate().filter(|(_, c)| **c != b'.') {
                let rgb = crate::cat::color(*c);
                for (px, py) in (0..cell).flat_map(|b| (0..cell).map(move |a| (a, b))) {
                    self.over(x + col as i32 * cell + px, y + row as i32 * cell + py, rgb, 1.0);
                }
            }
        }
    }

    /// The picture as plain RGBA, to look at it without a screen.
    #[cfg(debug_assertions)]
    pub fn rgba(&mut self) -> Vec<u8> {
        self.pixels().iter().flat_map(|p| {
            let a = p >> 24;
            let un = |v: u32| if a == 0 { 0 } else { ((v & 255) * 255 / a).min(255) as u8 };
            [un(p >> 16), un(p >> 8), un(*p), a as u8]
        }).collect()
    }

    /// A box with round corners, in colours that may change from left to right (0 to 1).
    pub fn pill(&mut self, b: [f32; 4], r: f32, alpha: f32, color: impl Fn(f32) -> Rgb) {
        for y in b[1] as i32 - 1..=b[3] as i32 + 1 {
            for x in b[0] as i32 - 1..=b[2] as i32 + 1 {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let a = (0.5 - distance(fx, fy, b, r)).clamp(0.0, 1.0);
                self.over(x, y, color(((fx - b[0]) / (b[2] - b[0])).clamp(0.0, 1.0)), a * alpha);
            }
        }
    }

    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], thick: f32, c: Rgb, alpha: f32) {
        let (x0, x1, y0, y1) = (a[0].min(b[0]) - thick, a[0].max(b[0]) + thick, a[1].min(b[1]) - thick, a[1].max(b[1]) + thick);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        for y in y0 as i32..=y1 as i32 {
            for x in x0 as i32..=x1 as i32 {
                let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
                let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(0.001)).clamp(0.0, 1.0);
                let d = (px - t * dx).hypot(py - t * dy) - thick / 2.0;
                self.over(x, y, c, (0.5 - d).clamp(0.0, 1.0) * alpha);
            }
        }
    }

    pub fn mic(&mut self, x: f32, y: f32, s: f32, c: Rgb, alpha: f32) {
        self.pill([x - 3.2 * s, y - 8.5 * s, x + 3.2 * s, y + 2.0 * s], 3.2 * s, alpha, |_| c);
        let (r, cy) = (6.2 * s, y - 1.2 * s);
        for py in cy as i32..=(cy + r + 2.0 * s) as i32 {
            for px in (x - r - 2.0 * s) as i32..=(x + r + 2.0 * s) as i32 {
                let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - cy);
                let d = (dx.hypot(dy) - r).abs() - 0.8 * s;
                self.over(px, py, c, (0.5 - d).clamp(0.0, 1.0) * (dy + 0.5).clamp(0.0, 1.0) * alpha);
            }
        }
        self.line([x, y + 5.2 * s], [x, y + 8.2 * s], 1.6 * s, c, alpha);
    }

    /// Text in colours that depend on the place, `from` and `to` being where it may show.
    pub fn text(&mut self, m: &Mask, x: i32, y: i32, from: i32, to: i32, alpha: f32, color: impl Fn(f32) -> Rgb) {
        for row in 0..m.h {
            for col in (from - x).max(0)..(to - x).min(m.w) {
                let ink = m.ink[(row * m.w + col) as usize];
                if ink > 0 {
                    self.over(x + col, y + row, color((x + col) as f32), ink as f32 / 255.0 * alpha);
                }
            }
        }
    }
}

