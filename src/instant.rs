//! Plain commands that need no thinking: they run at once, without Claude.
//! The idea, and much of the choice of phrases, comes from Freefall (MIT, github.com/walidboulanouar/freefall).
//! Whatever is not fully understood here goes to Claude as before.
use crate::sound;
use serde_json::{json, Value};

/// What people say, the proper name, its address, and the address of a search there.
const SITES: [(&[&str], &str, &str, &str); 27] = [
    // "YT" is hard to hear: the rest is what the speech recognition makes of it.
    (&["youtube", "yt", "you tube", "u tube", "y t", "y.t", "yd", "y d", "y.d", "ytt", "yt.", "whitey", "white tea", "white t", "why tea", "why t", "y tea", "mighty", "wi-t", "youtub", "your tube"], "YouTube", "https://www.youtube.com", "https://www.youtube.com/results?search_query="),
    (&["google"], "Google", "https://www.google.com", "https://www.google.com/search?q="),
    (&["instagram", "insta", "ig", "insta gram"], "Instagram", "https://www.instagram.com", ""),
    (&["whatsapp", "whats app", "what's app", "whatsapp web"], "WhatsApp", "https://web.whatsapp.com", ""),
    (&["gmail", "g mail", "my mail", "my email"], "Gmail", "https://mail.google.com", ""),
    (&["x", "twitter", "x.com"], "X", "https://x.com", "https://x.com/search?q="),
    (&["facebook", "fb"], "Facebook", "https://www.facebook.com", ""),
    (&["chatgpt", "chat gpt"], "ChatGPT", "https://chatgpt.com", ""),
    (&["claude", "claude ai"], "Claude", "https://claude.ai", ""),
    (&["gemini"], "Gemini", "https://gemini.google.com", ""),
    (&["github", "git hub"], "GitHub", "https://github.com", "https://github.com/search?q="),
    (&["netflix"], "Netflix", "https://www.netflix.com", "https://www.netflix.com/search?q="),
    (&["amazon"], "Amazon", "https://www.amazon.in", "https://www.amazon.in/s?k="),
    (&["flipkart", "flip kart"], "Flipkart", "https://www.flipkart.com", "https://www.flipkart.com/search?q="),
    (&["reddit"], "Reddit", "https://www.reddit.com", "https://www.reddit.com/search/?q="),
    (&["linkedin", "linked in"], "LinkedIn", "https://www.linkedin.com", ""),
    (&["hotstar", "hot star", "jiohotstar"], "Hotstar", "https://www.hotstar.com", ""),
    (&["google maps", "maps"], "Google Maps", "https://www.google.com/maps", "https://www.google.com/maps/search/"),
    (&["google drive", "drive"], "Google Drive", "https://drive.google.com", ""),
    (&["google docs", "docs"], "Google Docs", "https://docs.google.com", ""),
    (&["google calendar"], "Google Calendar", "https://calendar.google.com", ""),
    (&["wikipedia", "wiki"], "Wikipedia", "https://www.wikipedia.org", "https://en.wikipedia.org/w/index.php?search="),
    (&["spotify"], "Spotify", "https://open.spotify.com", "https://open.spotify.com/search/"),
    (&["telegram"], "Telegram", "https://web.telegram.org", ""),
    (&["canva"], "Canva", "https://www.canva.com", ""),
    (&["notion"], "Notion", "https://www.notion.so", ""),
    (&["pinterest"], "Pinterest", "https://www.pinterest.com", "https://www.pinterest.com/search/pins/?q="),
];

pub struct Step {
    pub act: Value,
    pub say: String,
}

/// What the plan may depend on.
pub struct Around<'a> {
    /// The address of the page in front.
    pub address: &'a dyn Fn() -> Option<String>,
    /// Something was saved a moment ago, and nothing was done since.
    pub just_saved: bool,
    pub in_browser: bool,
    /// The last scroll, if it was only just: upwards, and how far.
    pub scrolled: Option<(bool, i64)>,
    /// The proper name of an installed app that is called exactly this.
    pub app: &'a dyn Fn(&str) -> Option<String>,
    pub apps: &'a [String],
}

