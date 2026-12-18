//! Concrete speech engines, each run as a child process so that an engine crash
//! can never take Anuvox down with it.

pub mod espeak;
pub mod speakers;
pub mod voice;
pub mod whisper;

use anyhow::{Result, anyhow};

/// The last lines of a program's error output: enough to see why it failed.
fn failure(name: &str, stderr: &[u8]) -> anyhow::Error {
    let text = String::from_utf8_lossy(stderr);
    let tail: Vec<&str> = text.lines().rev().filter(|l| !l.trim().is_empty()).take(4).collect();
    anyhow!("{name} failed: {}", tail.into_iter().rev().collect::<Vec<_>>().join(" | "))
}

async fn output(cmd: &mut tokio::process::Command, name: &str) -> Result<std::process::Output> {
    let out = cmd.stdin(std::process::Stdio::null()).kill_on_drop(true).output().await.map_err(|e| anyhow!("cannot start {name}: {e}"))?;
    if out.status.success() { Ok(out) } else { Err(failure(name, &out.stderr)) }
}
