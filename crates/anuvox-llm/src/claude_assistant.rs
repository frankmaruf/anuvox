//! The assistant through the installed Claude Code program (section 9.3): it answers with its
//! own login and tools, confined as S-3 measured (M0-results.md).
//!
//! - The profile's hooks, plugins, connectors and memory are left out (`--safe-mode`): with words
//!   from a film in the conversation, a connector that reaches out is a way out for them.
//! - The profile's settings files are not read either (`--setting-sources=`): `--safe-mode`
//!   still reads them (seen on 2.1.353), and an allow-rule there would let a tool past the relay.
//! - The process works in a folder of its own that holds only the film's transcript, since
//!   reading inside its folder asks nobody. Allowed folders are added by path only.
//! - Every allow-rule names a folder: an unscoped one lets the tool go anywhere (S-3 T5).
//! - Anything else a tool wants comes to Anuvox as a question (`can_use_tool`, the relay S-3
//!   proved), and is refused when nobody answers.
//!
//! Supported Claude Code versions: 2.1.346 (S-3) to 2.1.353 (flags checked 2026-12-18; every level,
//! a stop and going on tried with the real program on 2026-12-19: `examples/claude_real_check.rs`).
//! Unknown events and fields are ignored: the stream's format may grow.

use crate::{
    chat::{Answer, Backend, Decision, End, Event, Film, Risk, SYSTEM, Wish},
    claude_code::ClaudeCode,
};
use anuvox_core::chat::{Conversation, Role, Session};
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
};

/// A wish nobody answers in this time is refused.
const WAIT_FOR_DECISION: Duration = Duration::from_secs(300);
/// How long an idle Claude Code is given to end by itself once its input is closed (about half
/// a second was seen).
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// What Claude Code may do on its own (FR-SEC-002).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read the transcript and the allowed folders; nothing else, nothing asked.
    ReadOnly,
    /// Read the transcript and the allowed folders; anything else is asked.
    Ask,
    /// Also write in the allowed folders and run commands in a sandbox that reads only them,
    /// unless a transcript in the conversation makes those ask too (FR-SEC-003).
    Trusted,
}

pub struct ClaudeAssistant {
    claude: ClaudeCode,
    /// The profile's folder, or empty for Claude Code's own default.
    profile: String,
    access: Access,
    allowed: Vec<PathBuf>,
    guard: bool,
    /// The process's folder: the transcript and nothing else.
    work: PathBuf,
    running: Option<Running>,
    session: Option<String>,
    /// How many turns of the conversation the session holds.
    known: usize,
}

struct Running {
    child: Child,
    /// Closed to let Claude Code end by itself.
    stdin: Option<ChildStdin>,
    out: Lines<BufReader<ChildStdout>>,
}

impl Drop for Running {
    /// Ends Claude Code at once with everything it started, such as a command that still runs.
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.child.id().and_then(|p| i32::try_from(p).ok()) {
            end_all(pid);
        }
    }
}

