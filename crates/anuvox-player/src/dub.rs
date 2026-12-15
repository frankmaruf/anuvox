//! A dub while it plays: its sound, and how far the original steps back.

use crate::{
    clock::Clock,
    control::Mode,
    output::{self, Gain, Track},
};
use anuvox_core::{config::DubConfig, mix, prepare::Dub};
use anyhow::Result;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::{Duration, Instant},
};

/// mpv applies a change of level to sound it has not yet written out, so it is asked early.
const LEAD: f64 = 0.12;

/// mpv's volume curve: 50 % sounds half as loud, which is an eighth of the amplitude.
pub fn loudness(volume: f64, muted: bool) -> f32 {
    if muted { 0.0 } else { (volume / 100.0).max(0.0).powi(3) as f32 }
}

enum Sound {
    Loading(Receiver<Result<Track>>),
    Ready(Arc<Track>),
}

pub struct Voice {
    sound: Sound,
    spans: Vec<(f64, f64)>,
    pub clock: Arc<Mutex<Clock>>,
    gain: Arc<Gain>,
    stream: Option<cpal::Stream>,
    device: Option<String>,
    failed: Arc<AtomicBool>,
    retry: Instant,
    /// Level of the original under a line, in the modes `Dub` and `Mixed`.
    pub levels: (f32, f32),
    /// A line is being spoken at this moment.
    pub speaking: bool,
    /// Without a real output, as in tests.
    silent: bool,
}

impl Voice {
    /// Reads the clips in the background: a long film has well over a thousand.
    pub fn load(dub: Dub, folder: PathBuf, config: &DubConfig, device: Option<String>, silent: bool) -> Voice {
        let (send, receive) = channel();
        let offset = f64::from(config.offset_ms) / 1000.0;
        std::thread::spawn(move || {
            let clips = dub.clips(&folder).map(|c| Track::new(c.into_iter().map(|(at, a)| (at + offset, a)).collect()));
            send.send(clips).ok();
        });
        Voice {
            sound: Sound::Loading(receive),
            spans: vec![],
            clock: Arc::default(),
            gain: Arc::default(),
            stream: None,
            device,
            failed: Arc::default(),
            retry: Instant::now(),
            levels: (config.duck_level, config.mixed_level),
            speaking: false,
            silent,
        }
    }

    fn clock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sends the voice to another output.
    pub fn use_device(&mut self, device: Option<String>) {
        self.device = device;
        self.stream = None;
        self.retry = Instant::now();
    }

    /// Keeps the sound going and returns the level for the original, 0.0 to 1.0.
    pub fn tick(&mut self, mode: Mode, volume: f64, muted: bool) -> Result<f32> {
        if let Sound::Loading(r) = &self.sound {
            match r.try_recv() {
                Ok(track) => {
                    let track = track?;
                    self.spans = mix::duck_spans(track.spans());
                    self.sound = Sound::Ready(Arc::new(track));
                }
                Err(TryRecvError::Empty) => return Ok(1.0),
                Err(TryRecvError::Disconnected) => anyhow::bail!("the dub could not be read"),
            }
        }
        let Sound::Ready(track) = &self.sound else { return Ok(1.0) };
        // The sound server drops a stream when, for example, a headset disconnects.
        if self.failed.swap(false, Ordering::SeqCst) {
            self.stream = None;
        }
        if self.stream.is_none() && !self.silent && Instant::now() >= self.retry {
            self.stream = output::open(track, &self.clock, &self.gain, self.device.as_deref(), &self.failed).map_err(|e| tracing::warn!("sound of the dub: {e:#}")).ok();
            self.retry = Instant::now() + Duration::from_millis(500);
        }
        let heard = mode != Mode::Original && (self.stream.is_some() || self.silent);
        self.gain.set(if heard { loudness(volume, muted) } else { 0.0 });
        let level = if mode == Mode::Mixed { self.levels.1 } else { self.levels.0 };
        // Also while paused, so that the original is already low when playback goes on.
        let at = if heard { self.clock().dub_position(Instant::now()) } else { None };
        self.speaking = at.is_some_and(|t| self.spans.iter().any(|(a, b)| (*a..*b).contains(&t)));
        Ok(at.map_or(1.0, |t| mix::duck_gain(&self.spans, t + LEAD, level)))
    }

    /// Whether the position has to be known precisely right now.
    pub fn needs_clock(&self, mode: Mode) -> bool {
        mode != Mode::Original && matches!(self.sound, Sound::Ready(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_follows_mpv() {
        assert_eq!(loudness(100.0, false), 1.0);
        assert_eq!(loudness(50.0, false), 0.125);
        assert!((loudness(130.0, false) - 2.197).abs() < 1e-3);
        assert_eq!(loudness(80.0, true), 0.0);
    }
}
