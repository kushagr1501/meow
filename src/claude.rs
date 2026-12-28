//! Talks to the official Claude Code program, which uses the Claude login on this computer. No API key is involved.
//! With the model "deepseek" the same goes through dsh instead (dsh.rs).
use crate::dsh;
use crate::os;
use crate::state::{cancelled, lock};
use crate::store;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SILENCE_LIMIT: Duration = Duration::from_secs(45);
/// Commands a programmer may run before the lead looks: some check their own checks for ever.
const COMMANDS: u32 = 15;
/// A long file comes in one piece, with nothing heard before it.
const CODER_LIMIT: Duration = Duration::from_secs(420);
pub const STOPPED: &str = "Stopped.";

pub struct Claude {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    errors: Arc<Mutex<String>>,
    pub model: String,
    /// The answer is out, but its closing line (with the usage) has not been read yet.
    owed: bool,
    /// Only with DeepSeek: its conversation, and the number of the last request.
    dsh: Option<(String, u64)>,
    /// Tasks it has worked on, and questions it has answered.
    pub tasks: u32,
    pub asked: u32,
    /// Whether the work it is for was ended.
    stop: fn() -> bool,
    /// Hears of every tool a programmer uses. Only with one, tools are there at all.
    tool: Option<fn(&Value)>,
    /// How long it may say nothing.
    patience: Duration,
    /// After the program itself, as it still uses them. See Drop.
    _traces: Option<dsh::Traces>,
}

