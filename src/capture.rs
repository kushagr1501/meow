//! Screenshots and screen recordings for the user, saved in Pictures and Videos.
use crate::os::{self, Rect, Ui, Win};
use crate::screen;
use crate::state::lock;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What was saved last, so that "open it" finds it.
pub static LAST: Mutex<Option<(PathBuf, Instant)>> = Mutex::new(None);

fn new_file(videos: bool, sub: &str, name: &str, ending: &str) -> Result<PathBuf, String> {
    let dir = os::user_folder(videos)?.join(sub);
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    let [y, m, d, h, min, s] = os::now();
    Ok(dir.join(format!("{name} {y:04}-{m:02}-{d:02} {h:02}.{min:02}.{s:02}.{ending}")))
}

fn write_png(file: &std::path::Path, w: i32, h: i32, px: &[u8]) -> Result<(), String> {
    // The screen gives blue first. A PNG wants red first.
    let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let out = std::fs::File::create(file).map_err(|e| e.to_string())?;
    let mut png = png::Encoder::new(std::io::BufWriter::new(out), w as u32, h as u32);
    png.set_color(png::ColorType::Rgb);
    png.set_compression(png::Compression::Fast);
    png.write_header().and_then(|mut p| p.write_image_data(&rgb)).map_err(|e| e.to_string())
}

/// Saves the first `count` pictures of the page in front, as they are on the screen. Scrolls on if it needs more.
pub fn save_images(ui: &Ui, count: usize, scroll: &dyn Fn()) -> Result<String, String> {
    let count = count.clamp(1, 30);
    let first = new_file(false, "Meow Images", "Images", "x")?;
    let dir = first.with_extension(""); // A folder of its own each time.
    let (mut seen, mut saved) = (std::collections::HashSet::new(), 0);
    let hidden = os::bar_shows();
    let hide = |yes: bool| {
        if hidden {
            os::show_bar(!yes);
        }
    };
    hide(true);
    std::thread::sleep(Duration::from_millis(80));
    let out = (|| {
        for round in 0..8 {
            if round > 0 {
                scroll();
                std::thread::sleep(Duration::from_millis(1000)); // New pictures load.
            }
            for (_, r) in screen::pictures(ui)? {
                if crate::state::cancelled() {
                    return Err(crate::claude::STOPPED.to_string());
                }
                let px = os::pixels(r)?;
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                // The same picture after scrolling. The edge is left out, as it may be drawn a little differently.
                let mut hash = 0u64;
                for y in (h / 8..h * 7 / 8).step_by((h as usize / 12).max(1)) {
                    for x in (w / 8..w * 7 / 8).step_by((w as usize / 12).max(1)) {
                        let p = (y * w + x) as usize * 4;
                        hash = hash.wrapping_mul(1099511628211).wrapping_add((px[p] >> 5) as u64 * 64 + (px[p + 1] >> 5) as u64 * 8 + (px[p + 2] >> 5) as u64);
                    }
                }
                if !seen.insert((hash, w, h)) {
                    continue;
                }
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                saved += 1;
                write_png(&dir.join(format!("{saved:02}.png")), w, h, &px)?;
                if saved == count {
                    return Ok(());
                }
            }
        }
        Ok(())
    })();
    hide(false);
    out?;
    if saved == 0 {
        return Err("there are no pictures to save in the window in front".into());
    }
    *lock(&LAST) = Some((dir.join("01.png"), Instant::now()));
    Ok(format!("saved {saved} image{} in {}. Say \"open it\" to see {}", if saved == 1 { "" } else { "s" }, os::shown_folder("Pictures", "Meow Images"), if saved == 1 { "it" } else { "them" }))
}

