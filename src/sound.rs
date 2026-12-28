//! Finds names that sound like what the speech recognition wrote: "your cube" is most likely YouTube.
const SITES: [&str; 32] = [
    "YouTube", "Spotify", "Instagram", "WhatsApp", "Facebook", "Twitter", "LinkedIn", "Gmail", "Google", "Google Drive", "Google Maps", "Google Docs", "Netflix", "Amazon", "Flipkart", "Reddit",
    "GitHub", "ChatGPT", "Claude", "Gemini", "Telegram", "Discord", "Notion", "Canva", "Figma", "Pinterest", "Hotstar", "Wikipedia", "Notepad", "File Explorer", "Calculator", "VS Code",
];

fn distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let new = (before + (x != y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], new);
        }
    }
    row[b.len()]
}

fn alike<T: PartialEq>(a: &[T], b: &[T]) -> f32 {
    1.0 - distance(a, b) as f32 / a.len().max(b.len()).max(1) as f32
}

/// The consonants in groups that are easily taken for each other.
fn bones(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.bytes().filter_map(|c| Some(match c {
        b'b' | b'p' | b'f' | b'v' | b'w' => 1,
        b'c' | b'g' | b'j' | b'k' | b'q' | b's' | b'x' | b'z' => 2,
        b'd' | b't' => 3,
        b'l' | b'r' => 4,
        b'm' | b'n' => 5,
        _ => return None,
    })).collect();
    v.dedup();
    v
}

fn letters(s: &str) -> String {
    s.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Up to three names that sound like some words in the text, the best first.
pub fn hints(text: &str, apps: &[String]) -> Vec<String> {
    let mut found = near(text, apps);
    if found.first().is_some_and(|f| f.0 > 0.99) {
        return vec![]; // It is there as it should be.
    }
    found.truncate(3);
    found.into_iter().map(|f| f.1).collect()
}

/// All names that sound like some words in the text, and how much.
pub fn near(text: &str, apps: &[String]) -> Vec<(f32, String)> {
    const VERBS: [&str; 27] = ["what", "is", "how", "who", "it", "open", "start", "launch", "close", "play", "click", "search", "the", "a", "an", "and", "on", "in", "to", "for", "of", "my", "please", "go", "this", "that", "write"];
    let words: Vec<String> = text.split_whitespace().map(letters).filter(|w| !w.is_empty()).collect();
    let mut found: Vec<(f32, String)> = vec![];
    for name in SITES.iter().map(|s| s.to_string()).chain(apps.iter().cloned()) {
        let n = letters(&name);
        if n.len() < 5 || found.iter().any(|f| letters(&f.1) == n) {
            continue;
        }
        let mut best = 0f32;
        for size in 1..=3 {
            for w in words.windows(size).filter(|w| !VERBS.contains(&w[0].as_str()) && !VERBS.contains(&w[size - 1].as_str())) {
                let w = w.concat();
                if w.len() >= 4 {
                    let l = alike(w.as_bytes(), n.as_bytes());
                    let (x, y) = (bones(&w), bones(&n));
                    // Two consonants are too few to tell anything.
                    best = best.max(l).max(if x.len().min(y.len()) > 2 { (l + alike(&x, &y)) / 2.0 } else { 0.0 });
                }
            }
        }
        if best >= 0.58 {
            found.push((best, name));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found
}

#[cfg(test)]
mod tests {
    use super::hints;

    #[test]
    fn finds_what_was_meant() {
        for (heard, meant) in [("Open Scott Five.", "Spotify"), ("Open your cube.", "YouTube"), ("open what's up", "WhatsApp"), ("Open Find Explorer.", "File Explorer"), ("Open insta gram", "Instagram"), ("open note pad", "Notepad"), ("Open Nepad and write hello.", "Notepad"), ("open net flicks", "Netflix")] {
            let h = hints(heard, &[]);
            assert!(h.is_empty() && heard.contains("note pad") || h.is_empty() && heard.contains("insta") || h.iter().any(|x| x == meant), "{heard}: {h:?}");
        }
        for plain in ["Open Spotify.", "Close this window.", "Play the first video.", "Take a screenshot.", "What is the capital of Japan?", "scroll down"] {
            assert!(hints(plain, &[]).is_empty(), "{plain}: {:?}", hints(plain, &[]));
        }
    }
}
