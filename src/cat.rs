//! The cat at its keyboard: pixel art in layers, so that eyes, ears, paws and keys can move.
use crate::draw::Rgb;

pub const W: usize = 54;
pub const H: usize = 39;
/// One letter for each pixel, `.` for none.
pub type Grid = [[u8; W]; H];

static BODY: &str = include_str!("cat_body.txt");
static KEYS: &str = include_str!("cat_keys.txt");
const PAW: [&str; 5] = [".rrrrr.", "rOOOOOr", "oOOOOOo", "oOrOrOo", ".ooooo."];
/// What it films with, held before its right eye. The `R` is lit while the red light is on.
const CAMERA: [&str; 9] = [
    "....oooooo....",
    "oooocccccooooo",
    "occcooooocRRco",
    "occokkkkkoRRco",
    "occokxkkkoccco",
    "occokkkkkoccco",
    "occokkkkkoccco",
    "ottooooootttto",
    "oooooooooooooo",
];
const LIGHT: [&str; 7] = ["..ooo..", ".oRRRo.", "oRxRRRo", "oRRRRRo", "oRRRRRo", ".oRRRo.", "..ooo.."];
/// Where the paws rest.
const PAWS: [(i32, i32); 2] = [(11, 22), (29, 22)];
/// The top left corner of both lenses, 7 wide and 5 high.
const LENSES: [i32; 2] = [12, 26];
const LENS_Y: i32 = 14;