impl Running {
    /// Ends an idle Claude Code by closing its input, which lets it tidy up after itself: ended
    /// by a signal, it leaves its entry in the profile's list of running sessions (seen on
    /// 2.1.353). What it started and leaves behind is ended after it; if it does not end in
    /// time, it is ended at once.
    fn close(mut self) {
        let pid = self.child.id().and_then(|p| i32::try_from(p).ok()).unwrap_or(0);
        let below = if pid > 0 { descendants(pid) } else { vec![] };
        self.stdin = None;
        let since = std::time::Instant::now();
        while since.elapsed() < CLOSE_WAIT {
            if !matches!(self.child.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        #[cfg(unix)]
        for d in below.iter().filter(|d| d.alive()) {
            // SAFETY: a process found below Claude Code, the same one still (by its start), or
            // the group it leads.
            unsafe { libc::kill(if d.group == d.pid { -d.pid } else { d.pid }, libc::SIGKILL) };
        }
    }
}

impl Drop for ClaudeAssistant {
    fn drop(&mut self) {
        if let Some(r) = self.running.take() {
            r.close();
        }
    }
}

/// Ends the process group `pid` leads and every process descending from it. Claude Code runs
/// each command in a session of its own (seen on 2.1.353), outside its group, so its
/// descendants are found while it is held still. A group is ended whole only when its leader
/// descends from `pid` too; any other descendant is ended alone.
#[cfg(unix)]
fn end_all(pid: i32) {
    // SAFETY: signals to the group this child leads, which holds Claude Code and nothing else.
    unsafe { libc::kill(-pid, libc::SIGSTOP) };
    let below = descendants(pid);
    let ids: std::collections::HashSet<i32> = below.iter().map(|d| d.pid).collect();
    for &Below { pid: p, group, .. } in &below {
        if group == pid || p <= 1 {
            continue;
        }
        let target = if ids.contains(&group) && group > 1 { -group } else { p };
        // SAFETY: a process found below Claude Code, or a group one of those leads.
        unsafe { libc::kill(target, libc::SIGKILL) };
    }
    // SAFETY: as above.
    unsafe { libc::kill(-pid, libc::SIGKILL) };
}

/// A process found below Claude Code.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Below {
    pid: i32,
    parent: i32,
    group: i32,
    /// When it started, so that another process given the same number later is told apart.
    start: u64,
}

impl Below {
    /// From `/proc/PID/stat`; after the name, which may hold anything, come the state, the
    /// parent, the group and, nineteen fields later, the start.
    fn read(pid: i32) -> Option<Below> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let f: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        Some(Below { pid, parent: f.get(1)?.parse().ok()?, group: f.get(2)?.parse().ok()?, start: f.get(19)?.parse().ok()? })
    }

    fn alive(&self) -> bool {
        Below::read(self.pid).is_some_and(|now| now.start == self.start)
    }
}

/// Every process descending from `root`.
#[cfg(target_os = "linux")]
fn descendants(root: i32) -> Vec<Below> {
    let all: Vec<Below> =
        std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().and_then(|s| s.parse::<i32>().ok())).filter_map(Below::read).collect();
    let (mut found, mut todo) = (vec![], vec![root]);
    while let Some(p) = todo.pop() {
        for d in all.iter().filter(|d| d.parent == p) {
            found.push(*d);
            todo.push(d.pid);
        }
    }
    found
}

#[cfg(not(target_os = "linux"))]
fn descendants(_: i32) -> Vec<Below> {
    vec![]
}

