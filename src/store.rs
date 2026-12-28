//! The chosen model and the usage, in `data` next to the program.
use crate::os;
use crate::state::lock;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MODELS: [(&str, &str); 4] = [
    ("sonnet", "Sonnet (understands best for its speed)"),
    ("haiku", "Haiku (lightest on your limit, guesses more)"),
    ("opus", "Opus (most capable, uses the most)"),
    ("deepseek", "DeepSeek Flash (your OpenCode Go plan, a bit slower)"),
];

static FILE: Mutex<()> = Mutex::new(());

pub fn dir() -> PathBuf {
    let d = os::data_dir();
    let _ = std::fs::create_dir_all(&d);
    d
}

fn read() -> Value {
    std::fs::read_to_string(dir().join("meow.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn change(f: impl FnOnce(&mut Value)) {
    let _guard = lock(&FILE);
    let mut v = read();
    f(&mut v);
    let (file, tmp) = (dir().join("meow.json"), dir().join("meow.json.tmp"));
    if std::fs::write(&tmp, v.to_string()).is_ok() {
        let _ = std::fs::rename(tmp, file);
    }
}

pub fn model() -> String {
    let m = read()["model"].as_str().unwrap_or("sonnet").to_string();
    if MODELS.iter().any(|(id, _)| *id == m) { m } else { "sonnet".into() }
}

pub fn set_model(m: &str) {
    change(|v| v["model"] = json!(m));
}

/// Where the user dragged the bar to: its left top corner on the screen.
pub fn place() -> Option<(i32, i32)> {
    let v = read();
    Some((v["place"][0].as_i64()? as i32, v["place"][1].as_i64()? as i32))
}

pub fn set_place(p: Option<(i32, i32)>) {
    change(|v| v["place"] = p.map_or(Value::Null, |(x, y)| json!([x, y])));
}

/// Whether the user has been through the first steps.
#[cfg(target_os = "macos")]
pub fn set_up() -> bool {
    read()["set_up"] == true
}

#[cfg(target_os = "macos")]
pub fn set_set_up(yes: bool) {
    if set_up() != yes {
        change(|v| v["set_up"] = json!(yes));
    }
}

/// Which of the shortcuts the user chose.
#[cfg(target_os = "macos")]
pub fn keys() -> usize {
    read()["keys"].as_u64().unwrap_or(0) as usize
}

#[cfg(target_os = "macos")]
pub fn set_keys(n: usize) {
    change(|v| v["keys"] = json!(n));
}

/// Whether the speech model is kept ready. "talks": false in meow.json saves its memory.
pub fn talks() -> bool {
    read()["talks"] != false
}

fn today() -> String {
    let [y, m, d, ..] = os::now();
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn set_limits(windows: &Value) {
    change(|v| v["limits"] = windows.clone());
}

pub fn add_usage(input: u64, output: u64) {
    change(|v| {
        let day = &mut v["days"][today()];
        for (k, n) in [("requests", 1), ("in", input), ("out", output)] {
            day[k] = json!(day[k].as_u64().unwrap_or(0) + n);
        }
    });
}

/// The last coding job: its folder, the copy from before, and what shows the result.
pub fn coded() -> Value {
    read()["coded"].clone()
}

pub fn set_coded(job: Value) {
    change(|v| v["coded"] = job);
}

/// Requests to DeepSeek and the tokens in them, kept apart from Claude's.
pub fn add_go_usage(tokens: u64) {
    change(|v| {
        let day = &mut v["go_days"][today()];
        for (k, n) in [("requests", 1), ("in", tokens)] {
            day[k] = json!(day[k].as_u64().unwrap_or(0) + n);
        }
    });
}

fn go_usage() -> Vec<String> {
    let (v, today) = (read(), today());
    [("Today", 1), ("Last 7 days", 7), ("All time", i64::MAX)].iter().map(|(name, days)| {
        let [n, t, _] = sum(&v["go_days"], &today, *days);
        format!("{name}: {} tokens, {n} request{}", short(t), if n == 1 { "" } else { "s" })
    }).collect()
}

fn short(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

/// Days since 1970 of a date like 2026-12-27, to tell how long ago it was.
fn day_number(date: &str) -> Option<i64> {
    let mut p = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    Some(y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + d - 1 - 719468)
}

/// Requests, tokens in and tokens out of the last `days` days up to `today`.
fn sum(all: &Value, today: &str, days: i64) -> [u64; 3] {
    let now = day_number(today).unwrap_or(0);
    let mut out = [0; 3];
    for (date, d) in all.as_object().into_iter().flatten() {
        if day_number(date).is_some_and(|n| (0..days).contains(&(now - n))) {
            for (o, k) in out.iter_mut().zip(["requests", "in", "out"]) {
                *o += d[k].as_u64().unwrap_or(0);
            }
        }
    }
    out
}

/// What Meow alone has used, for the tray menu.
pub fn own_usage() -> Vec<String> {
    if model() == crate::dsh::MODEL { go_usage() } else {
        let mut l = claude_usage();
        // The coding is done by DeepSeek, whichever model answers.
        if read()["go_days"].is_object() {
            l.extend(go_usage().into_iter().take(2).map(|g| format!("DeepSeek, {}", g[..1].to_lowercase() + &g[1..])));
        }
        l
    }
}

pub fn plan_title() -> &'static str {
    if model() == crate::dsh::MODEL { "OPENCODE GO PLAN" } else { "WHOLE CLAUDE PLAN (Meow and everything else)" }
}

fn claude_usage() -> Vec<String> {
    let (v, today) = (read(), today());
    [("Today", 1), ("Last 7 days", 7), ("All time", i64::MAX)]
        .iter()
        .map(|(name, days)| {
            let [n, i, o] = sum(&v["days"], &today, *days);
            format!("{name}: {} tokens ({} in, {} out), {n} request{}", short(i + o), short(i), short(o), if n == 1 { "" } else { "s" })
        })
        .collect()
}

/// "use deepseek", "switch to claude", "which model": Some(None) only asks. Anything with other words is a task.
fn model_wish(task: &str) -> Option<Option<&'static str>> {
    const FINE: [&str; 33] = [
        "use", "using", "switch", "change", "set", "go", "back", "to", "the", "your", "you", "are", "model", "models", "now", "please", "pls", "hey", "meow", "bro", "which", "what", "what's",
        "is", "it", "from", "flash", "claude", "instead", "can", "i", "want", "do",
    ];
    let low = task.to_lowercase().replace("deep seek", "deepseek").replace("deepseak", "deepseek").replace("deep seak", "deepseek");
    let w: Vec<&str> = low.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let named = |x: &str| MODELS.iter().find(|m| m.0 == x).map(|m| m.0);
    if !w.iter().all(|x| FINE.contains(x) || named(x).is_some()) {
        return None;
    }
    let has = |l: &[&str]| w.iter().any(|x| l.contains(x));
    let which = w.iter().find_map(|x| named(x)).or(has(&["claude"]).then_some("sonnet"));
    if has(&["which", "what", "what's", "are"]) {
        return has(&["model", "models"]).then_some(None);
    }
    match which {
        Some(m) if has(&["use", "switch", "change", "set", "model", "back"]) => Some(Some(m)),
        None if has(&["model", "models"]) => Some(None),
        _ => None,
    }
}

/// Changes the model if that is what was asked, and says which one it is.
pub fn about_model(task: &str) -> Option<String> {
    let wish = model_wish(task)?;
    if let Some(m) = wish {
        set_model(m);
    }
    let now = model();
    let name = MODELS.iter().find(|m| m.0 == now).map_or("", |m| m.1);
    Some(if wish.is_some() { format!("Now using {name}.") } else { format!("I use {name}. To change it, say \"use deepseek\", \"use sonnet\", \"use haiku\" or \"use opus\".") })
}

/// Whether this only asks for Meow's usage. "CPU usage" or "what is a token" is something else.
pub fn asks_usage(task: &str) -> bool {
    const KEY: [&str; 6] = ["usage", "usages", "token", "tokens", "limit", "limits"];
    const FINE: [&str; 55] = [
        "show", "me", "my", "your", "the", "how", "much", "many", "have", "has", "i", "you", "we", "did", "do", "used", "use", "using", "is", "are", "was", "were",
        "left", "today", "so", "far", "now", "of", "meow", "meow's", "hey", "please", "pls", "bro", "check", "see", "tell", "give", "what", "what's", "whats", "s", "claude", "plan",
        "and", "by", "in", "total", "week", "this", "consumed", "spent", "remaining", "been", "all",
    ];
    let low = task.to_lowercase();
    let w: Vec<&str> = low.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let asks = w.len() == 1 || w.iter().any(|w| ["show", "how", "used", "usage", "usages", "left", "check", "see", "tell", "give", "my", "your", "remaining"].contains(w));
    asks && w.iter().any(|w| KEY.contains(w)) && w.iter().all(|w| KEY.contains(w) || FINE.contains(w))
}

/// The usage as an answer in the bar.
pub fn usage_answer() -> String {
    format!("USED BY MEOW ONLY\n{}\n{}\n{}", own_usage().join("\n"), plan_title(), plan_limits().join("\n"))
}

/// How full the limits of the whole Claude plan are, for the tray menu.
pub fn plan_limits() -> Vec<String> {
    if model() == crate::dsh::MODEL {
        return vec!["How full it is: opencode.ai/console, Go subscription".into()];
    }
    let v = read();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut out = vec![];
    for (key, name) in [("five_hour", "5-hour limit"), ("seven_day", "Weekly limit")] {
        let w = &v["limits"][key];
        let Some(used) = w["utilization"].as_f64() else { continue };
        let resets = w["resetsAt"].as_u64().unwrap_or(0);
        out.push(if resets <= now {
            format!("{name}: reset since last use")
        } else {
            let mins = (resets - now) / 60;
            let left = if mins >= 1440 { format!("{}d {}h", mins / 1440, mins % 1440 / 60) } else { format!("{}h {}m", mins / 60, mins % 60) };
            format!("{name}: {:.0}% used, resets in {left}", used * 100.0)
        });
    }
    if out.is_empty() {
        out.push("Shown after the first task".into());
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds_up_the_right_days() {
        let d = |n: u64| serde_json::json!({"requests": n, "in": n * 100, "out": n * 10});
        let all = serde_json::json!({"2027-01-02": d(1), "2027-01-01": d(2), "2026-12-27": d(4), "2026-12-26": d(8), "2025-01-01": d(16)});
        assert_eq!(super::sum(&all, "2027-01-02", 1), [1, 100, 10]);
        assert_eq!(super::sum(&all, "2027-01-02", 7), [7, 700, 70]);
        assert_eq!(super::sum(&all, "2027-01-02", i64::MAX), [31, 3100, 310]);
        assert_eq!(super::day_number("1970-01-01"), Some(0));
        assert_eq!(super::sum(&serde_json::Value::Null, "2027-01-02", 7), [0, 0, 0]);
    }

    #[test]
    fn knows_when_usage_is_asked() {
        for t in ["usage", "Token usage.", "Show me my token usage", "How many tokens have you used today?", "how much limit is left", "What's my usage?", "show usage", "tokens"] {
            assert!(super::asks_usage(t), "{t}");
        }
        for t in ["show cpu usage", "what is a token", "open token usage page", "show data usage in settings", "how are you", "check my email", "what is the speed limit"] {
            assert!(!super::asks_usage(t), "{t}");
        }
    }

    #[test]
    fn knows_when_the_model_is_meant() {
        for (t, m) in [("use deepseek", "deepseek"), ("Switch to Deep Seek.", "deepseek"), ("use deepseak", "deepseek"), ("change the model to opus", "opus"), ("go back to Claude", "sonnet"), ("use claude haiku", "haiku")] {
            assert_eq!(super::model_wish(t), Some(Some(m)), "{t}");
        }
        for t in ["change model", "which model are you using?", "what model is it"] {
            assert_eq!(super::model_wish(t), Some(None), "{t}");
        }
        for t in ["open deepseek", "open claude", "search deepseek on google", "use deepseek to write a poem", "what is deepseek", "go back", "deepseek", "type claude", "open the model folder"] {
            assert_eq!(super::model_wish(t), None, "{t}");
        }
    }

    #[test]
    #[ignore]
    fn show_usage() {
        println!("{:#?}\n{:#?}", super::own_usage(), super::plan_limits());
    }

    #[test]
    fn start_by_itself_switches() {
        if crate::os::starts_by_itself() {
            return; // Someone uses it: leave it alone.
        }
        crate::os::start_by_itself(true);
        let on = crate::os::starts_by_itself();
        crate::os::start_by_itself(false);
        assert!(on && !crate::os::starts_by_itself());
    }
}