fn step(act: Value, say: impl Into<String>) -> Step {
    Step { act, say: say.into() }
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The site of an address: "in.pinterest.com/search" is Pinterest.
fn site_at(address: &str) -> Option<&'static (&'static [&'static str], &'static str, &'static str, &'static str)> {
    let bare = |a: &str| {
        let a = a.split("://").last().unwrap_or(a).to_string();
        let (host, path) = a.split_once('/').map_or((a.clone(), String::new()), |(h, p)| (h.to_string(), p.to_string()));
        (host.trim_start_matches("www.").to_string(), path)
    };
    let (host, path) = bare(address);
    let name = |h: &str| h.split('.').rev().find(|p| p.len() > 3 || *p == "x").unwrap_or("").to_string();
    SITES.iter().filter(|s| {
        let (h, p) = bare(s.2);
        // Amazon has other endings elsewhere, and Google has many houses.
        if name(&h) == "google" { host.starts_with(&h.replace(".com", ".")) && path.starts_with(&p) } else { name(&h) == name(&host) }
    }).max_by_key(|s| s.2.len())
}

/// "five" or "5".
fn number(w: &str) -> Option<u64> {
    let words = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    w.parse().ok().or_else(|| words.iter().position(|x| *x == w).map(|i| i as u64 + 1)).filter(|n| (1..=30).contains(n))
}

/// "take top 5 images", "save the first three pictures".
fn images(t: &str) -> Option<u64> {
    let w: Vec<&str> = t.split(' ').filter(|w| !["the", "me", "of", "these", "those", "from", "here", "this", "page", "screen", "on", "my", "best", "all"].contains(w)).collect();
    match w.as_slice() {
        [verb, rest @ ..] if ["take", "save", "download", "get", "grab", "screenshot", "capture", "give", "copy"].contains(verb) => match rest {
            ["top" | "first", "by" | "fine" | "file" | "fife", what] if ["images", "pictures", "pics", "photos", "pins"].contains(what) => Some(5), // "five", misheard
            ["top" | "first", n, what] | [n, what] | [n, "top" | "first", what] if ["images", "image", "pictures", "pics", "photos", "pins", "picture", "posts"].contains(what) => number(n),
            _ => None,
        },
        _ => None,
    }
}

fn site(name: &str) -> Option<&'static (&'static [&'static str], &'static str, &'static str, &'static str)> {
    SITES.iter().find(|s| s.0.contains(&name) || s.1.to_lowercase() == name)
}

/// Lower case, without the end of the sentence and polite words.
fn clean(text: &str) -> String {
    let mut t = text.to_lowercase().replace(['?', '!', '"'], " ").replace(". ", " ");
    t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let before = t.len();
        t = t.trim_matches(['.', ',', ' ']).to_string();
        for p in ["please ", "pls ", "hey ", "meow ", "ok ", "okay ", "can you ", "could you ", "bro ", "now ", "just ", "then ", "and ", "also ", "so ", "uh ", "um "] {
            t = t.strip_prefix(p).unwrap_or(&t).to_string();
        }
        for p in [" please", " pls", " now", " bro", " meow", " for me"] {
            t = t.strip_suffix(p).unwrap_or(&t).to_string();
        }
        if t.len() == before {
            return t;
        }
    }
}

fn open(name: &str, around: &Around) -> Option<Step> {
    let mut n = name.trim();
    for p in ["the ", "my ", "up "] {
        n = n.strip_prefix(p).unwrap_or(n);
    }
    if site(n).is_none() {
        for p in [" app", " website", " application", ".com"] {
            n = n.strip_suffix(p).unwrap_or(n);
        }
    }
    let vague = ["this", "that", "it", "a", "an", "new", "last", "first", "next", "one", "in", "on", "with", "for", "from", "file", "folder", "link", "tab", "window", "video"];
    if n.is_empty() || n.split(' ').count() > 3 || n.split(' ').any(|w| vague.contains(&w)) {
        return None;
    }
    let find = |n: &str| {
        let app = (around.app)(n).or_else(|| site(n).and_then(|s| (around.app)(&s.1.to_lowercase())));
        match (app, site(n)) {
            (Some(a), _) => Some(step(json!({"do": "open_app", "name": a}), format!("Opened {a}."))),
            (_, Some(s)) => Some(step(json!({"do": "open_url", "url": s.2}), format!("Opened {}.", s.1))),
            _ => None,
        }
    };
    find(n).or_else(|| {
        // Misheard, but there is only one thing it can be.
        let near = sound::near(n, around.apps);
        match near.as_slice() {
            [(best, name), rest @ ..] if *best >= 0.7 && rest.first().is_none_or(|r| best - r.0 > 0.08) => find(&name.to_lowercase()),
            _ => None,
        }
    })
}