impl Drop for Claude {
    fn drop(&mut self) {
        if self.tool.is_some() {
            os::end_tree(&self.child); // With all that it has started.
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Without these variables Claude Code can only use its own saved login, so nothing is billed to an API key.
fn command() -> Command {
    let own = os::own_claude();
    let mut c = Command::new(if own.exists() { own } else { "claude".into() });
    for (k, _) in std::env::vars_os() {
        let name = k.to_string_lossy().to_uppercase();
        if (name.starts_with("ANTHROPIC") || name.starts_with("CLAUDE")) && name != "CLAUDE_CONFIG_DIR" {
            c.env_remove(k);
        }
    }
    os::no_window(&mut c);
    c.current_dir(store::dir());
    c
}

pub fn check_login() -> Result<(), String> {
    static OK: Mutex<bool> = Mutex::new(false);
    let mut ok = lock(&OK);
    if *ok {
        return Ok(());
    }
    let out = command().args(["auth", "status"]).stdin(Stdio::null()).output()
        .map_err(|_| "Claude Code is not installed on this computer.".to_string())?;
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    if v["loggedIn"] != true || v["authMethod"] != "claude.ai" {
        return Err("Claude Code is not signed in with your Claude plan. Open a terminal and run: claude auth login".into());
    }
    *ok = true;
    Ok(())
}

impl Claude {
    pub fn start(system: &str) -> Result<Claude, String> {
        let model = store::model();
        if model == dsh::MODEL {
            let (c, traces) = dsh::command(system, false)?;
            let mut d = Claude::run(c, model, Some(traces))?;
            d.greet(&store::dir(), "off")?;
            return Ok(d);
        }
        Claude::start_as(system, model, "low", "system.txt")
    }

    /// Who instructs the programmer: always a Claude, and with a little more thought.
    pub fn lead(system: &str, stop: fn() -> bool) -> Result<Claude, String> {
        let model = Some(store::model()).filter(|m| m != dsh::MODEL).unwrap_or("sonnet".into());
        let mut c = Claude::start_as(system, model, "medium", "lead.txt")?;
        (c.stop, c.patience) = (stop, Duration::from_secs(180));
        Ok(c)
    }

    /// The programmer: DeepSeek with tools, in the project's folder.
    pub fn coder(system: &str, dir: &std::path::Path, stop: fn() -> bool, tool: fn(&Value)) -> Result<Claude, String> {
        let (c, traces) = dsh::command(system, true)?;
        let mut d = Claude::run(c, dsh::MODEL.into(), Some(traces))?;
        (d.stop, d.tool, d.patience) = (stop, Some(tool), CODER_LIMIT);
        #[cfg(debug_assertions)]
        if let Ok(e) = std::env::var("MEOW_EFFORT") {
            d.greet(dir, &e)?;
            return Ok(d);
        }
        d.greet(dir, "off")?;
        Ok(d)
    }

    fn start_as(system: &str, model: String, effort: &str, file: &str) -> Result<Claude, String> {
        check_login()?;
        let file = store::dir().join(file);
        std::fs::write(&file, system).map_err(|e| format!("Could not write to {}: {e}", file.display()))?;
        let mut c = command();
        c.args(["-p", "--safe-mode", "--strict-mcp-config", "--no-session-persistence", "--verbose", "--include-partial-messages"])
            .args(["--tools", ""]) // Claude only decides here. Meow acts, with its own checks.
            .args(["--model", &model, "--effort", effort])
            .arg("--system-prompt-file").arg(&file)
            .args(["--input-format", "stream-json", "--output-format", "stream-json"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if model == "haiku" {
            c.env("MAX_THINKING_TOKENS", "0"); // Haiku is picked for speed.
        }
        Claude::run(c, model, None)
    }

    fn run(mut c: Command, model: String, traces: Option<dsh::Traces>) -> Result<Claude, String> {
        let name = if traces.is_some() { "DeepSeek Harness" } else { "Claude Code" };
        let mut child = c.spawn().map_err(|e| format!("{name} did not start: {e}"))?;
        os::tie_to_us(&child);
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err(format!("{name} did not start"));
        };
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let errors = Arc::new(Mutex::new(String::new()));
        let e2 = errors.clone();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.take(4000).read_to_string(&mut s);
            *lock(&e2) = s;
        });
        Ok(Claude { child, stdin, lines, errors, model, owed: false, dsh: None, tasks: 0, asked: 0, stop: cancelled, tool: None, patience: SILENCE_LIMIT, _traces: traces })
    }

    /// Opens the conversation with DeepSeek.
    fn greet(&mut self, dir: &std::path::Path, effort: &str) -> Result<(), String> {
        self.dsh = Some((String::new(), 0));
        self.request("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}), &mut |_| {})?;
        let new = self.request("session/new", json!({"cwd": dir, "mcpServers": []}), &mut |_| {})?;
        let id = new["sessionId"].as_str().ok_or("DeepSeek Harness opened no conversation.")?.to_string();
        if let Some(d) = &mut self.dsh {
            d.0 = id.clone();
        }
        // DeepSeek thinks for minutes, and even "low" does not change that.
        self.think(effort);
        Ok(())
    }

    /// How much DeepSeek thinks. It works without this as well.
    pub fn think(&mut self, effort: &str) {
        if let Some((id, _)) = self.dsh.clone() {
            if let Err(e) = self.request("session/set_config_option", json!({"sessionId": id, "configId": "reasoning_effort", "value": effort}), &mut |_| {}) {
                crate::log::line(&format!("thinking stays as it is: {e}"));
            }
        }
    }

    /// One request to dsh and its result. `on_text` gets the words that come before it.
    fn request(&mut self, method: &str, params: Value, on_text: &mut dyn FnMut(&str)) -> Result<Value, String> {
        let Some(d) = &mut self.dsh else { return Err("No conversation with DeepSeek.".into()) };
        d.1 += 1;
        let id = d.1;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": &params})).and_then(|_| self.stdin.flush()).map_err(|_| self.why())?;
        let (mut heard, mut commands) = (Instant::now(), 0);
        loop {
            if (method == "session/prompt" || self.tool.is_some()) && (self.stop)() {
                return Err(STOPPED.into());
            }
            if heard.elapsed() > self.patience {
                return Err("DeepSeek took too long to answer.".into());
            }
            let line = match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(self.why()),
            };
            heard = Instant::now();
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["method"].is_string() && !v["id"].is_null() {
                // It wants to do more than its folder allows. The answer is always no.
                let no = json!({"jsonrpc": "2.0", "id": v["id"], "result": {"outcome": {"outcome": "selected", "optionId": "reject-once"}}});
                writeln!(self.stdin, "{no}").and_then(|_| self.stdin.flush()).map_err(|_| self.why())?;
            } else if v["method"].is_string() {
                let u = &v["params"]["update"];
                match u["sessionUpdate"].as_str() {
                    Some("agent_message_chunk") => on_text(u["content"]["text"].as_str().unwrap_or("")),
                    Some("agent_thought_chunk") if self.tool.is_some() => crate::log::line(&format!("coding: thought for {} letters", u["content"]["text"].as_str().unwrap_or("").len())),
                    Some("tool_call") => {
                        if let Some(f) = self.tool {
                            f(u);
                        }
                        if u["rawInput"]["command"].is_string() {
                            commands += 1;
                            #[cfg(debug_assertions)]
                            let most = std::env::var("MEOW_COMMANDS").ok().and_then(|n| n.parse().ok()).unwrap_or(COMMANDS);
                            #[cfg(not(debug_assertions))]
                            let most = COMMANDS;
                            if commands == most {
                                crate::log::line("coding: enough commands, now the lead looks");
                                let enough = json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": params["sessionId"]}});
                                writeln!(self.stdin, "{enough}").and_then(|_| self.stdin.flush()).map_err(|_| self.why())?;
                            }
                        }
                    }
                    Some("usage_update") => store::add_go_usage(u["used"].as_u64().unwrap_or(0)),
                    _ => {}
                }
                heard = Instant::now(); // The steps in on_text take time too.
            } else if v["id"] == id {
                return if v["error"].is_object() { Err(dsh::plain(&v["error"])) } else { Ok(v["result"].clone()) };
            }
        }
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Sends one message of the conversation. `on_text` gets the answer so far every time more of it arrives.
    pub fn ask(&mut self, content: Value, on_text: &mut dyn FnMut(&str)) -> Result<String, String> {
        self.settle();
        self.asked += 1;
        if let Some((id, _)) = &self.dsh {
            let (id, mut text) = (id.clone(), String::new());
            self.request("session/prompt", json!({"sessionId": id, "prompt": dsh::parts(&content)}), &mut |t| {
                text += t;
                on_text(&text);
            })?;
            if self.tool.is_some() && text.is_empty() {
                text = "(No report: he used up his commands.)".into();
            }
            return if text.is_empty() { Err("DeepSeek gave no answer.".into()) } else { Ok(text) };
        }
        let msg = json!({"type": "user", "message": {"role": "user", "content": content}});
        writeln!(self.stdin, "{msg}").and_then(|_| self.stdin.flush()).map_err(|_| self.why())?;
        let mut text = String::new();
        let mut heard = Instant::now();
        loop {
            if (self.stop)() {
                return Err(STOPPED.into());
            }
            if heard.elapsed() > self.patience {
                return Err("Claude took too long to answer.".into());
            }
            let line = match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(self.why()),
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let event = &v["event"];
            if let Some(t) = event["delta"]["text"].as_str() {
                text += t;
                on_text(&text);
                heard = Instant::now(); // The steps in on_text take time too.
            } else if event["type"] == "message_delta" && !text.is_empty() {
                self.owed = true;
                return Ok(text);
            } else if self.is_last(&v) {
                let r = v["result"].as_str().unwrap_or("").to_string();
                return if v["is_error"] == true || r.is_empty() {
                    Err(if r.is_empty() { "Claude gave no answer.".into() } else { r })
                } else {
                    Ok(r)
                };
            }
        }
    }

    /// Keeps the numbers a line brings. True for the last line of an answer.
    fn is_last(&self, v: &Value) -> bool {
        match v["type"].as_str() {
            Some("rate_limit_event") => {
                let w = &v["rate_limit_info"]["unifiedWindows"];
                if w.is_object() {
                    store::set_limits(w);
                }
                false
            }
            Some("result") => {
                let n = |k: &str| v["usage"][k].as_u64().unwrap_or(0);
                store::add_usage(n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens"), n("output_tokens"));
                true
            }
            _ => false,
        }
    }

    /// Reads what is left of the last answer.
    pub fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(3);
        while self.owed && Instant::now() < end {
            match self.lines.recv_timeout(Duration::from_millis(200)) {
                Ok(l) => self.owed = !serde_json::from_str(&l).is_ok_and(|v| self.is_last(&v)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.owed = false;
    }

    fn why(&self) -> String {
        std::thread::sleep(Duration::from_millis(100));
        let e = lock(&self.errors);
        let e = e.trim();
        let name = if self.dsh.is_some() { "DeepSeek Harness" } else { "Claude Code" };
        if e.is_empty() { format!("{name} stopped unexpectedly.") } else { format!("{name} stopped: {e}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks the real models about a picture. MEOW_PICTURE: a JPEG, MEOW_MODEL: whom to ask.
    #[test]
    #[ignore]
    fn answers_about_a_picture() {
        let picture = crate::screen::base64(&std::fs::read(std::env::var("MEOW_PICTURE").unwrap()).unwrap());
        store::set_model(&std::env::var("MEOW_MODEL").unwrap());
        let t = Instant::now();
        let mut c = Claude::start(&crate::agent::system()).unwrap();
        println!("{}: ready after {:.1} s", c.model, t.elapsed().as_secs_f32());
        let tasks = std::env::var("MEOW_TASKS").unwrap_or("open the rainy window video|search for jazz here|what is the third video called?|scroll down a bit and take a screenshot".into());
        for task in tasks.split('|') {
            let (t, mut first) = (Instant::now(), None);
            let content = json!([{"type": "text", "text": format!("TASK from the user: {task}\n\nScreenshot: 1280x720 pixels.\n<screen>\n</screen>")},
                {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": picture}}]);
            let a = c.ask(content, &mut |_| { first.get_or_insert(t.elapsed().as_secs_f32()); }).unwrap();
            println!("{task}: first {:.1} s, all {:.1} s\n    {a}", first.unwrap_or(0.), t.elapsed().as_secs_f32());
        }
        c.settle();
        let home = c._traces.as_ref().map(|t| t.0.clone());
        let t = Instant::now();
        drop(c);
        println!("ended in {} ms, traces left: {:?}", t.elapsed().as_millis(), home.map(|h| h.exists()));
        println!("{}", store::usage_answer());
    }
}