pub fn color(c: u8) -> Rgb {
    let c: [u8; 3] = match c {
        b'o' => [74, 28, 51],
        b'r' => [178, 64, 58],
        b'd' => [184, 66, 58],
        b'k' => [30, 26, 36],
        b'c' => [252, 222, 180],
        b't' => [226, 180, 148],
        b'm' => [132, 84, 98],
        b'w' => [255, 240, 208],
        b'x' => [255, 255, 255],
        b'R' => [255, 38, 48],
        _ => [254, 126, 86],
    };
    c.map(|v| v as f32 / 255.0)
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mood {
    #[default]
    Rest,
    Listen,
    Work,
    Ask,
    Done,
}

/// What the cat knows. Times are in seconds.
#[derive(Clone, Copy, Default)]
pub struct Life {
    pub mood: Mood,
    /// Since the mood began.
    pub t: f32,
    /// Since the bar opened.
    pub age: f32,
    /// Since something last happened.
    pub still: f32,
    /// How often the user pressed a key, and how long ago the last time was.
    pub strokes: u32,
    pub struck: f32,
    pub level: f32,
    /// Where the mouse is, -1 to 1.
    pub look: [f32; 2],
    /// Windows is set to show no animations.
    pub calm: bool,
    /// The screen is being recorded.
    pub film: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Eyes {
    /// Corner and size of the pupils within a lens.
    Open(i32, i32, i32, i32),
    Shut,
    Happy,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Pose {
    /// How far the cat is still down behind its keyboard.
    down: i32,
    head: i32,
    ears: [i32; 2],
    eyes: Eyes,
    paws: [(i32, i32); 2],
    /// Where light runs over the glasses.
    glint: Option<i32>,
    glasses: i32,
    smile: bool,
    question: bool,
    sleep: Option<i32>,
    /// It films, and whether the red light is on.
    film: Option<bool>,
}

/// Seconds of rest between two small acts.
const EVERY: f32 = 6.0;
const ASLEEP: f32 = 45.0;

/// Eyes that go all the way round, `u` from 0 to 1.
fn roll(u: f32) -> Eyes {
    let a = std::f32::consts::TAU * u - std::f32::consts::PI;
    Eyes::Open((2.5 + 2.7 * a.cos()).round().clamp(0.0, 5.0) as i32, (1.0 + 1.2 * a.sin()).round().clamp(0.0, 2.0) as i32, 2, 3)
}

/// Paws that take turns on the keys.
fn type_away(beat: i32) -> [(i32, i32); 2] {
    let along = |n: i32| [0, 3, -2, 2, -3, 1, 4, -1][n.rem_euclid(8) as usize];
    let (l, r) = ((beat + 1) / 2, beat / 2);
    let y = |down: bool| if down { 3 } else { -1 };
    [(along(l), y(beat % 2 == 0)), (along(r * 3 + 1), y(beat % 2 != 0))]
}

/// Whether it does something worth more pictures a second.
pub fn acts(l: &Life) -> bool {
    !l.calm && (l.struck < 0.3 || (l.mood == Mood::Done && l.t < 1.8) || l.mood == Mood::Ask || (l.age > EVERY && l.age % EVERY < 1.5 && l.still < ASLEEP))
}

fn pose(l: &Life) -> Pose {
    let look = Eyes::Open((2.5 + 2.5 * l.look[0]).round() as i32, (0.5 + 0.8 * l.look[1]).round().clamp(0.0, 1.0) as i32, 2, 4);
    let mut p = Pose { down: 0, head: 0, ears: [0; 2], eyes: look, paws: [(0, 0); 2], glint: None, glasses: 0, smile: false, question: l.mood == Mood::Ask, sleep: None, film: None };
    if l.calm {
        match l.mood {
            Mood::Listen => (p.ears, p.eyes) = ([1; 2], Eyes::Open(2, 0, 3, 5)),
            Mood::Done => (p.eyes, p.smile) = (Eyes::Happy, true),
            _ => {}
        }
        return p;
    }
    let rise = (l.age / 0.38).min(1.0);
    p.down = ((1.0 - rise).powi(2) * 26.0).round() as i32;
    if (l.age + 1.5) % 4.3 < 0.14 {
        p.eyes = Eyes::Shut;
    }
    match l.mood {
        Mood::Rest => {
            let (n, u) = ((l.age / EVERY) as i32, l.age % EVERY);
            if l.still > ASLEEP {
                p.eyes = Eyes::Shut;
                p.head = (l.age * 0.5) as i32 % 2;
                p.sleep = Some((l.age * 1.4) as i32 % 4);
            } else if l.struck < 0.13 {
                // It types along with the user.
                p.paws[l.strokes as usize % 2] = ([-1, 2, 0, 3][l.strokes as usize / 2 % 4], 3);
                p.eyes = Eyes::Open(if l.strokes % 2 == 0 { 1 } else { 4 }, 1, 2, 4);
            } else if n > 0 && l.struck > 1.5 {
                match n % 4 {
                    1 if u < 1.1 => p.eyes = roll(u / 1.1),
                    2 if u < 1.3 => (p.paws, p.eyes) = (type_away((u * 11.0) as i32), Eyes::Open(1 + (u * 3.0) as i32, 1, 2, 4)),
                    3 if u < 0.6 => p.ears[n as usize / 4 % 2] = -((u * 9.0) as i32 % 2),
                    0 if u < 1.0 => {
                        // Pushes its glasses up.
                        p.paws[1] = (-7, if u < 0.12 || u > 0.88 { -3 } else { -5 });
                        p.glasses = if (0.2..0.7).contains(&u) { -1 } else { 0 };
                        p.glint = (u > 0.35).then_some(((u - 0.35) * 22.0) as i32);
                    }
                    _ => {}
                }
            }
        }
        Mood::Listen => {
            p.ears = [1; 2];
            let big = l.level > 0.3;
            if p.eyes != Eyes::Shut {
                p.eyes = Eyes::Open(2, if big { 0 } else { 1 }, 3, if big { 5 } else { 4 });
            }
            p.head = -(big as i32);
        }
        Mood::Work => {
            let u = l.t % 6.0;
            if u > 4.6 {
                // This one is taking a while.
                p.eyes = roll((u - 4.6) / 1.4);
            } else {
                let beat = (l.t * 11.0) as i32;
                p.paws = type_away(beat);
                p.head = (beat / 2) % 2;
                if p.eyes != Eyes::Shut {
                    p.eyes = Eyes::Open((l.t * 5.0) as i32 % 6, 1, 2, 4);
                }
                p.glint = (u > 2.0 && u < 2.7).then_some(((u - 2.0) * 22.0) as i32);
            }
        }
        Mood::Ask => {
            p.ears = [1; 2];
            p.paws[1] = (5 + (l.t * 4.0) as i32 % 2 * 2, -7);
            if p.eyes != Eyes::Shut {
                p.eyes = Eyes::Open(4, 1, 2, 4);
            }
        }
        Mood::Done => {
            p.smile = true;
            if l.t < 1.8 {
                p.eyes = Eyes::Happy;
                if l.t < 0.9 && (l.t * 6.6) as i32 % 2 == 0 {
                    p.head = -1;
                    p.paws = [(-1, -4), (1, -4)];
                }
            }
        }
    }
    p
}

struct Art(Grid);

impl Art {
    fn dot(&mut self, x: i32, y: i32, c: u8) {
        if c != b'.' && (0..W as i32).contains(&x) && (0..H as i32).contains(&y) {
            self.0[y as usize][x as usize] = c;
        }
    }

    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u8) {
        for (x, y) in (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))) {
            self.dot(x, y, c);
        }
    }

    fn stamp<'a>(&mut self, rows: impl Iterator<Item = &'a str>, x: i32, y: i32) {
        for (dy, r) in rows.enumerate() {
            for (dx, c) in r.bytes().enumerate() {
                self.dot(x + dx as i32, y + dy as i32, c);
            }
        }
    }
}