/// The same shortcut as it is on this system.
fn here(keys: &str) -> &str {
    if !cfg!(target_os = "macos") {
        return keys;
    }
    match keys {
        "ctrl+home" => "cmd+up",
        "ctrl+end" => "cmd+down",
        "ctrl+plus" => "cmd+plus",
        "ctrl+minus" => "cmd+minus",
        "ctrl+z" => "cmd+z",
        "alt+left" => "cmd+[",
        "alt+right" => "cmd+]",
        "ctrl+r" => "cmd+r",
        "ctrl+t" => "cmd+t",
        "ctrl+w" => "cmd+w",
        "win+d" => "f11",
        _ => keys,
    }
}

fn one(t: &str, around: &Around, before: &mut Vec<Step>) -> Option<Step> {
    let key = |k: &str, say: &str| Some(step(json!({"do": "key", "keys": here(k)}), say));
    let scroll = |up: bool, n: i64| Some(step(json!({"do": "scroll", "direction": if up { "up" } else { "down" }, "amount": n}), if up { "Scrolled up." } else { "Scrolled down." }));
    if let Some(n) = ["open ", "opened ", "opening ", "open up ", "launch ", "start ", "go to ", "switch to "].iter().find_map(|p| t.strip_prefix(p)) {
        if let Some(s) = open(n, around) {
            return Some(s);
        }
    }
    if let Some(n) = images(t) {
        return Some(step(json!({"do": "save_images", "count": n}), ""));
    }
    {
        let w: Vec<&str> = t.split(' ').filter(|w| !["the", "that", "this", "my", "me", "last", "latest", "taken", "you", "took", "just", "in", "its", "folder", "go", "to", "saved", "these", "those", "all", "five", "5", "top"].contains(w)).collect();
        let kind = match w.last().copied().unwrap_or("") {
            "screenshot" | "ss" | "screenshots" | "screen shot" | "shot" => "screenshot",
            "recording" | "video" | "recordings" | "record" => "recording",
            "it" | "pic" | "picture" | "image" | "photo" | "images" | "pictures" | "them" => "",
            _ => "none",
        };
        // "It" may be anything, unless something was saved a moment ago.
        let clear = kind == "screenshot" || (kind == "recording" && !t.ends_with("video"));
        let verb = w.first().is_some_and(|v| ["open", "show", "see", "find"].contains(v)) || (t.starts_with("go to") && clear);
        if verb && kind != "none" && w.len() <= 2 && (clear || around.just_saved) {
            let folder = t.split(' ').any(|w| w == "folder");
            return Some(step(if folder { json!({"do": "show_saved", "what": kind, "folder": true}) } else { json!({"do": "show_saved", "what": kind}) }, ""));
        }
    }
    if let Some(q) = ["search for ", "search ", "find me ", "look for "].iter().find_map(|p| t.strip_prefix(p)) {
        let mut q = q;
        let mut here = false;
        for p in [" here", " in this", " on this", " in it", " on it", " in there", " there", " on this page", " on this site", " in this site", " in search", " in the search bar"] {
            if let Some(x) = q.strip_suffix(p) {
                (q, here) = (x, true);
            }
        }
        if ["this", "that", "it", "these", "something", "bar"].contains(&q) {
            return None;
        }
        let open_now = || (around.in_browser || here).then(|| (around.address)()).flatten().and_then(|a| site_at(&a));
        let (what, place) = match q.rsplit_once(" on ").or_else(|| q.rsplit_once(" in ")) {
            Some((w, p)) if site(p).is_some() => (w, site(p)),
            // "Open YouTube and search for lofi": the search is there, and opens it as well.
            _ => (q, before.last().and_then(|b| b.say.strip_prefix("Opened ")).map(|s| s.trim_end_matches('.').to_lowercase()).and_then(|s| site(if s.contains("chrome") || s.contains("edge") || s.contains("brave") || s.contains("firefox") || s.contains("safari") { "google" } else { &s })).or_else(open_now)),
        };
        let s = place.filter(|s| !s.3.is_empty() && !what.is_empty() && what != "it")?;
        // The search opens the site as well. A browser as an app has to be opened by itself.
        if before.last().is_some_and(|b| b.act["do"] == "open_url" || (s.1 != "Google" && b.say == format!("Opened {}.", s.1))) {
            before.pop();
        }
        return Some(step(json!({"do": "open_url", "url": format!("{}{}", s.3, encode(what))}), format!("Searched {} for {what}.", s.1)));
    }
    let t = t.strip_suffix(" a bit").or(t.strip_suffix(" a little")).or(t.strip_suffix(" a little bit")).map_or((t, 5), |t| (t, 2));
    let t = t.0.strip_suffix(" a lot").or(t.0.strip_suffix(" more")).map_or(t, |x| (x, if t.0.ends_with("lot") { 15 } else { 5 }));
    let (t, amount) = t;
    match t {
        "scroll" | "scroll down" | "go down" | "scroll the page" | "scroll down the page" | "scroll it" | "page down" | "move down" => return scroll(false, amount),
        "scroll up" | "go up" | "page up" | "scroll up the page" | "move up" => return scroll(true, amount),
        "again" | "once more" | "more" | "keep going" | "keep scrolling" | "one more time" => return around.scrolled.and_then(|(up, n)| scroll(up, n)),
        "scroll to the top" | "go to the top" | "scroll to top" | "go to top" => return key("ctrl+home", "At the top."),
        "scroll to the bottom" | "go to the bottom" | "scroll to bottom" | "go to bottom" => return key("ctrl+end", "At the bottom."),
        "zoom in" => return key("ctrl+plus", "Zoomed in."),
        "zoom out" => return key("ctrl+minus", "Zoomed out."),
        "undo" | "undo that" | "undo it" => return key("ctrl+z", "Undone."),
        "volume up" | "increase the volume" | "increase volume" | "turn up the volume" | "louder" => return Some(step(json!({"do": "key", "keys": "volumeup", "times": 5}), "Volume up.")),
        "volume down" | "decrease the volume" | "decrease volume" | "turn down the volume" | "quieter" => return Some(step(json!({"do": "key", "keys": "volumedown", "times": 5}), "Volume down.")),
        "mute" | "unmute" | "mute the sound" => return key("mute", "Sound switched."),
        "pause" | "play" | "resume" | "pause it" | "pause the video" | "pause the music" | "play the music" | "pause music" | "pause video" => return key("playpause", "Play or pause pressed."),
        "next song" | "next track" | "skip this song" | "skip song" => return key("nexttrack", "Next track."),
        "previous song" | "previous track" | "last song" => return key("previoustrack", "Previous track."),
        "show desktop" | "show the desktop" | "go to desktop" | "minimize everything" => return key("win+d", "Here is the desktop."),
        _ => {}
    }
    // These keys mean something else outside a browser.
    let browser = around.in_browser || before.last().is_some_and(|b| b.act["do"] == "open_url");
    match t {
        _ if !browser => None,
        "go back" | "back" => key("alt+left", "Went back."),
        "go forward" | "forward" => key("alt+right", "Went forward."),
        "reload" | "refresh" | "reload the page" | "refresh the page" | "reload this page" | "refresh this page" => key("ctrl+r", "Reloaded."),
        "new tab" | "open new tab" | "open a new tab" => key("ctrl+t", "New tab."),
        "close tab" | "close the tab" | "close this tab" => key("ctrl+w", "Closed the tab."),
        "next tab" | "go to the next tab" => key("ctrl+tab", "Next tab."),
        "previous tab" | "go to the previous tab" => key("ctrl+shift+tab", "Previous tab."),
        _ => None,
    }
}

