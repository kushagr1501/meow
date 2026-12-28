//! DeepSeek through the DeepSeek Harness (dsh) and the OpenCode Go plan saved in it. Meow never handles the key: dsh reads it by itself.
//! dsh runs in the background and speaks ACP, one JSON message per line. All its own tools are off: it only decides, and Meow acts.
use crate::os;
use crate::store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

pub const MODEL: &str = "deepseek";
const EXACT: &str = "deepseek-v4.1-flash";
const KEY: &str = "OPENCODE_GO_API_KEY";

/// What dsh would add by itself: tools, instructions from files, telemetry, other logins.
const OFF: [&str; 38] = [
    "session-title-llm", "session-log-deepseek", "plugin-package-inventory-deepseek", "session-telemetry-otel", "otel", "skill", "skill-filesystem", "tool-skill", "commands", "command-feedback", "goal", "goal-round-driver", "command-goal", "plan-mode",
    "command-compact", "agent-team", "tool-agent-team", "tool-subagent-control", "tool-subagent", "tool-subagent-fork", "workflow-ptc", "tool-workflow", "tool-goal",
    "web-search-deepseek", "web-deepseek-api", "web-fetch-http", "tool-web", "mcp-resources", "tool-working-directory", "user-questions", "deepseek-account",
    "authorization", "llm-deepseek", "llm-deepseek-account", "deepseek-llm-api-extensions", "web", "subagent-spawn-in-process", "subagent-fork-in-process",
];

/// What only a programmer needs.
const TOOLS: [&str; 8] = ["tool-bash", "tool-pwsh", "tool-jobs", "tool-fs", "tool-fs-search", "agent-instructions", "tool-todo", "repeat-tool-reminder"];

/// Where the pictures and the conversation of one dsh are while it runs. Gone with it.
pub struct Traces(pub PathBuf);

impl Drop for Traces {
    fn drop(&mut self) {
        // Windows lets go of the files a moment after the program has ended.
        for _ in 0..10 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

// "off" is not offered for this model by itself, but it is understood.
fn settings(system: &str, keys: &Path, here: &Path, coder: bool) -> Value {
    let mut rows: Vec<Value> = OFF.iter().chain(TOOLS.iter().filter(|_| !coder)).map(|id| json!({"id": id, "disabled": true})).collect();
    #[cfg(debug_assertions)]
    let exact = &std::env::var("MEOW_EXACT").unwrap_or(EXACT.into());
    #[cfg(not(debug_assertions))]
    let exact = EXACT;
    rows.extend([
        json!({"id": "system-prompt", "config": {"includeHarnessIdentity": false, "includeRuntimeContext": coder, "personaPrefix": system}}),
        json!({"id": "credentials", "config": {"path": keys}}),
        json!({"id": "llm-pi-ai", "config": {"providers": {"opencode-go": {"apiKeyEnv": KEY, "modelOverrides": {exact: {"reasoningEfforts": {"off": null, "low": "low", "high": "high"}}}}}}}),
        json!({"id": "session-persistence-jsonl", "config": {"root": here.join("sessions")}}),
        json!({"id": "attachment-local", "config": {"dshHome": here}}),
        json!({"id": "acp", "config": {"provider": "opencode-go", "model": exact}}),
    ]);
    Value::Array(rows)
}

/// Whether dsh and its key are there. Gives the file with the key, which only dsh reads.
pub fn check() -> Result<PathBuf, String> {
    os::dsh().ok_or("DeepSeek Harness is not installed on this computer. Install it, or pick a Claude model in Meow's menu.")?;
    let keys = os::home().join(".dsh").join(".credentials.yaml");
    if !std::fs::read_to_string(&keys).is_ok_and(|s| s.contains(KEY)) {
        return Err("DeepSeek Harness has no OpenCode Go key yet. In it, open Settings, Models, and add your key for OpenCode Go.".into());
    }
    Ok(keys)
}

/// `coder`: with tools to write files and run commands, locked to the folder of the conversation.
pub fn command(system: &str, coder: bool) -> Result<(Command, Traces), String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let keys = check()?;
    let mut c = os::dsh().ok_or("DeepSeek Harness is not installed on this computer.")?;
    // Both kinds may run at the same time, and each tidies up its own.
    let home = store::dir().join(if coder { "dsh-code" } else { "dsh" });
    // Left over when Meow was ended by force. A running Meow has its own number.
    for old in std::fs::read_dir(&home).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().to_string();
        if name.strip_prefix("now-").is_some_and(|n| n.split('-').next() != Some(&std::process::id().to_string())) {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    let _ = std::fs::remove_dir_all(home.join("storages")); // Its list of past conversations.
    let here = Traces(home.join(format!("now-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst))));
    std::fs::create_dir_all(&here.0).map_err(|e| format!("Could not write to {}: {e}", here.0.display()))?;
    let file = here.0.join("meow.yml"); // JSON is YAML as well.
    std::fs::write(&file, settings(system, &keys, &here.0, coder).to_string()).map_err(|e| format!("Could not write to {}: {e}", file.display()))?;
    c.args(["--profile", "acp", "--patch"]).arg(&file)
        .env("DSH_HOME", &home).env("DSH_TELEMETRY_DISABLED", "1").env("DSH_PERMISSION_MODE", "workspace-write")
        .current_dir(&here.0)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    os::no_window(&mut c);
    Ok((c, here))
}

/// The parts of a message, from the way Claude gets them to the way ACP has them.
pub fn parts(content: &Value) -> Value {
    content.as_array().into_iter().flatten().map(|p| match p["type"].as_str() {
        Some("image") => json!({"type": "image", "mimeType": p["source"]["media_type"], "data": p["source"]["data"]}),
        _ => json!({"type": "text", "text": p["text"]}),
    }).collect()
}

/// The problem in plain words.
pub fn plain(e: &Value) -> String {
    let s = e["message"].as_str().unwrap_or("no reason given");
    let low = s.to_lowercase();
    if low.contains("limit") || low.contains("429") {
        "Your OpenCode Go limit is used up for now. Pick a Claude model in Meow's menu, or try again later.".into()
    } else if low.contains("401") || low.contains("403") || low.contains("subscription") || low.contains("api key") {
        format!("OpenCode Go did not accept the request. Check the key in DeepSeek Harness, and that your workspace allows the Global region: {s}")
    } else {
        format!("DeepSeek gave no answer: {s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_picture() {
        let c = json!([{"type": "text", "text": "a"}, {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "Zg=="}}]);
        assert_eq!(parts(&c), json!([{"type": "text", "text": "a"}, {"type": "image", "mimeType": "image/jpeg", "data": "Zg=="}]));
    }

    #[test]
    fn has_no_tools_and_no_key() {
        let s = settings("be quick", Path::new("keys"), Path::new("here"), false);
        for tool in ["tool-bash", "tool-pwsh", "tool-fs", "tool-web", "tool-subagent"] {
            assert!(s.as_array().unwrap().iter().any(|r| r["id"] == tool && r["disabled"] == true), "{tool}");
        }
        assert!(!settings("", Path::new("keys"), Path::new("here"), true).as_array().unwrap().iter().any(|r| r["id"] == "tool-fs"));
        assert!(OFF.iter().all(|o| OFF.iter().filter(|x| *x == o).count() == 1));
    }

    #[test]
    fn limits_are_told_plainly() {
        assert!(plain(&json!({"message": "429 Too many"})).contains("limit"));
        assert!(plain(&json!({"message": "Go subscription required"})).contains("Global"));
    }
}