/// A new session id: a version 4 UUID from the time, the process and a count.
fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let seed = format!("{:?} {} {}", std::time::SystemTime::now(), std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let b = blake3::hash(seed.as_bytes());
    let mut b: [u8; 16] = b.as_bytes()[..16].try_into().expect("16 bytes");
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// A folder whose name an allow-rule can hold for certain. Spaces are proven against the real
/// program (2.1.353); commas, which separate the rules, and brackets, which close one, are not,
/// so such folders are not given to it.
pub fn plain_folder(dir: &Path) -> bool {
    !dir.display().to_string().contains([',', '(', ')'])
}

/// A folder as an allow-rule takes it: `//` before an absolute path.
fn rule(tool: &str, dir: &Path) -> String {
    format!("{tool}(/{}/**)", dir.display())
}

/// How dangerous a tool's wish is, and what it touches, in words.
fn wish(tool: &str, input: &Value) -> (Risk, String) {
    let field = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    match tool {
        "Read" | "Glob" | "Grep" | "LS" => (Risk::Read, [field("file_path"), field("path"), field("pattern")].into_iter().find(|s| !s.is_empty()).unwrap_or_default()),
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => (Risk::Write, [field("file_path"), field("notebook_path")].into_iter().find(|s| !s.is_empty()).unwrap_or_default()),
        "Bash" | "BashOutput" | "KillShell" => (Risk::Command, field("command")),
        "WebFetch" | "WebSearch" => (Risk::Network, [field("url"), field("query")].into_iter().find(|s| !s.is_empty()).unwrap_or_default()),
        _ => (Risk::Other, input.to_string().chars().take(200).collect()),
    }
}

/// What a running tool is shown as.
fn working(tool: &str, input: &Value) -> String {
    let (_, what) = wish(tool, input);
    let what = Path::new(&what).file_name().filter(|_| !what.contains(' ')).map_or(what.clone(), |n| n.to_string_lossy().into_owned());
    if what.is_empty() { tool.to_string() } else { format!("{tool}: {what}") }
}

impl ClaudeAssistant {
    pub fn new(claude: ClaudeCode, access: Access, allowed: Vec<PathBuf>, guard: bool, work: PathBuf) -> Self {
        let profile = claude.config_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
        let (allowed, refused): (Vec<PathBuf>, Vec<PathBuf>) = allowed.into_iter().partition(|d| plain_folder(d));
        for d in refused {
            tracing::warn!("{} is not given to Claude Code: its name has a comma or bracket", d.display());
        }
        ClaudeAssistant { claude, profile, access, allowed, guard, work, running: None, session: None, known: 0 }
    }

    /// Everything Claude Code is told, besides where the session is.
    pub fn flags(&self) -> Vec<String> {
        let mut f: Vec<String> =
            ["--print", "--verbose", "--input-format", "stream-json", "--output-format", "stream-json", "--include-partial-messages", "--safe-mode", "--setting-sources="]
                .map(String::from)
                .into();
        if !self.claude.model.is_empty() {
            f.extend(["--model".into(), self.claude.model.clone()]);
        }
        if !self.claude.effort.is_empty() {
            f.extend(["--effort".into(), self.claude.effort.clone()]);
        }
        f.extend(["--append-system-prompt".into(), format!("{SYSTEM} The transcript of the film so far is in transcript.txt in your working folder.")]);
        for dir in &self.allowed {
            f.extend(["--add-dir".into(), dir.display().to_string()]);
        }
        let reads = || self.allowed.iter().flat_map(|d| ["Read", "Glob", "Grep"].map(|t| rule(t, d))).collect::<Vec<_>>();
        match self.access {
            Access::ReadOnly => {
                f.extend(["--restricted", "--tools", "Read,Glob,Grep", "--permission-mode", "dontAsk", "--permission-prompts", "none"].map(String::from));
                let mut rules = reads();
                rules.extend(["Read", "Glob", "Grep"].map(|t| rule(t, &self.work)));
                f.extend(["--allowedTools".into(), rules.join(",")]);
            }
            Access::Ask | Access::Trusted => {
                f.extend(["--tools", "Read,Glob,Grep,Write,Edit,Bash,WebFetch,WebSearch", "--permission-mode", "default"].map(String::from));
                f.extend(["--permission-prompts", "host", "--permission-prompt-tool", "stdio"].map(String::from));
                let mut rules = reads();
                if self.access == Access::Trusted && !self.guard {
                    rules.extend(self.allowed.iter().flat_map(|d| ["Write", "Edit"].map(|t| rule(t, d))));
                }
                if !rules.is_empty() {
                    f.extend(["--allowedTools".into(), rules.join(",")]);
                }
                if self.access == Access::Trusted {
                    // Commands run in a sandbox that reads only the allowed folders (S-3 T6y to T6s).
                    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).display().to_string()).unwrap_or_default();
                    let deny: Vec<&str> = [home.as_str(), "/tmp", "/mnt", "/media", "/run"].into_iter().filter(|d| !d.is_empty()).collect();
                    let mut allow: Vec<String> = self.allowed.iter().map(|d| d.display().to_string()).collect();
                    allow.push(self.work.display().to_string());
                    let settings = json!({"sandbox": {"enabled": true, "autoAllowBashIfSandboxed": !self.guard, "allowUnsandboxedCommands": false,
                        "filesystem": {"denyRead": deny, "allowRead": allow}}});
                    f.extend(["--settings".into(), settings.to_string()]);
                }
            }
        }
        f
    }

    fn start(&self, session: &str, resume: bool) -> Result<Running> {
        std::fs::create_dir_all(&self.work)?;
        let mut command = self.claude.command();
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .current_dir(&self.work)
            .args(self.flags())
            .args([if resume { "--resume" } else { "--session-id" }, session])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("cannot start Claude Code at {}", self.claude.binary.display()))?;
        let (stdin, stdout) = (child.stdin.take().context("stdin")?, child.stdout.take().context("stdout")?);
        Ok(Running { child, stdin: Some(stdin), out: BufReader::new(stdout).lines() })
    }

    async fn send(r: &mut Running, line: Value) -> Result<()> {
        let stdin = r.stdin.as_mut().context("Claude Code's input is closed")?;
        stdin.write_all(format!("{line}\n").as_bytes()).await.context("Claude Code closed its input")?;
        Ok(stdin.flush().await?)
    }
}

