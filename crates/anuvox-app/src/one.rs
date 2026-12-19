//! One window (FR-PLAY-035): a film opened from the file manager or a link while Anuvox is open
//! plays in the window that is there, when the settings say so. The window listens on a socket
//! named after its data folder, so that an Anuvox with other data (a test, a walk-through) is
//! never handed someone else's film.

use anuvox_core::config::Dirs;
use anuvox_player::control::Command;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::mpsc::Sender,
    time::Duration,
};

/// What this start of Anuvox is to do.
pub enum Start {
    /// Open a window; the listener, where films from later starts arrive.
    Window(Option<(UnixListener, PathBuf)>),
    /// The window that is open took the films; nothing more to do.
    HandedOver,
}

use anuvox_core::config::window_socket as socket;

/// Paths as the window can read them from another folder; links as they are.
fn absolute(items: &[String]) -> Vec<String> {
    items.iter().map(|i| if i.contains("://") { i.clone() } else { std::path::absolute(i).map_or_else(|_| i.clone(), |p| p.display().to_string()) }).collect()
}

/// Hands the films to the window that is open, or makes this start the window that listens.
pub fn start(dirs: &Dirs, items: &[String]) -> Start {
    let Some(path) = socket(dirs) else { return Start::Window(None) };
    match UnixStream::connect(&path) {
        Ok(stream) => {
            if hand_over(stream, items).is_ok() {
                return Start::HandedOver;
            }
            tracing::info!("the open window did not answer; this one opens");
        }
        // Nobody listens: a socket left by an Anuvox that was killed.
        Err(_) if path.exists() => drop(std::fs::remove_file(&path)),
        Err(_) => {}
    }
    match UnixListener::bind(&path) {
        Ok(l) => Start::Window(Some((l, path))),
        Err(e) => {
            tracing::info!("films opened later open windows of their own: {e}");
            Start::Window(None)
        }
    }
}

fn hand_over(mut stream: UnixStream, items: &[String]) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    writeln!(stream, "{}", serde_json::json!({ "items": absolute(items) }))?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    if answer.trim() == "ok" { Ok(()) } else { Err(std::io::Error::other("no answer")) }
}

/// Takes films from later starts, beside the window, and has them played; `shown` brings the
/// window forward.
pub fn listen(listener: UnixListener, send: Sender<Command>, shown: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("one-window".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let items: Vec<String> = serde_json::from_str::<serde_json::Value>(&line)
                    .ok()
                    .and_then(|v| v["items"].as_array().map(|a| a.iter().filter_map(|i| i.as_str().map(String::from)).collect()))
                    .unwrap_or_default();
                if !items.is_empty() && send.send(Command::Open { items, add: false }).is_err() {
                    return; // the player has ended
                }
                shown();
                (&stream).write_all(b"ok\n").ok();
            }
        })
        .map_err(|e| tracing::warn!("films opened later open windows of their own: {e}"))
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_hands_its_films_to_the_window_with_the_same_data_only() {
        let t = tempfile::tempdir().unwrap();
        // SAFETY: tests of this module only, which read it on this thread.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", t.path()) };
        let dirs = |d: &str| Dirs { config: t.path().join(d), data: t.path().join(d), cache: t.path().join(d) };
        let Start::Window(Some((listener, path))) = start(&dirs("mine"), &[]) else { panic!("the first start opens the window") };
        let (send, films) = std::sync::mpsc::channel();
        let (raise, raised) = std::sync::mpsc::channel();
        listen(listener, send, move || {
            raise.send(()).ok();
        });
        let film = t.path().join("film.mkv");
        assert!(matches!(start(&dirs("mine"), &[film.display().to_string(), "https://example.org/v".into()]), Start::HandedOver));
        match films.recv_timeout(Duration::from_secs(3)).unwrap() {
            Command::Open { items, add: false } => assert_eq!(items, [film.display().to_string(), "https://example.org/v".to_string()]),
            other => panic!("{other:?}"),
        }
        raised.recv_timeout(Duration::from_secs(3)).unwrap();
        // Other data: a window of its own.
        assert!(matches!(start(&dirs("other"), &[]), Start::Window(Some(_))));
        // A socket left by a killed Anuvox does not keep the next one from listening.
        drop(films);
        let stale = socket(&dirs("gone")).unwrap();
        drop(UnixListener::bind(&stale).unwrap());
        assert!(stale.exists());
        assert!(matches!(start(&dirs("gone"), &[]), Start::Window(Some(_))));
        assert!(path.exists());
    }
}
