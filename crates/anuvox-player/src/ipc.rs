//! mpv as a program of its own, with its own window, controlled over its JSON IPC.

use crate::transport::{Event, OPTIONS, Transport, event};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel},
    time::{Duration, Instant},
};

/// mpv answers at once unless it is busy opening something slow.
const ANSWER: Duration = Duration::from_secs(5);

pub struct MpvProcess {
    child: Child,
    to: Box<dyn Write + Send>,
    events: Receiver<Event>,
    answers: Receiver<(u64, Result<Value, String>)>,
    asked: u64,
}

#[cfg(unix)]
type Pipe = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Pipe = std::fs::File;

/// Starts mpv with one end of a private connection as its input. mpv quits when the
/// connection closes, so it cannot be left behind when Anuvox is killed.
#[cfg(unix)]
fn spawn(c: &mut Command) -> Result<(Child, Pipe)> {
    let (ours, theirs) = Pipe::pair()?;
    c.arg("--input-ipc-client=fd://0").stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)));
    Ok((c.spawn().context(MISSING)?, ours))
}

#[cfg(windows)]
fn spawn(c: &mut Command) -> Result<(Child, Pipe)> {
    let address = format!(r"\\.\pipe\anuvox-{}-{}", std::process::id(), std::time::UNIX_EPOCH.elapsed()?.as_nanos());
    let mut child = c.arg(format!("--input-ipc-server={address}")).stdin(Stdio::null()).spawn().context(MISSING)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(&address) {
            Ok(pipe) => return Ok((child, pipe)),
            Err(_) if child.try_wait()?.is_some() => bail!("mpv closed before it could be controlled"),
            Err(e) if Instant::now() > deadline => {
                child.kill().ok();
                return Err(e).context("mpv did not answer");
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

const MISSING: &str = "cannot start mpv. Is it installed?";

impl MpvProcess {
    /// `args` are added after Anuvox's own options and so can change them.
    pub fn start(args: &[String]) -> Result<MpvProcess> {
        let mut c = Command::new("mpv");
        c.args(OPTIONS.iter().map(|(k, v)| format!("--{k}={v}"))).args(["--input-terminal=no", "--msg-level=all=error,ffmpeg=fatal", "--term-osd=no"]).args(args);
        let (child, pipe) = spawn(&mut c)?;
        let (send_event, events) = channel();
        let (send_answer, answers) = channel();
        let from: Box<dyn Read + Send> = Box::new(pipe.try_clone()?);
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if let Some(e) = event(&v) {
                    send_event.send(e).ok();
                } else if let Some(id) = v["request_id"].as_u64().filter(|id| *id > 0) {
                    let answer = match v["error"].as_str() {
                        Some("success") => Ok(v["data"].clone()),
                        e => Err(e.unwrap_or("unknown error").to_string()),
                    };
                    send_answer.send((id, answer)).ok();
                }
            }
            send_event.send(Event::Closed).ok();
        });
        Ok(MpvProcess { child, to: Box::new(pipe), events, answers, asked: 0 })
    }

    fn ask(&mut self, command: Value) -> Result<Value> {
        self.asked += 1;
        let message = json!({"command": command, "request_id": self.asked});
        self.to.write_all(format!("{message}\n").as_bytes()).context("mpv has closed")?;
        let deadline = Instant::now() + ANSWER;
        loop {
            match self.answers.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((id, answer)) if id == self.asked => return answer.map_err(|e| anyhow::anyhow!("mpv: {e} ({command})")),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => bail!("mpv does not answer"),
                Err(RecvTimeoutError::Disconnected) => bail!("mpv has closed"),
            }
        }
    }
}

impl Transport for MpvProcess {
    fn command(&mut self, args: &[&str]) -> Result<()> {
        self.ask(json!(args)).map(drop)
    }
    fn set(&mut self, property: &str, value: Value) -> Result<()> {
        self.ask(json!(["set_property", property, value])).map(drop)
    }
    fn get(&mut self, property: &str) -> Result<Value> {
        self.ask(json!(["get_property", property]))
    }
    fn observe(&mut self, property: &str) -> Result<()> {
        self.ask(json!(["observe_property", 1, property])).map(drop)
    }
    fn listen(&mut self, level: &str) -> Result<()> {
        self.ask(json!(["request_log_messages", level])).map(drop)
    }
    fn next_event(&mut self) -> Option<Event> {
        match self.events.try_recv() {
            Ok(e) => Some(e),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Event::Closed),
        }
    }
    fn close(&mut self) {
        self.to.write_all(b"{\"command\":[\"quit\"]}\n").ok();
        let deadline = Instant::now() + Duration::from_secs(3);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() > deadline {
                self.child.kill().ok();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for MpvProcess {
    fn drop(&mut self) {
        self.close();
    }
}