/// The cat as it looks at this moment.
pub fn picture(l: &Life) -> Grid {
    let mut p = pose(l);
    if l.film {
        // Awake, with one paw on the camera.
        if p.sleep.take().is_some() {
            (p.head, p.eyes) = (0, Eyes::Open(2, 1, 2, 4));
        }
        p.film = Some(l.calm || l.age % 1.2 < 0.75);
        p.paws[1] = (0, -3 + p.head);
        (p.glasses, p.glint) = (0, None);
    }
    draw(&p)
}

fn draw(p: &Pose) -> Grid {
    let mut a = Art([[b'.'; W]; H]);
    // The ears first: raised they leave a gap that the head fills.
    let y = p.down + p.head;
    // Fur behind the head, so that no gap opens when it moves.
    for (row, r) in BODY.lines().enumerate().skip(13).take(12) {
        for (x, c) in r.bytes().enumerate().filter(|(_, c)| matches!(c, b'O' | b'd')) {
            a.dot(x as i32, row as i32 + p.down, c);
        }
    }
    for (row, r) in BODY.lines().enumerate() {
        for (x, c) in r.bytes().enumerate() {
            // The back stays where it is when the head moves.
            let still = row > 24 || x > if row < 17 { 38 } else { 43 };
            let y = row as i32 + if still { p.down } else { y };
            if row < 7 {
                a.dot(x as i32, y - p.ears[(x > 24) as usize], c);
            }
            if row > 5 {
                a.dot(x as i32, y, c);
            }
        }
    }
    let g = y + p.glasses;
    for x in LENSES {
        a.fill(x, LENS_Y + g, 7, 5, b'w');
        match p.eyes {
            Eyes::Open(dx, dy, w, h) => a.fill(x + dx, LENS_Y + dy + g, w, h, b'k'),
            Eyes::Shut => {
                a.fill(x, LENS_Y + g, 7, 5, b'O');
                a.fill(x + 1, LENS_Y + 3 + g, 5, 1, b'o');
            }
            Eyes::Happy => {
                a.fill(x, LENS_Y + g, 7, 5, b'O');
                for (dx, dy) in [(1, 3), (2, 2), (3, 1), (4, 2), (5, 3)] {
                    a.dot(x + dx, LENS_Y + dy + g, b'o');
                    a.dot(x + dx, LENS_Y + dy - 1 + g, b'o');
                }
            }
        }
        if let Some(at) = p.glint {
            for d in 0..5 {
                for w in 0..2 {
                    if (0..7).contains(&(at - d + w)) {
                        a.dot(x + at - d + w, LENS_Y + d + g, b'x');
                    }
                }
            }
        }
        // The frame.
        a.fill(x - 1, LENS_Y - 2 + g, 9, 2, b'o');
        a.fill(x, LENS_Y + 5 + g, 7, 1, b'o');
        a.fill(x - 1, LENS_Y + g, 1, 5, b'o');
        a.fill(x + 7, LENS_Y + g, 1, 5, b'o');
        a.dot(x, LENS_Y + 4 + g, b'o');
        a.dot(x + 6, LENS_Y + 4 + g, b'o');
    }
    a.fill(19, LENS_Y - 1 + g, 7, 1, b'o');
    a.fill(9, LENS_Y - 2 + g, 2, 2, b'o');
    a.fill(34, LENS_Y - 1 + g, 2, 1, b'o');
    // Nose and mouth.
    a.fill(21, 18 + y, 3, 1, b'k');
    a.dot(22, 19 + y, b'k');
    if p.smile {
        a.stamp(["k..k..k", ".kk.kk."].into_iter(), 19, 20 + y);
    } else {
        a.stamp(["..k..", "kk.kk"].into_iter(), 20, 19 + y);
    }

    if let Some(on) = p.film {
        let lit = |r: &&str| if on { r.to_string() } else { r.replace('R', "m") };
        let camera: Vec<String> = CAMERA.iter().map(lit).collect();
        a.stamp(camera.iter().map(|r| r.as_str()), 25, 11 + y);
        if on {
            a.stamp(LIGHT.into_iter(), 47, 0);
        }
    }
    a.stamp(KEYS.lines(), 0, 0);
    for (i, (dx, dy)) in p.paws.into_iter().enumerate() {
        let (x, y) = (PAWS[i].0 + dx, PAWS[i].1 + dy + p.down.min(4));
        if dy > 0 {
            // The keys next to the paw go down with it.
            for (x, y) in (27..33).flat_map(|y| (x - 1..x + 8).map(move |x| (x, y))) {
                if a.0[y as usize][x.clamp(0, W as i32 - 1) as usize] == b'w' {
                    a.dot(x, y, b'm');
                }
            }
        }
        if p.down < 6 {
            a.stamp(PAW.into_iter(), x, y);
        }
    }
    if p.question {
        a.stamp([".ww.", "w..w", "...w", "..w.", "....", "..w."].into_iter(), 42, 1);
    }
    if let Some(n) = p.sleep {
        if n > 0 { a.stamp(["www", ".w.", "www"].into_iter(), 39, 4); }
        if n > 1 { a.stamp(["wwww", "..w.", ".w..", "wwww"].into_iter(), 44, 1); }
    }
    a.0
}

