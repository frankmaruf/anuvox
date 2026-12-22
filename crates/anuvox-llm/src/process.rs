//! Ending a Claude Code process so that nothing it started lives on and it tidies up after
//! itself. Ended by SIGKILL, Claude Code leaves its entry in the profile's list of running
//! sessions (`sessions/PID.json`, a key beside it, a socket in `/tmp/cc-socks`; seen on 2.1.353),
//! so it is let end by itself: an idle one when its input closes, a busy one on SIGTERM once the
//! commands it runs are ended. Either took about half a second. It runs each command in a
//! session of its own, outside its process group, so those are found among its descendants.
//! All of that is for Unix; elsewhere its input is closed and it is ended with its handle.
#![cfg_attr(not(unix), allow(dead_code, unused_variables))]

use std::time::{Duration, Instant};
use tokio::process::{Child, ChildStdin};

/// How long an idle Claude Code is given to end once its input is closed.
const CLOSE_WAIT: Duration = Duration::from_secs(2);
/// How long a busy Claude Code is given to end on SIGTERM.
const TERM_WAIT: Duration = Duration::from_secs(2);

/// As `end`, but the waiting is done on a thread of its own, for a process that nothing goes on
/// with: the caller does not wait the second or two it may take. The signals are sent at once,
/// so that Anuvox ending meanwhile never leaves Claude Code held still.
pub(crate) fn end_later(mut child: Child, mut stdin: Option<ChildStdin>, busy: bool) {
    let Some(ending) = begin(&mut child, &mut stdin, busy) else { return };
    drop(stdin);
    let (tx, rx) = std::sync::mpsc::channel::<(Child, Ending)>();
    match std::thread::Builder::new().name("claude-end".into()).spawn(move || {
        if let Ok((mut child, ending)) = rx.recv() {
            finish(&mut child, &ending);
        }
    }) {
        Ok(_) => drop(tx.send((child, ending))),
        Err(e) => {
            tracing::debug!("no thread to end Claude Code on: {e}");
            finish(&mut child, &ending);
        }
    }
}

/// Ends a Claude Code process that leads a process group of its own, with everything it
/// started. `busy`: it is answering, so it is not waited for. Takes up to `TERM_WAIT` or
/// `CLOSE_WAIT`; meanwhile the calling thread waits.
pub(crate) fn end(child: &mut Child, stdin: &mut Option<ChildStdin>, busy: bool) {
    if let Some(ending) = begin(child, stdin, busy) {
        finish(child, &ending);
    }
    *stdin = None;
}

/// What is known of a process being ended.
struct Ending {
    pid: i32,
    below: Vec<Process>,
    wait: Duration,
}

/// Asks Claude Code to end: a busy one is held still, the commands it runs are ended and it is
/// sent SIGTERM; an idle one has its input closed. Takes a few milliseconds.
fn begin(child: &mut Child, stdin: &mut Option<ChildStdin>, busy: bool) -> Option<Ending> {
    let pid = child.id().and_then(|p| i32::try_from(p).ok());
    let Some(pid) = pid.filter(|_| cfg!(unix)) else {
        *stdin = None;
        return None;
    };
    #[cfg(unix)]
    if busy {
        signal(-pid, libc::SIGSTOP); // held still, so that it starts nothing meanwhile
        let below = descendants(pid);
        for d in below.iter().filter(|d| d.group != pid) {
            // A group is ended whole only when its leader descends from Claude Code too.
            signal(if below.iter().any(|l| l.pid == d.group) { -d.group } else { d.pid }, libc::SIGKILL);
        }
        *stdin = None;
        signal(pid, libc::SIGTERM);
        signal(-pid, libc::SIGCONT);
        return Some(Ending { pid, below, wait: TERM_WAIT });
    }
    let below = descendants(pid);
    *stdin = None;
    Some(Ending { pid, below, wait: CLOSE_WAIT })
}

/// Waits for Claude Code to end, then ends at once what is left: what it started that lives on,
/// and itself if it did not end in time.
fn finish(child: &mut Child, e: &Ending) {
    wait(child, e.wait);
    if matches!(child.try_wait(), Ok(None)) {
        tracing::info!("Claude Code did not end in time; it is ended at once and stays in the profile's list of running sessions");
    }
    #[cfg(unix)]
    {
        for d in e.below.iter().filter(|d| d.alive()) {
            signal(if d.group == d.pid { -d.pid } else { d.pid }, libc::SIGKILL);
        }
        for d in processes().into_iter().filter(|d| d.group == e.pid) {
            signal(d.pid, libc::SIGKILL);
        }
    }
}

#[cfg(unix)]
fn signal(target: i32, sig: i32) {
    // Never 0, -1 or 1, which name this group, every process or init.
    if target.abs() > 1 {
        // SAFETY: a signal to a process found below Claude Code, or to a group one of them leads.
        unsafe { libc::kill(target, sig) };
    }
}

fn wait(child: &mut Child, most: Duration) {
    let since = Instant::now();
    while since.elapsed() < most && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A process, as `/proc` shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Process {
    pid: i32,
    parent: i32,
    group: i32,
    /// When it started, so that another process given the same number later is told apart.
    start: u64,
}

impl Process {
    /// From `/proc/PID/stat`; after the name, which may hold anything, come the state, the
    /// parent, the group and, nineteen fields after the state, the start.
    fn read(pid: i32) -> Option<Process> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let f: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        Some(Process { pid, parent: f.get(1)?.parse().ok()?, group: f.get(2)?.parse().ok()?, start: f.get(19)?.parse().ok()? })
    }

    fn alive(&self) -> bool {
        Process::read(self.pid).is_some_and(|now| now.start == self.start)
    }
}

/// Every process there is, where `/proc` shows them (Linux).
fn processes() -> Vec<Process> {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().and_then(|s| s.parse::<i32>().ok())).filter_map(Process::read).collect()
}

/// Every process descending from `root`.
fn descendants(root: i32) -> Vec<Process> {
    let all = processes();
    let (mut found, mut todo) = (vec![], vec![root]);
    while let Some(p) = todo.pop() {
        for d in all.iter().filter(|d| d.parent == p) {
            found.push(*d);
            todo.push(d.pid);
        }
    }
    found
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_process_and_its_descendants_are_found() {
        let me = Process::read(std::process::id() as i32).unwrap();
        assert!(me.alive() && me.parent > 0 && me.start > 0, "{me:?}");
        let mut child = std::process::Command::new("sleep").arg("5.4321").spawn().unwrap();
        let found = descendants(std::process::id() as i32);
        assert!(found.iter().any(|d| d.pid == child.id() as i32 && d.parent == me.pid), "{found:?}");
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!Process { pid: child.id() as i32, ..me }.alive());
    }
}