/// A greeting deserves an answer, and shows that Meow hears.
pub fn greeting(text: &str) -> bool {
    let t: String = text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.strip_suffix(" meow").unwrap_or(&t);
    ["hello", "hi", "hey", "hello hello", "hey there", "hi there", "hello there", "yo", "namaste", "are you there", "can you hear me", "do you hear me", "test", "testing", "mic test", "hello can you hear me", "good morning", "good evening"].contains(&t)
}

/// The steps for the whole text, or nothing if any part of it needs Claude.
pub fn plan(text: &str, around: &Around) -> Option<Vec<Step>> {
    let mut t = clean(text);
    for s in [" and then ", ", then ", " then ", ", and ", " and ", ", "] {
        t = t.replace(s, "\n");
    }
    let mut out = vec![];
    let parts: Vec<String> = t.split('\n').map(clean).filter(|p| !p.is_empty()).collect();
    for (i, part) in parts.iter().enumerate() {
        // "Open search and search for shoes": the first half is only the way there.
        if ["open search", "open the search", "open search bar", "open the search bar", "click search", "click on search", "go to search"].contains(&part.as_str()) && parts.get(i + 1).is_some_and(|p| p.starts_with("search")) {
            continue;
        }
        let s = one(part, around, &mut out)?;
        out.push(s);
    }
    (!out.is_empty() && out.len() <= 5).then_some(out)
}

