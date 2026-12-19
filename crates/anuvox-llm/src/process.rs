//! Ending a Claude Code process so that nothing it started lives on and it tidies up after
//! itself. Ended by SIGKILL, Claude Code leaves its entry in the profile's list of running
//! sessions (`sessions/PID.json`, a key beside it, a socket in `/tmp/cc-socks`; seen on 2.1.353),
//! so it is let end by itself: an idle one when its input closes, a busy one on SIGTERM once the
//! commands it runs are ended. Either took about half a second. It runs each command in a
//! session of its own, outside its process group, so those are found among its descendants.

use std::time::{Duration, Instant};
use tokio::process::{Child, ChildStdin};

/// How long an idle Claude Code is given to end once its input is closed.
const CLOSE_WAIT: Duration = Duration::from_secs(2);
/// How long a busy Claude Code is given to end on SIGTERM.
const TERM_WAIT: Duration = Duration::from_secs(1);

/// Ends a Claude Code process that leads a process group of its own, with everything it
/// started. `busy`: it is answering, so it is not waited for.
pub(crate) fn end(child: &mut Child, stdin: &mut Option<ChildStdin>, busy: bool) {
    #[cfg(unix)]
    if let Some(pid) = child.id().and_then(|p| i32::try_from(p).ok()) {
        let below;
        if busy {
            signal(-pid, libc::SIGSTOP); // held still, so that it starts nothing meanwhile
            below = descendants(pid);
            for d in below.iter().filter(|d| d.group != pid) {
                // A group is ended whole only when its leader descends from Claude Code too.
                signal(if below.iter().any(|l| l.pid == d.group) { -d.group } else { d.pid }, libc::SIGKILL);
            }
            *stdin = None;
            signal(pid, libc::SIGTERM);
            signal(-pid, libc::SIGCONT);
            wait(child, TERM_WAIT);
        } else {
            below = descendants(pid);
            *stdin = None;
            wait(child, CLOSE_WAIT);
        }
        // What is left: what it started that lives on, and itself if it did not end in time.
        for d in below.iter().filter(|d| d.alive()) {
            signal(if d.group == d.pid { -d.pid } else { d.pid }, libc::SIGKILL);
        }
        for d in processes().into_iter().filter(|d| d.group == pid) {
            signal(d.pid, libc::SIGKILL);
        }
    }
    *stdin = None;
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
