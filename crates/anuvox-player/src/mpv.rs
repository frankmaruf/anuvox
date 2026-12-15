//! mpv as a child process, controlled over its JSON IPC.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant},
};

const POSITION: u64 = 1;

#[derive(Debug, PartialEq)]
pub enum Event {
    Position(f64, Instant),
    Pause(bool),
    Speed(f64),
    Seek,
    Closed,
}

pub struct Mpv {
    child: Child,
    to: Box<dyn Write + Send>,
    events: Receiver<Event>,
    _dir: tempfile::TempDir,
}

#[cfg(unix)]
type Pipe = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Pipe = std::fs::File;

#[cfg(unix)]
fn address(dir: &Path) -> String {
    dir.join("mpv.sock").to_string_lossy().into_owned()
}
#[cfg(windows)]
fn address(dir: &Path) -> String {
    format!(r"\\.\pipe\{}", dir.file_name().unwrap_or_default().to_string_lossy())
}
#[cfg(unix)]
fn connect(address: &str) -> std::io::Result<Pipe> {
    Pipe::connect(address)
}
#[cfg(windows)]
fn connect(address: &str) -> std::io::Result<Pipe> {
    std::fs::OpenOptions::new().read(true).write(true).open(address)
}

fn parse(line: &str, seen: Instant) -> Option<Event> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["request_id"].as_u64() == Some(POSITION) {
        return v["data"].as_f64().map(|p| Event::Position(p, seen));
    }
    match (v["event"].as_str()?, v["name"].as_str()) {
        ("property-change", Some("pause")) => v["data"].as_bool().map(Event::Pause),
        ("property-change", Some("speed")) => v["data"].as_f64().map(Event::Speed),
        ("seek", _) => Some(Event::Seek),
        ("shutdown", _) => Some(Event::Closed),
        _ => None,
    }
}

impl Mpv {
    pub fn start(media: &Path, device: Option<&str>, args: &[String]) -> Result<Mpv> {
        let dir = tempfile::Builder::new().prefix("anuvox-").tempdir()?;
        let address = address(dir.path());
        let mut c = Command::new("mpv");
        c.arg(format!("--input-ipc-server={address}"));
        // The dub pitch and timing are only right when mpv does not gain its own way.
        c.args(["--volume-gain=0", "--force-window=yes"]);
        if let Some(d) = device {
            c.arg(format!("--audio-device=pulse/{d}"));
        }
        let mut child = c.args(args).arg("--").arg(media).stdin(Stdio::null()).spawn().context("cannot start mpv. Is it installed?")?;

        let deadline = Instant::now() + Duration::from_secs(10);
        let pipe = loop {
            match connect(&address) {
                Ok(p) => break p,
                Err(_) if child.try_wait()?.is_some() => bail!("mpv closed before it could be controlled"),
                Err(e) if Instant::now() > deadline => {
                    child.kill().ok();
                    return Err(e).context("mpv did not answer");
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let (send, events) = channel();
        let from: Box<dyn Read + Send> = Box::new(pipe.try_clone()?);
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                let Some(event) = parse(&line, Instant::now()) else { continue };
                if send.send(event).is_err() {
                    return;
                }
            }
            send.send(Event::Closed).ok();
        });
        let mut mpv = Mpv { child, to: Box::new(pipe), events, _dir: dir };
        mpv.command(json!(["observe_property", 2, "pause"]))?;
        mpv.command(json!(["observe_property", 3, "speed"]))?;
        Ok(mpv)
    }

    fn send(&mut self, v: Value) -> Result<()> {
        // A write fails only when mpv is closing; the reader reports that as an event.
        self.to.write_all(format!("{v}\n").as_bytes()).ok();
        Ok(())
    }

    fn command(&mut self, command: Value) -> Result<()> {
        self.send(json!({ "command": command }))
    }

    /// Asks for the position of the sound being heard; the answer arrives as an event.
    pub fn ask_position(&mut self) -> Result<()> {
        self.send(json!({"command": ["get_property", "audio-pts"], "request_id": POSITION}))
    }

    pub fn set_gain(&mut self, db: f64) -> Result<()> {
        self.command(json!(["set_property", "volume-gain", db]))
    }

    pub fn show_text(&mut self, text: &str) -> Result<()> {
        self.command(json!(["show-text", text, 3000]))
    }

    pub fn next_event(&mut self) -> Option<Event> {
        match self.events.try_recv() {
            Ok(e) => Some(e),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Event::Closed),
        }
    }

    pub fn finish(&mut self) -> Result<()> {
        let status = self.child.wait()?;
        // 4 means mpv was asked to quit by a signal, which is a normal way to stop.
        if status.success() || status.code() == Some(4) { Ok(()) } else { bail!("mpv ended with an error ({status})") }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.child.kill().ok();
            self.child.wait().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_mpv() {
        let t = Instant::now();
        assert_eq!(parse(r#"{"data":12.5,"request_id":1,"error":"success"}"#, t), Some(Event::Position(12.5, t)));
        assert_eq!(parse(r#"{"request_id":1,"error":"property unavailable"}"#, t), None);
        assert_eq!(parse(r#"{"event":"property-change","id":2,"name":"pause","data":true}"#, t), Some(Event::Pause(true)));
        assert_eq!(parse(r#"{"event":"seek"}"#, t), Some(Event::Seek));
        assert_eq!(parse(r#"{"event":"brand-new"}"#, t), None);
        assert_eq!(parse("garbage", t), None);
    }
}
