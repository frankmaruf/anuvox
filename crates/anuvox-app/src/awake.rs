//! Keeps the screen on while a film runs (FR-PLAY-022).

use std::sync::mpsc::{Sender, channel};

/// Asking the desktop can take a moment, so it happens on a thread of its own. The request
/// ends by itself when Anuvox ends, however that comes about.
pub fn start() -> Sender<bool> {
    let (send, wanted) = channel::<bool>();
    std::thread::spawn(move || {
        let mut held = None;
        while let Ok(on) = wanted.recv() {
            if !on {
                held = None;
            } else if held.is_none() {
                held = keepawake::Builder::default()
                    .display(true)
                    .idle(true)
                    .reason("Playing a film")
                    .app_name("Anuvox")
                    .app_reverse_domain("io.github.anuvox")
                    .create()
                    .map_err(|e| tracing::warn!("the screen may switch off: {e}"))
                    .ok();
            }
        }
    });
    send
}