#[async_trait]
impl Backend for ClaudeAssistant {
    fn id(&self) -> String {
        format!("claude-code:{}", if self.claude.model.is_empty() { "default" } else { &self.claude.model })
    }

    async fn answer(&mut self, conversation: &Conversation, film: &Film, events: &UnboundedSender<Event>, decisions: &mut UnboundedReceiver<(String, Decision)>) -> Result<Answer> {
        let Some(question) = conversation.question() else { bail!("there is no question to answer") };
        // The conversation's own session, if it was this profile's.
        if self.session.is_none()
            && let Some(s) = conversation.session.as_ref().filter(|s| s.profile == self.profile)
        {
            (self.session, self.known) = (Some(s.id.clone()), s.known);
        }
        let resume = self.session.is_some();
        let session = self.session.get_or_insert_with(new_id).clone();
        std::fs::create_dir_all(&self.work)?;
        std::fs::write(self.work.join("transcript.txt"), format!("{}\n{}\n", film.context(), film.transcript(0.0, film.position + 1.0)))?;
        // What the session does not hold yet goes with the question.
        let missed = &conversation.said[self.known.min(conversation.said.len() - 1)..conversation.said.len() - 1];
        let mut message = film.context();
        if !missed.is_empty() {
            message += "\nEarlier in this conversation, with another assistant:";
            for s in missed {
                message += &format!("\n{}: {}", if s.role == Role::User { "User" } else { "Assistant" }, s.text);
            }
            message += "\nNow:";
        }
        message = format!("{message}\n{question}");
        let mut r = match self.running.take() {
            Some(r) => r,
            None => self.start(&session, resume)?,
        };
        Self::send(&mut r, json!({"type": "user", "message": {"role": "user", "content": message}, "parent_tool_use_id": null})).await?;
        let mut text = String::new();
        loop {
            let Some(line) = r.out.next_line().await? else { bail!("Claude Code stopped before it answered") };
            let Ok(e) = serde_json::from_str::<Value>(&line) else { continue };
            match e["type"].as_str() {
                Some("stream_event") if e["event"]["delta"]["type"] == "text_delta" => {
                    if let Some(t) = e["event"]["delta"]["text"].as_str() {
                        text += t;
                        events.send(Event::Text(t.into())).ok();
                    }
                }
                Some("assistant") => {
                    for c in e["message"]["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "tool_use") {
                        events.send(Event::Working(working(c["name"].as_str().unwrap_or("a tool"), &c["input"]))).ok();
                    }
                }
                Some("control_request") if e["request"]["subtype"] == "can_use_tool" => {
                    let (id, req) = (e["request_id"].as_str().unwrap_or_default().to_string(), &e["request"]);
                    let tool = req["tool_name"].as_str().unwrap_or("a tool").to_string();
                    let (risk, what) = wish(&tool, &req["input"]);
                    // A tool of a kind Anuvox cannot describe is refused without asking.
                    let decided = if risk == Risk::Other {
                        events.send(Event::Working(format!("{tool} is not allowed"))).ok();
                        Decision::Deny
                    } else {
                        events.send(Event::Ask(Wish { id: id.clone(), tool, risk, what })).ok();
                        tokio::time::timeout(WAIT_FOR_DECISION, async {
                            while let Some((asked, d)) = decisions.recv().await {
                                if asked == id {
                                    return d;
                                }
                            }
                            Decision::Deny
                        })
                        .await
                        .unwrap_or(Decision::Deny)
                    };
                    let response = match decided {
                        Decision::Allow => json!({"behavior": "allow", "updatedInput": req["input"]}),
                        Decision::Deny => json!({"behavior": "deny", "message": "The user did not allow this."}),
                    };
                    Self::send(&mut r, json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": response}})).await?;
                }
                Some("control_request") => {
                    // A question Anuvox cannot answer: it is told so, and this answer ends, so that
                    // nothing waits for ever.
                    let (id, what) = (e["request_id"].as_str().unwrap_or_default().to_string(), e["request"]["subtype"].as_str().unwrap_or("unknown").to_string());
                    Self::send(&mut r, json!({"type": "control_response", "response": {"subtype": "error", "request_id": id, "error": format!("Anuvox does not handle {what}")}}))
                        .await
                        .ok();
                    bail!("Claude Code asked something Anuvox does not handle ({what})");
                }
                Some("result") => {
                    self.running = Some(r);
                    if let Some(id) = e["session_id"].as_str().filter(|id| !id.is_empty()) {
                        self.session = Some(id.into());
                    }
                    if e["is_error"].as_bool() != Some(false) {
                        let errors = e["errors"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; "));
                        let why = e["result"]
                            .as_str()
                            .map(String::from)
                            .or(errors)
                            .filter(|w| !w.is_empty())
                            .unwrap_or_else(|| e["subtype"].as_str().unwrap_or("no reason given").into());
                        if let Some(r) = self.running.take() {
                            r.close();
                        }
                        bail!("Claude Code: {why}");
                    }
                    self.known = conversation.said.len() + 1;
                    let end = match e["stop_reason"].as_str() {
                        Some("refusal") => End::Refused(None),
                        Some("max_tokens") => End::CutOff,
                        _ => End::Answered,
                    };
                    return Ok(Answer { text: e["result"].as_str().map_or(text, String::from), end });
                }
                _ => {}
            }
        }
    }

    fn session(&self) -> Option<Session> {
        self.session.as_ref().map(|id| Session { profile: self.profile.clone(), id: id.clone(), known: self.known })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude() -> ClaudeCode {
        ClaudeCode { binary: "claude".into(), config_dir: Some("/p".into()), model: "sonnet".into(), effort: String::new() }
    }

    #[test]
    fn every_rule_names_a_folder_and_nothing_inherits_the_profile() {
        let allowed = vec![PathBuf::from("/films/notes")];
        for access in [Access::ReadOnly, Access::Ask, Access::Trusted] {
            for guard in [true, false] {
                let f = ClaudeAssistant::new(claude(), access, allowed.clone(), guard, "/w".into()).flags();
                assert!(f.contains(&"--safe-mode".to_string()) && f.contains(&"--setting-sources=".to_string()), "{access:?}");
                let rules = f.iter().position(|x| x == "--allowedTools").map(|i| f[i + 1].clone()).unwrap_or_default();
                assert!(rules.split(',').filter(|r| !r.is_empty()).all(|r| r.ends_with("/**)") && r.contains("(//")), "{access:?}: {rules}");
                let mode = &f[f.iter().position(|x| x == "--permission-mode").unwrap() + 1];
                match access {
                    Access::ReadOnly => assert!(mode == "dontAsk" && f.contains(&"--restricted".into()) && !rules.contains("Write")),
                    _ => assert!(mode == "default" && f.contains(&"stdio".into())),
                }
                // A transcript in the conversation keeps writing and commands asking.
                assert_eq!(rules.contains("Write"), access == Access::Trusted && !guard, "{access:?} {guard}");
                if access == Access::Trusted {
                    let s = &f[f.iter().position(|x| x == "--settings").unwrap() + 1];
                    assert!(s.contains("\"allowUnsandboxedCommands\":false") && s.contains("\"/run\""), "{s}");
                    assert_eq!(s.contains("\"autoAllowBashIfSandboxed\":true"), !guard);
                }
            }
        }
        let odd = ClaudeAssistant::new(claude(), Access::Ask, vec!["/films/My Films".into(), "/a,b".into(), "/c (2)".into(), "/ok".into()], true, "/w".into()).flags();
        assert!(odd.contains(&"/ok".to_string()) && odd.contains(&"/films/My Films".to_string()), "{odd:?}");
        assert!(!odd.iter().any(|f| f.contains("/a,b") || f.contains("/c (2)")), "{odd:?}");
        let id = new_id();
        assert!(id.len() == 36 && id.as_bytes()[14] == b'4' && id != new_id(), "{id}");
        assert_eq!(wish("Bash", &json!({"command": "rm -rf /"})), (Risk::Command, "rm -rf /".into()));
        assert_eq!(working("Read", &json!({"file_path": "/w/transcript.txt"})), "Read: transcript.txt");
    }
}