/// Opens what was saved last in the user's own viewer. Without anything new, the newest of its kind.
/// Its folder is shown instead when that was asked for, or when several images were saved together.
/// Also gives the file, if it was opened itself.
pub fn show_saved(kind: &str, folder: bool) -> Result<(String, Option<PathBuf>), String> {
    let movie = kind == "recording";
    let known = lock(&LAST).clone().map(|l| l.0).filter(|p| p.exists() && match kind {
        "recording" => p.extension().is_some_and(|e| e == "mp4"),
        "screenshot" => p.parent().is_some_and(|d| d.ends_with("Screenshots")),
        _ => true,
    });
    let file = known.or_else(|| {
        let dir = if movie { new_file(true, "Meow", "x", "x") } else { new_file(false, "Screenshots", "x", "x") }.ok()?;
        std::fs::read_dir(dir.parent()?).ok()?.flatten().map(|f| f.path()).filter(|f| f.is_file())
            .max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
    }).ok_or(if movie { "there is no recording yet" } else { "there is no screenshot yet" })?;
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
    let several = file.file_name().is_some_and(|n| n == "01.png") && file.with_file_name("02.png").exists();
    if !folder && !several {
        if os::open_file(&file) {
            return Ok((format!("opened {name}"), Some(file)));
        }
    }
    os::show_in_folder(&file)?;
    Ok((format!("here is {name} in its folder"), None))
}

/// Saves the screen, or only the window in front, and copies it for pasting.
pub fn screenshot(window: bool) -> Result<String, String> {
    let front: Win = os::front();
    let whole = os::area_of(front).ok_or("the screen can't be read")?;
    let r = window.then(|| os::seen_place(front)).flatten().and_then(|f| both(f, whole)).unwrap_or(whole);
    let (w, h, px) = os::picture(r)?;
    let file = new_file(false, "Screenshots", "Meow", "png")?;
    write_png(&file, w, h, &px)?;
    *lock(&LAST) = Some((file.clone(), Instant::now()));
    let pasted = os::copy_picture(w, h, &px, &file);
    Ok(format!("saved the screenshot in {} as {}{}", os::shown_folder("Pictures", "Screenshots"), file.file_name().unwrap_or_default().to_string_lossy(), if pasted { ", and copied it for pasting" } else { "" }))
}

