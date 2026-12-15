//! The last part of the Slint gate (requirements 8.3): does the embedded picture play on the
//! owner's Windows computer? Started without arguments it runs every test in a child process of
//! its own, so that a crash of one is a line in the report and not the end, and writes
//! `results/report.txt` beside the program. It runs on Linux too, to test the test.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod plain;
mod window;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Seconds from the start of playback.
pub const SEEK_AT: f64 = 15.0;
pub const SEEK_TO: f64 = 5.0;
pub const END_AT: f64 = 30.0;
const CLIPS: [(&str, &str); 2] = [("film", "720p film"), ("uhd", "4K HEVC")];

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = std::env::current_exe()?.parent().context("no folder")?.to_path_buf();
    let results = home.join("results");
    std::fs::create_dir_all(&results)?;
    let clip = |name: &str| home.join(format!("{name}.mkv"));
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => all(&results),
        [kind @ ("plain" | "opengl"), name, told] => plain::run(&clip(name), &results.join(format!("{kind}-{name}.log")), told, kind == "opengl").map(|v| println!("{v}")),
        ["window", name, told] => window::run(&clip(name), &results.join(format!("window-{name}.log")), told, Some(&results.join(format!("window-{name}.png")))),
        ["free", told] => window::run(&clip("film"), &results.join("free.log"), told, None),
        _ => anyhow::bail!("start it without arguments"),
    }
}

/// Set to test the test: the last window then resizes and closes by itself.
pub fn alone() -> bool {
    std::env::var_os("ANUVOX_TEST_ALONE").is_some()
}

fn all(results: &Path) -> Result<()> {
    let mut found = Vec::new();
    for (n, (clip, kind)) in CLIPS.iter().flat_map(|(clip, _)| ["plain", "opengl", "window"].map(|kind| (clip, kind))).enumerate() {
        found.push(stage(&[kind, clip, &format!("Test {} of 6. Nothing to do, about 35 seconds", n + 1)], 90));
    }
    let (text, verdict) = report(&found);
    let file = results.join("report.txt");
    let save = |text: &str| std::fs::write(&file, if cfg!(windows) { text.replace('\n', "\r\n") } else { text.into() });
    save(&text)?;
    let last = stage(&["free", &format!("{verdict}. Now you: pull a corner of the window, press F, then close it")], 3600);
    save(&format!("{text}\nWindow tried by hand: {last}\n"))?;
    #[cfg(windows)]
    if !alone() {
        Command::new("notepad.exe").arg(&file).spawn()?;
    }
    Ok(())
}