/// Whether the text is a command that is complete as it stands, so that nobody has to wait for more.
pub fn is_complete(text: &str) -> bool {
    let low = text.to_lowercase();
    !low.contains("search") && plan(text, &Around { in_browser: true, scrolled: None, app: &|_| None, apps: &[], address: &|| None, just_saved: true }).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(text: &str) -> Option<String> {
        told_at(text, None)
    }

    fn told_at(text: &str, page: Option<&str>) -> Option<String> {
        let apps = ["Spotify", "Google Chrome", "Notepad", "WhatsApp"].map(String::from);
        let app = |n: &str| apps.iter().find(|a| a.to_lowercase() == n || a.to_lowercase() == format!("google {n}")).cloned();
        let p = plan(text, &Around { in_browser: true, scrolled: Some((false, 5)), app: &app, apps: &apps, address: &|| page.map(String::from), just_saved: page.is_some() })?;
        Some(p.iter().map(|s| ["name", "url", "keys", "direction"].iter().find_map(|k| s.act[*k].as_str()).map_or_else(|| format!("{} {}{}", s.act["do"].as_str().unwrap(), s.act["what"].as_str().unwrap_or(""), if s.act["folder"] == true { "folder".into() } else { s.act["count"].to_string() }).replace("null", ""), String::from)).collect::<Vec<_>>().join(" | "))
    }

    #[test]
    fn plain_commands_run_at_once() {
        for (said, want) in [
            ("Open YT.", "https://www.youtube.com"),
            ("Open YouTube", "https://www.youtube.com"),
            ("Open YD", "https://www.youtube.com"),
            ("Opened mighty.", "https://www.youtube.com"),
            ("open yt and then scroll", "https://www.youtube.com | down"),
            ("Open YT. And scroll down.", "https://www.youtube.com | down"),
            ("Scroll.", "down"),
            ("Scroll up a bit please", "up"),
            ("again", "down"),
            ("Open Spotify.", "Spotify"),
            ("hey meow open chrome", "Google Chrome"),
            ("Open X.", "https://x.com"),
            ("Open your cube.", "https://www.youtube.com"),
            ("open what's app", "WhatsApp"),
            ("Open YouTube and search for lofi music.", "https://www.youtube.com/results?search_query=lofi%20music"),
            ("search for red shoes on amazon", "https://www.amazon.in/s?k=red%20shoes"),
            ("go back", here("alt+left")),
            ("Pause the video.", "playpause"),
        ] {
            assert_eq!(told(said).as_deref(), Some(want), "{said}");
        }
    }

    #[test]
    fn knows_where_the_user_is() {
        let pin = Some("in.pinterest.com/pin/42");
        for (said, page, want) in [
            ("search awwwards design", pin, "https://www.pinterest.com/search/pins/?q=awwwards%20design"),
            ("Open search and search for awards design.", pin, "https://www.pinterest.com/search/pins/?q=awards%20design"),
            ("Search for red shoes here", Some("https://www.amazon.com/gp/cart"), "https://www.amazon.in/s?k=red%20shoes"),
            ("search lofi", Some("youtube.com/watch?v=1"), "https://www.youtube.com/results?search_query=lofi"),
            ("search cafes", Some("google.com/maps/@1,2"), "https://www.google.com/maps/search/cafes"),
            ("search cafes", Some("google.com/search?q=x"), "https://www.google.com/search?q=cafes"),
            ("Open Pinterest and search awwwards design.", None, "https://www.pinterest.com/search/pins/?q=awwwards%20design"),
            ("Take top 5 images.", pin, "save_images 5"),
            ("Take top by images.", pin, "save_images 5"),
            ("Save the first three pictures", pin, "save_images 3"),
            ("Open it.", pin, "show_saved "),
            ("Open these images.", pin, "show_saved "),
            ("Open those five pictures", pin, "show_saved "),
            ("open them", pin, "show_saved "),
            ("Open the screenshot", None, "show_saved screenshot"),
            ("open screenshot folder", None, "show_saved screenshotfolder"),
            ("Open that SS.", None, "show_saved screenshot"),
            ("open that screenshot", pin, "show_saved screenshot"),
            ("Open the recording.", None, "show_saved recording"),
        ] {
            assert_eq!(told_at(said, page).as_deref(), Some(want), "{said}");
        }
        for (said, page) in [("search awwwards design", Some("example.com/shop")), ("search for this", pin), ("open it", None), ("open them", None), ("open these images", None), ("open the image editor", pin), ("take a picture of my face", pin), ("open the video", None)] {
            assert_eq!(told_at(said, page), None, "{said}");
        }
    }

    #[test]
    fn the_rest_goes_to_claude() {
        for said in ["open this one", "open the last file", "Open Chrome and write a mail to Sam", "scroll until you see the price", "play the first video", "what is the capital of Japan?", "open the door", "search it", "close this window", "delete everything", "type hello", "open the settings and turn on dark mode", "start working on my report"] {
            assert_eq!(told(said), None, "{said}");
        }
    }
}
