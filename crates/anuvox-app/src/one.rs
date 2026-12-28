//! Films opened from the file manager or a link while Anuvox is open (FR-PLAY-035). They get a
//! window of their own while a film plays, or take its place when the settings say so; a window
//! without a film is always used. Every window listens on a socket named after its data folder,
//! so that an Anuvox with other data (a test, a walk-through) is never handed someone else's film.

use anuvox_core::config::{Dirs, window_socket, window_sockets};
use anuvox_player::control::Command;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc::Sender},
    time::{Duration, Instant},
};

/// What this start of Anuvox is to do.
pub enum Start {
    /// Open a window; the listener, where films from later starts arrive.
    Window(Option<(UnixListener, PathBuf)>),
    /// A window that is open took the films; nothing more to do.
    HandedOver,
}

/// Whether the window has a film, for the thread that listens.
#[derive(Clone, Default)]
pub struct Busy(Arc<Mutex<(bool, Option<Instant>)>>);

impl Busy {
    fn inside(&self) -> std::sync::MutexGuard<'_, (bool, Option<Instant>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The player says whether a film is open.
    pub fn film(&self, open: bool) {
        self.inside().0 = open;
    }

    /// A film was handed to the player, which will say so only in a moment.
    pub fn coming(&self) {
        self.inside().1 = Some(Instant::now());
    }

    fn is(&self) -> bool {
        let (open, coming) = *self.inside();
        open || coming.is_some_and(|t| t.elapsed() < Duration::from_secs(10))
    }
}

/// Paths as the window can read them from another folder; links as they are.
fn absolute(items: &[String]) -> Vec<String> {
    items.iter().map(|i| if i.contains("://") { i.clone() } else { std::path::absolute(i).map_or_else(|_| i.clone(), |p| p.display().to_string()) }).collect()
}

/// Hands the films to a window that is open and may take them, or makes this start a window that
/// listens. `replace`: also a window where a film plays may.
pub fn start(dirs: &Dirs, items: &[String], replace: bool) -> Start {
    let Some(own) = window_socket(dirs) else { return Start::Window(None) };
    for path in window_sockets(dirs) {
        match UnixStream::connect(&path) {
            Ok(stream) => match hand_over(stream, items, replace) {
                Ok(true) => return Start::HandedOver,
                Ok(false) => {}
                Err(e) => tracing::info!("an open window did not answer: {e}"),
            },
            // Nobody listens: a socket left by an Anuvox that was killed.
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => drop(std::fs::remove_file(&path)),
            Err(e) => tracing::info!("{}: {e}", path.display()),
        }
    }
    match UnixListener::bind(&own) {
        Ok(l) => Start::Window(Some((l, own))),
        Err(e) => {
            tracing::info!("films opened later open windows of their own: {e}");
            Start::Window(None)
        }
    }
}

/// Whether the window took them.
fn hand_over(mut stream: UnixStream, items: &[String], replace: bool) -> std::io::Result<bool> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    // A window of version 0.1.11 or older reads only "items", and would replace its film.
    let films = if replace { "items" } else { "items_if_free" };
    writeln!(stream, "{}", serde_json::json!({ films: absolute(items) }))?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    match answer.trim() {
        "ok" => Ok(true),
        "busy" => Ok(false),
        _ => Err(std::io::Error::other("no answer")),
    }
}

/// Takes films from later starts, beside the window, and has them played; `shown` brings the
/// window forward.
pub fn listen(listener: UnixListener, send: Sender<Command>, busy: Busy, shown: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("one-window".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                // Nothing is said by those who only want to know whether a window is open.
                if !reader.read_line(&mut line).is_ok_and(|n| n > 0) {
                    continue;
                }
                let said = serde_json::from_str::<serde_json::Value>(&line).unwrap_or_default();
                if said.get("items").is_none() && busy.is() {
                    (&stream).write_all(b"busy\n").ok();
                    continue;
                }
                let films = said["items"].as_array().or(said["items_if_free"].as_array());
                let items: Vec<String> = films.into_iter().flatten().filter_map(|i| i.as_str().map(String::from)).collect();
                if !items.is_empty() {
                    busy.coming();
                    if send.send(Command::Open { items, add: false }).is_err() {
                        return; // the player has ended
                    }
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
    use anuvox_core::config::window_open;

    #[test]
    fn films_go_to_a_free_window_or_replace_one_when_asked() {
        let t = tempfile::tempdir().unwrap();
        // SAFETY: tests of this module only, which read it on this thread.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", t.path()) };
        let dirs = |d: &str| Dirs { config: t.path().join(d), data: t.path().join(d), cache: t.path().join(d) };
        let mine = dirs("mine");
        assert!(!window_open(&mine));
        let Start::Window(Some((listener, path))) = start(&mine, &[], false) else { panic!("the first start opens the window") };
        let (send, films) = std::sync::mpsc::channel();
        let (raise, raised) = std::sync::mpsc::channel();
        let busy = Busy::default();
        listen(listener, send, busy.clone(), move || {
            raise.send(()).ok();
        });
        let film = t.path().join("film.mkv").display().to_string();
        let items = [film.clone(), "https://example.org/v".to_string()];
        let taken = || match films.recv_timeout(Duration::from_secs(3)).unwrap() {
            Command::Open { items, add: false } => items,
            other => panic!("{other:?}"),
        };
        // Asking whether a window is open brings none forward.
        assert!(window_open(&mine));
        assert!(raised.recv_timeout(Duration::from_millis(200)).is_err());

        assert!(matches!(start(&mine, &items, false), Start::HandedOver), "it has no film");
        assert_eq!(taken(), items);
        raised.recv_timeout(Duration::from_secs(3)).unwrap();
        // The next film a moment later, before the player has said anything. In this test the
        // new window's name is taken by the first, which is of the same process.
        assert!(matches!(start(&mine, &items, false), Start::Window(_)), "it is about to play");
        busy.film(true);
        busy.inside().1 = None;
        assert!(matches!(start(&mine, &items, false), Start::Window(_)), "it plays");
        assert!(films.try_recv().is_err() && raised.try_recv().is_err(), "and is left alone");
        assert!(matches!(start(&mine, &items, true), Start::HandedOver), "asked to replace it");
        assert_eq!(taken(), items);
        busy.film(false);
        busy.inside().1 = None;
        assert!(matches!(start(&mine, &items, false), Start::HandedOver), "its film was closed");

        // Other data: a window of its own.
        assert!(matches!(start(&dirs("other"), &[], true), Start::Window(Some(_))));
        // A socket left by a killed Anuvox does not keep the next one from listening.
        let stale = window_socket(&dirs("gone")).unwrap();
        drop(UnixListener::bind(&stale).unwrap());
        assert!(stale.exists() && !window_open(&dirs("gone")));
        assert!(matches!(start(&dirs("gone"), &[], false), Start::Window(Some(_))));
        assert!(path.exists());
    }
}