/// Runs one test as its own process. What it printed, or why there is nothing.
fn stage(args: &[&str], seconds: u64) -> Value {
    let run = || -> Result<Value> {
        let mut child = Command::new(std::env::current_exe()?).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let (mut out, mut err) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
        let (out, err) = (
            std::thread::spawn(move || { let mut s = Vec::new(); out.read_to_end(&mut s).ok(); s }),
            std::thread::spawn(move || { let mut s = Vec::new(); err.read_to_end(&mut s).ok(); s }),
        );
        let started = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait()? {
                break s.to_string();
            }
            if started.elapsed() > Duration::from_secs(seconds) {
                child.kill()?;
                child.wait()?;
                break format!("stopped after {seconds} s without an answer");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let text = |t: std::thread::JoinHandle<Vec<u8>>| String::from_utf8_lossy(&t.join().unwrap_or_default()).trim().to_string();
        let (out, err) = (text(out), text(err));
        Ok(out.lines().last().and_then(|l| serde_json::from_str(l).ok()).unwrap_or_else(|| json!({ "failed": format!("{status}; {err}") })))
    };
    run().unwrap_or_else(|e| json!({ "failed": format!("{e:#}") }))
}

fn report(found: &[Value]) -> (String, &'static str) {
    let (mut s, mut passed) = (String::new(), true);
    let computer = |k: &str| std::env::var(k).unwrap_or_default();
    let version = if cfg!(windows) { Command::new("cmd").args(["/c", "ver"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default() } else { "Linux".into() };
    writeln!(s, "Anuvox Windows test, 1\n{version}\n{} ({} threads)\n", computer("PROCESSOR_IDENTIFIER"), computer("NUMBER_OF_PROCESSORS")).ok();
    writeln!(s, "Rule, fixed before the test: both clips show a picture in Anuvox's kind of window, and").ok();
    writeln!(s, "lose no more pictures in steady playback than mpv alone does on the same computer.").ok();
    writeln!(s, "mpv alone on OpenGL decides nothing. It shows where a loss comes from: OpenGL or the window.\n").ok();
    for ((_, name), pair) in CLIPS.iter().zip(found.chunks(3)) {
        let (plain, opengl, window) = (&pair[0], &pair[1], &pair[2]);
        let steady = |v: &Value| v["drops_steady"].as_i64();
        let problem = if let Some(why) = window["failed"].as_str() {
            Some(format!("the window failed: {why}"))
        } else if window["picture"] != true {
            Some("no picture".into())
        } else if steady(window).unwrap_or(i64::MAX) > steady(plain).unwrap_or(0) {
            Some(format!("lost {} pictures, mpv alone {}", window["drops_steady"], plain["drops_steady"]))
        } else if plain["failed"].is_string() {
            Some("nothing to compare with: mpv alone failed".into())
        } else {
            None
        };
        passed &= problem.is_none();
        writeln!(s, "{name}: {}", problem.map_or("PASS".into(), |p| format!("LOOK: {p}"))).ok();
        writeln!(s, "  mpv alone:            {plain}\n  mpv alone, on OpenGL: {opengl}\n  window:               {window}\n").ok();
    }
    let verdict = if passed { "Result: PASS" } else { "Result: LOOK at the report" };
    writeln!(s, "{verdict}").ok();
    (s, verdict)
}

/// Counts lost pictures by phase: mpv starts counting again after every seek.
#[derive(Default)]
pub struct Drops {
    last: i64,
    start: i64,
    seek: i64,
    steady: i64,
}

impl Drops {
    pub fn sample(&mut self, at: f64, count: i64) {
        let new = if count >= self.last { count - self.last } else { count };
        self.last = count;
        match at {
            t if t <= 5.0 => self.start += new,
            t if (SEEK_AT..SEEK_AT + 3.0).contains(&t) => self.seek += new,
            _ => self.steady += new,
        }
    }

    pub fn write(&self, to: &mut Value) {
        (to["drops_start"], to["drops_seek"], to["drops_steady"]) = (json!(self.start), json!(self.seek), json!(self.steady));
    }
}

pub fn mpv(log: &Path, options: &[(&str, &str)]) -> Result<libmpv2::Mpv> {
    let log: PathBuf = log.into();
    libmpv2::Mpv::with_initializer(|i| {
        for (k, v) in [("hwdec", "auto-safe"), ("ao", "null"), ("loop-file", "inf"), ("pause", "yes"), ("msg-level", "all=v")].iter().chain(options) {
            i.set_property(*k, *v)?;
        }
        i.set_property("log-file", log.to_string_lossy().as_ref())
    })
    .map_err(|e| anyhow::anyhow!("mpv does not start: {e}"))
}

pub fn facts(m: &libmpv2::Mpv) -> Value {
    let text = |k: &str| m.get_property::<String>(k).unwrap_or_default();
    json!({
        "decoder": text("hwdec-current"), "codec": text("video-codec"), "size": format!("{}x{}", text("video-params/w"), text("video-params/h")),
        "fps": text("estimated-vf-fps"), "display_fps": text("display-fps"), "output": format!("{} {}", text("current-vo"), text("current-gpu-context")),
        "lost_by_decoder": m.get_property::<i64>("decoder-frame-drop-count").unwrap_or(-1), "mpv": text("mpv-version"),
    })
}