/// Where two areas lie over each other.
fn both(a: Rect, b: Rect) -> Option<Rect> {
    let r = Rect { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

struct Recording {
    child: Child,
    file: PathBuf,
    began: Instant,
}

static NOW: Mutex<Option<Recording>> = Mutex::new(None);

/// Seconds, while a recording runs.
pub fn recording() -> Option<u64> {
    match NOW.try_lock() {
        Ok(r) => r.as_ref().map(|r| r.began.elapsed().as_secs()),
        // It is just being started, which takes a second. The bar must not stand still for that.
        Err(std::sync::TryLockError::WouldBlock) => Some(0),
        Err(std::sync::TryLockError::Poisoned(r)) => r.into_inner().as_ref().map(|r| r.began.elapsed().as_secs()),
    }
}

/// Records the main screen until `stop`, or for this many seconds.
pub fn record(seconds: Option<u64>) -> Result<String, String> {
    let mut now = lock(&NOW);
    if now.is_some() {
        return Ok("a recording is already running".into());
    }
    let exe = os::ffmpeg().ok_or("screen recording needs ffmpeg, and it is not on this computer")?;
    let file = new_file(true, "Meow", "Recording", "mp4")?;
    let input = os::recorder_input()?;
    let start = |encoder: &[&str]| -> Result<Child, String> {
        let mut c = Command::new(&exe);
        c.args(["-hide_banner", "-loglevel", "error", "-y"]).args(&input)
            .args(encoder)
            .args(["-movflags", "+faststart"]);
        if let Some(s) = seconds {
            c.args(["-t", &s.clamp(1, 7200).to_string()]);
        }
        os::no_window(&mut c);
        let mut child = c.arg(&file)
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn().map_err(|e| format!("the recorder did not start: {e}"))?;
        os::feed(&mut child);
        // An encoder this computer lacks gives up at once.
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(900) {
            if let Ok(Some(s)) = child.try_wait() {
                if !s.success() {
                    return Err("the recorder stopped right away".into());
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(child)
    };
    let mut child = Err("the recorder did not start".to_string());
    for e in os::ENCODERS {
        child = start(e);
        if child.is_ok() {
            break;
        }
    }
    let child = child?;
    os::tie_to_us(&child);
    let began = Instant::now();
    *now = Some(Recording { child, file, began });
    drop(now);
    if let Some(s) = seconds {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(s.clamp(1, 7200) + 1));
            if lock(&NOW).as_ref().is_some_and(|r| r.began == began) {
                let _ = stop();
            }
        });
        return Ok(format!("recording the screen for {s} seconds, into {}", os::shown_folder("Videos", "Meow")));
    }
    Ok("recording the screen. Say or type \"stop recording\" to end it".into())
}

pub fn stop() -> Result<String, String> {
    let Some(mut r) = lock(&NOW).take() else { return Err("no recording is running".into()) };
    os::stop_feed();
    if let Some(mut i) = r.child.stdin.take() {
        let _ = i.write_all(b"q"); // It finishes the file properly.
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) {
        if let Ok(Some(_)) = r.child.try_wait() {
            let size = std::fs::metadata(&r.file).map_or(0, |m| m.len());
            if size < 1000 {
                return Err("the recording came out empty".into());
            }
            *lock(&LAST) = Some((r.file.clone(), Instant::now()));
            return Ok(format!("saved the recording in {} as {}", os::shown_folder("Videos", "Meow"), r.file.file_name().unwrap_or_default().to_string_lossy()));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let _ = r.child.kill();
    Err("the recording could not be finished properly".into())
}

#[derive(Debug, PartialEq)]
pub enum Order {
    Shot,
    Record,
    Stop,
}

/// Plain requests that need no thinking. Anything longer goes to Claude, who has the same steps.
pub fn order(task: &str) -> Option<Order> {
    let t: String = task.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let skip = ["please", "pls", "plz", "meow", "hey", "can", "could", "you", "a", "an", "the", "my", "me", "of", "now", "bro", "and", "just", "this", "whole", "full", "for"];
    let w: Vec<&str> = t.split_whitespace().filter(|w| !skip.contains(w)).collect();
    match w.join(" ").as_str() {
        "screenshot" | "take screenshot" | "take screen shot" | "screen shot" | "ss" | "take ss" | "screenshot screen" | "take screenshot screen" | "capture screen" | "take ss screen" => Some(Order::Shot),
        "record screen" | "screen record" | "start screen recording" | "start screen record" | "start recording" | "start recording screen" | "screen recording" | "take screen recording" | "do screen recording" | "record" | "start record" | "take screen record" | "do screen record" => Some(Order::Record),
        "stop recording" | "stop screen recording" | "stop recording screen" | "end recording" | "finish recording" | "stop record" | "stop screen record" => Some(Order::Stop),
        "stop" | "stop it" | "done" if recording().is_some() => Some(Order::Stop),
        _ => None,
    }
}

pub fn carry_out(o: Order) -> Result<String, String> {
    let r = match o {
        Order::Shot => screenshot(false),
        Order::Record => record(None),
        Order::Stop => stop(),
    };
    let upper = |s: String| screen::capital(&s) + ".";
    r.map(upper).map_err(upper)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_plain_requests() {
        for t in ["Take a screenshot.", "take ss", "SS", "Hey Meow, take a screenshot please", "take a ss of the screen"] {
            assert_eq!(order(t), Some(Order::Shot), "{t}");
        }
        for t in ["Record my screen", "screen record", "Start screen recording."] {
            assert_eq!(order(t), Some(Order::Record), "{t}");
        }
        assert_eq!(order("Stop recording."), Some(Order::Stop));
        for t in ["stop", "open the last screenshot", "play a record", "record screen 10 seconds", "take a screenshot and send it to Sam"] {
            assert_eq!(order(t), None, "{t}");
        }
    }
}