/// Only the head, for the icon.
#[cfg(debug_assertions)]
pub fn head() -> Grid {
    let l = Life { age: 9.0, still: 0.0, struck: 9.0, look: [0.6, 0.0], calm: true, ..Default::default() };
    let mut g = draw(&Pose { paws: [(0, 90); 2], ..pose(&l) });
    for (y, r) in g.iter_mut().enumerate() {
        for (x, c) in r.iter_mut().enumerate() {
            let cut = match y { 0..=20 => 0, 21 => 1, 22 => 2, _ => 4 };
            let (l, e) = (9 + cut, 36 - cut);
            if y > 23 || x < l || x > e {
                *c = b'.';
            } else if y == 23 || (y > 12 && x == l) || (y >= 8 && x == e) || (y > 20 && (x < l + 2 || x > e - 2)) {
                *c = b'o';
            }
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_has_the_right_size() {
        for art in [BODY, KEYS] {
            assert!(art.lines().count() == H && art.lines().all(|r| r.len() == W));
        }
    }

    #[test]
    fn films_awake_and_blinks() {
        let at = |age: f32, film: bool| picture(&Life { age, still: 99.0, struck: 9.0, film, ..Default::default() });
        let red = |g: Grid| g.iter().flatten().filter(|c| **c == b'R').count();
        assert!(red(at(12.1, true)) > 15 && red(at(12.9, true)) == 0 && red(at(12.1, false)) == 0);
        assert!(CAMERA.iter().all(|r| r.len() == 14) && LIGHT.iter().all(|r| r.len() == 7));
    }

    #[test]
    fn no_gaps_when_the_head_moves() {
        for n in 0..400 {
            for mood in [Mood::Work, Mood::Listen, Mood::Done] {
                let g = picture(&Life { mood, t: n as f32 * 0.05, age: 20.0, level: 0.5, struck: 9.0, ..Default::default() });
                for r in &g[14..25] {
                    let all: Vec<usize> = (0..W).filter(|x| r[*x] != b'.').collect();
                    assert_eq!(all.last().unwrap() - all[0] + 1, all.len(), "{mood:?} {n}");
                }
            }
        }
    }

    #[test]
    fn moods_look_different_and_never_leave_the_picture() {
        let at = |mood, t: f32| picture(&Life { mood, t, age: 20.0 + t, struck: 9.0, level: 0.5, ..Default::default() });
        let all = [Mood::Rest, Mood::Listen, Mood::Work, Mood::Ask, Mood::Done];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(at(*a, 0.2) != at(*b, 0.2), "{a:?} {b:?}");
            }
            for n in 0..3000 {
                at(*a, n as f32 * 0.05);
            }
        }
        // It types while it works, and stays still where animations are off.
        assert!(at(Mood::Work, 1.0) != at(Mood::Work, 1.1));
        let calm = |t| picture(&Life { mood: Mood::Work, t, age: t, calm: true, ..Default::default() });
        assert!(calm(1.0) == calm(1.1));
    }
}
