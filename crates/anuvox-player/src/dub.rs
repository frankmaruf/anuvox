//! A dub while it plays: its sound, and how far the original steps back.

use crate::{
    clock::Clock,
    control::Mode,
    output::{self, Gain, Shared, Track},
};
use anuvox_core::{config::DubConfig, mix, prepare::Dub};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

/// mpv applies a change of level to sound it has not yet written out, so it is asked early.
const LEAD: f64 = 0.12;

/// mpv's volume curve: 50 % sounds half as loud, which is an eighth of the amplitude.
pub fn loudness(volume: f64, muted: bool) -> f32 {
    if muted { 0.0 } else { (volume / 100.0).max(0.0).powi(3) as f32 }
}

pub struct Voice {
    /// Dubs go in, the same or grown, and come out as tracks.
    dubs: Sender<Arc<Dub>>,
    tracks: Receiver<Result<Track>>,
    /// What is heard now; nothing until the first one has been read.
    track: Option<Shared>,
    /// A newer one that waits for the end of a word.
    next: Option<Track>,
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
    /// The booster's factor: the voice grows with the original.
    pub boost: f32,
    /// Without a real output, as in tests.
    silent: bool,
}

impl Voice {
    /// Reads the clips in the background: a long film has well over a thousand.
    pub fn load(dub: Arc<Dub>, folder: PathBuf, config: &DubConfig, device: Option<String>, silent: bool) -> Voice {
        let ((dubs, grown), (send, tracks)) = (channel::<Arc<Dub>>(), channel());
        let offset = f64::from(config.offset_ms) / 1000.0;
        dubs.send(dub).ok();
        std::thread::spawn(move || {
            // A clip keeps the loudness it was first read with, so nothing changes while it is heard.
            let mut known: HashMap<String, Arc<output::Sound>> = HashMap::new();
            while let Ok(mut dub) = grown.recv() {
                while let Ok(newer) = grown.try_recv() {
                    dub = newer;
                }
                let mut read = |name: &String| -> Result<Arc<output::Sound>> {
                    if let Some(s) = known.get(name) {
                        return Ok(s.clone());
                    }
                    let sound = output::Sound::new(&dub.clip(&folder, name)?);
                    known.insert(name.clone(), sound.clone());
                    Ok(sound)
                };
                let clips: Result<Vec<_>> = dub.lines.iter().filter_map(|l| Some((l.start, l.clip.as_ref()?))).map(|(at, name)| Ok((at + offset, read(name)?))).collect();
                if send.send(clips.map(Track::new)).is_err() {
                    return;
                }
            }
        });
        Voice {
            dubs,
            tracks,
            track: None,
            next: None,
            spans: vec![],
            clock: Arc::default(),
            gain: Arc::default(),
            stream: None,
            device,
            failed: Arc::default(),
            retry: Instant::now(),
            levels: (config.duck_level, config.mixed_level),
            speaking: false,
            boost: 1.0,
            silent,
        }
    }

    fn clock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes in the same dub with more lines.
    pub fn grow(&self, dub: Arc<Dub>) {
        self.dubs.send(dub).ok();
    }

    fn take_tracks(&mut self) -> Result<()> {
        while let Ok(t) = self.tracks.try_recv() {
            self.next = Some(t?);
        }
        let Some(new) = &self.next else { return Ok(()) };
        if let Some(shared) = &self.track {
            let now = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if self.clock().dub_time(Instant::now()).is_some_and(|t| now.changes_at(t, new)) {
                return Ok(()); // after this word
            }
        }
        let new = Arc::new(self.next.take().context("track")?);
        self.spans = mix::duck_spans(new.spans());
        match &self.track {
            Some(shared) => *shared.lock().unwrap_or_else(|e| e.into_inner()) = new,
            None => self.track = Some(Arc::new(Mutex::new(new))),
        }
        Ok(())
    }

    /// Sends the voice to another output.
    pub fn use_device(&mut self, device: Option<String>) {
        self.device = device;
        self.stream = None;
        self.retry = Instant::now();
    }

    /// Keeps the sound going and returns the level for the original, 0.0 to 1.0.
    pub fn tick(&mut self, mode: Mode, volume: f64, muted: bool) -> Result<f32> {
        self.take_tracks()?;
        let Some(track) = &self.track else { return Ok(1.0) };
        // The sound server drops a stream when, for example, a headset disconnects.
        if self.failed.swap(false, Ordering::SeqCst) {
            self.stream = None;
        }
        if self.stream.is_none() && !self.silent && Instant::now() >= self.retry {
            self.stream = output::open(track, &self.clock, &self.gain, self.device.as_deref(), &self.failed).map_err(|e| tracing::warn!("sound of the dub: {e:#}")).ok();
            self.retry = Instant::now() + Duration::from_millis(500);
        }
        let heard = mode != Mode::Original && (self.stream.is_some() || self.silent);
        self.gain.set(if heard { loudness(volume, muted) * self.boost } else { 0.0 });
        let level = if mode == Mode::Mixed { self.levels.1 } else { self.levels.0 };
        // Also while paused, so that the original is already low when playback goes on.
        let at = if heard { self.clock().dub_position(Instant::now()) } else { None };
        self.speaking = at.is_some_and(|t| self.spans.iter().any(|(a, b)| (*a..*b).contains(&t)));
        Ok(at.map_or(1.0, |t| mix::duck_gain(&self.spans, t + LEAD, level)))
    }

    /// Whether the position has to be known precisely right now.
    pub fn needs_clock(&self, mode: Mode) -> bool {
        mode != Mode::Original && self.track.is_some()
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
