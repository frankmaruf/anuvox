//! A dub while it plays: its sound, and how far the original steps back.

use crate::{
    clock::Clock,
    control::Mode,
    output::{self, Gain, Samples, Shared, Sound, Track},
};
use anuvox_core::{
    config::DubConfig,
    mix,
    prepare::{self, Dub},
};
use anyhow::{Context, Result};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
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

/// Seconds of the dub's sound kept in memory behind and ahead of the film. All of it would be
/// some 170 MB for an hour of speech.
const BEHIND: f64 = 5.0;
const AHEAD: f64 = 30.0;

enum News {
    Dub(Arc<Dub>),
    At(f64),
}

/// A clip that was read once: its length stays, its samples only while the film is near.
struct Known {
    sound: Arc<Sound>,
    /// A clip keeps the loudness it was first read with, so nothing changes while it is heard.
    gain: f32,
    samples: Option<Samples>,
}

/// Makes a track of every dub that comes in, and a new one with other samples when the film
/// has moved. Ends with the voice.
fn read(mut dub: Arc<Dub>, mut at: f64, folder: &Path, offset: f64, news: &Receiver<News>, send: &Sender<Result<Track>>) {
    let mut known = HashMap::new();
    loop {
        if send.send(track(&dub, at, folder, offset, &mut known)).is_err() {
            return;
        }
        let Ok(first) = news.recv() else { return };
        for n in std::iter::once(first).chain(news.try_iter()) {
            match n {
                News::Dub(d) => dub = d,
                News::At(t) => at = t,
            }
        }
    }
}

fn track(dub: &Dub, at: f64, folder: &Path, offset: f64, known: &mut HashMap<String, Known>) -> Result<Track> {
    let mut wanted = HashSet::new();
    let mut clips = Vec::new();
    for (start, name) in dub.lines.iter().filter_map(|l| Some((l.start + offset, l.clip.as_ref()?))) {
        if !known.contains_key(name) {
            let audio = prepare::clip(folder, name, dub.gain)?;
            known.insert(name.clone(), Known { sound: Sound::new(&audio), gain: dub.gain, samples: None });
        }
        let k = known.get_mut(name).context("clip")?;
        if start < at + AHEAD && start + k.sound.seconds() > at - BEHIND {
            wanted.insert(name.clone());
            if k.samples.is_none() {
                // One that has gone meanwhile is silent; the rest of the dub is heard.
                k.samples = prepare::clip(folder, name, k.gain).map(|a| output::samples(&a)).map_err(|e| tracing::warn!("{name}: {e:#}")).ok();
            }
        }
        clips.push((start, name));
    }
    known.iter_mut().filter(|(name, _)| !wanted.contains(*name)).for_each(|(_, k)| k.samples = None);
    Ok(Track::new(clips.into_iter().map(|(start, name)| (start, known[name].sound.clone(), known[name].samples.clone()))))
}

pub struct Voice {
    /// Dubs go in, the same or grown, and where the film is; tracks come out.
    news: Sender<News>,
    /// The place around which sound was last asked for.
    near: f64,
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
    /// Reads the clips in the background: a long film has well over a thousand. `at` is where
    /// the film is.
    pub fn load(dub: Arc<Dub>, at: f64, folder: PathBuf, config: &DubConfig, device: Option<String>, silent: bool) -> Voice {
        let ((news, wishes), (send, tracks)) = (channel(), channel());
        let offset = f64::from(config.offset_ms) / 1000.0;
        std::thread::spawn(move || read(dub, at, &folder, offset, &wishes, &send));
        Voice {
            news,
            near: at,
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
        self.news.send(News::Dub(dub)).ok();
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
        // Sound is there only around the film's place, so it is asked for as the film goes on.
        let place = self.clock().now(Instant::now());
        if let Some(t) = place.filter(|t| !(self.near - 1.0..self.near + AHEAD / 2.0).contains(t)) {
            self.near = t;
            self.news.send(News::At(t)).ok();
        }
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
    fn only_sound_near_the_film_is_in_memory() {
        use anuvox_core::{Line, engine::Audio, prepare::DubLine, wav};
        let dir = tempfile::tempdir().unwrap();
        // An hour with a clip of one second every ten.
        let lines = (0..360).map(|i| {
            let (name, start) = (format!("{i}.wav"), f64::from(i) * 10.0);
            wav::write(&dir.path().join(&name), &Audio { rate: 1000, samples: vec![0.5; 1000] }).unwrap();
            let line = Line { id: i, start, end: start + 1.0, text: "a".into(), speaker: None };
            DubLine { line, translation: "b".into(), clip: Some(name), start, seconds: 1.0, rate: 1.0 }
        });
        let dub: Dub = serde_json::from_value(serde_json::json!({ "source": "en", "target": "bn", "made_with": "test", "lines": lines.collect::<Vec<_>>() })).unwrap();
        let mut v = Voice::load(Arc::new(dub), 100.0, dir.path().into(), &DubConfig::default(), None, true);
        let heard_at = |v: &mut Voice, at: f64| {
            v.clock().update(at, Instant::now());
            v.clock().set_paused(true, Instant::now());
            for _ in 0..500 {
                v.tick(Mode::Dub, 100.0, false).unwrap();
                let track = v.track.as_ref().map(|t| t.lock().unwrap().clone());
                if let Some(t) = track.filter(|t| t.sample(at) != 0.0) {
                    assert_eq!(v.spans.len(), 360, "every line is known, also far away");
                    return (0..360).filter(|i| t.sample(f64::from(*i) * 10.0 + 0.5) != 0.0).collect::<Vec<_>>();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("nothing is heard at {at}");
        };
        assert_eq!(heard_at(&mut v, 100.5), [10, 11, 12]);
        assert_eq!(heard_at(&mut v, 3000.5), [300, 301, 302, 303], "a jump far ahead");
        assert_eq!(heard_at(&mut v, 20.5), [2, 3, 4, 5], "and back");
    }

    #[test]
    fn volume_follows_mpv() {
        assert_eq!(loudness(100.0, false), 1.0);
        assert_eq!(loudness(50.0, false), 0.125);
        assert!((loudness(130.0, false) - 2.197).abs() < 1e-3);
        assert_eq!(loudness(80.0, true), 0.0);
    }
}
