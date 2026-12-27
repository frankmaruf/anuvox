//! The dub's own audio stream.

use crate::clock::Clock;
use anuvox_core::engine::Audio;
use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Instant,
};

/// Short enough that a seek sounds immediate, long enough to survive a busy machine.
const BUFFERS_PER_SECOND: u32 = 25;

/// The sound of a clip, shared by every track that has it: how long it is, always known.
pub struct Sound {
    rate: f64,
    frames: usize,
}

/// What is heard of a clip. A track has it only where the film is near.
pub type Samples = Arc<Vec<i16>>;

impl Sound {
    pub fn new(a: &Audio) -> Arc<Sound> {
        Arc::new(Sound { rate: f64::from(a.rate.max(1)), frames: a.samples.len() })
    }

    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.rate
    }
}

pub fn samples(a: &Audio) -> Samples {
    Arc::new(a.samples.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect())
}

#[derive(Clone)]
struct Clip {
    start: f64,
    sound: Arc<Sound>,
    samples: Option<Samples>,
}

impl Clip {
    fn end(&self) -> f64 {
        self.start + self.sound.seconds()
    }
    fn same(&self, other: &Clip) -> bool {
        self.start == other.start && Arc::ptr_eq(&self.sound, &other.sound)
    }
}

/// All clips of a dub, readable at any position. Clips never overlap.
pub struct Track {
    clips: Vec<Clip>,
}

impl Track {
    pub fn new(clips: impl IntoIterator<Item = (f64, Arc<Sound>, Option<Samples>)>) -> Self {
        let mut clips: Vec<Clip> = clips.into_iter().map(|(start, sound, samples)| Clip { start, sound, samples }).collect();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        Track { clips }
    }

    pub fn spans(&self) -> impl Iterator<Item = (f64, f64)> {
        self.clips.iter().map(|c| (c.start, c.end()))
    }

    fn clip_at(&self, t: f64) -> Option<&Clip> {
        let i = self.clips.partition_point(|c| c.start <= t);
        self.clips[..i].last().filter(|c| t < c.end())
    }

    /// Whether another track can take over here without a jump inside a word.
    pub fn changes_at(&self, t: f64, new: &Track) -> bool {
        self.clip_at(t).is_some_and(|c| !new.clip_at(t).is_some_and(|n| n.same(c)))
    }

    pub fn sample(&self, t: f64) -> f32 {
        let Some((c, samples)) = self.clip_at(t).and_then(|c| Some((c, c.samples.as_ref()?))) else { return 0.0 };
        let x = (t - c.start) * c.sound.rate;
        let at = |i: usize| f32::from(samples.get(i).copied().unwrap_or(0)) / 32768.0;
        let k = x as usize;
        at(k) + (at(k + 1) - at(k)) * x.fract() as f32
    }
}

/// Follows the clock without audible jumps: small corrections wait for a pause in speech.
#[derive(Default)]
pub struct Follower {
    pos: Option<f64>,
}

impl Follower {
    const MAX_DRIFT: f64 = 0.06;

    /// The media position for the next buffer, given the clock's opinion.
    pub fn start(&mut self, clock: Option<f64>, track: &Track) -> Option<f64> {
        self.pos = match (self.pos, clock) {
            (Some(pos), Some(c)) if (pos - c).abs() < Self::MAX_DRIFT && track.clip_at(pos).is_some() => Some(pos),
            (_, c) => c,
        };
        self.pos
    }

    pub fn advance(&mut self, seconds: f64) {
        self.pos = self.pos.map(|p| p + seconds);
    }
}

/// A loudness shared with the audio thread.
#[derive(Default)]
pub struct Gain(AtomicU32);

impl Gain {
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// The sound system, reached once for the whole program. Asked every second which output the
/// system uses, Anuvox reached it anew each time (cpal 0.18 with PulseAudio), and in the owner's
/// session took all 64 of PipeWire's connections in some ten minutes, so that no other program
/// could make a sound. The journal showed the connection to the server failing meanwhile: each
/// attempt waits on the server with no time limit, and the stuck ones are likely what piled up
/// (not reproduced here). A server that failed is reached anew, at most every half minute.
static HOST: Mutex<Option<Arc<cpal::Host>>> = Mutex::new(None);
static FAILED_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);
const REACH_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

fn host() -> Arc<cpal::Host> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| Arc::new(cpal::default_host())).clone()
}

/// The sound system failed as a whole (not merely an output that is not there): it is reached
/// anew next time.
fn host_failed() {
    let mut at = FAILED_AT.lock().unwrap_or_else(|e| e.into_inner());
    if at.is_none_or(|t| t.elapsed() >= REACH_AGAIN_AFTER) {
        *at = Some(std::time::Instant::now());
        *HOST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Name of the output the system currently uses, to recognize a headset that was plugged in.
pub fn system_output() -> Option<String> {
    host().default_output_device()?.id().ok().map(|i| i.to_string())
}

/// A track that may be exchanged while it sounds.
pub type Shared = Arc<Mutex<Arc<Track>>>;

pub fn open(track: &Shared, clock: &Arc<Mutex<Clock>>, gain: &Arc<Gain>, device: Option<&str>, failed: &Arc<AtomicBool>) -> Result<cpal::Stream> {
    let host = host();
    let device = match device {
        None => host.default_output_device().context("no audio output found")?,
        Some(name) => {
            let matches = |d: &cpal::Device| d.id().is_ok_and(|i| i.to_string().contains(name)) || d.description().is_ok_and(|i| i.name().contains(name));
            let mut all = host.output_devices().inspect_err(|_| host_failed())?;
            all.find(matches).with_context(|| format!("audio output '{name}' not found"))?
        }
    };
    let supported = device.default_output_config()?;
    // The default can be two seconds, all of which would still be heard after a seek or pause.
    let buffer_size = cpal::BufferSize::Fixed(supported.sample_rate() / BUFFERS_PER_SECOND);
    let config = cpal::StreamConfig { channels: supported.channels(), sample_rate: supported.sample_rate(), buffer_size };
    let (channels, rate) = (usize::from(config.channels), f64::from(config.sample_rate));
    let (shared, clock, gain, failed) = (track.clone(), clock.clone(), gain.clone(), failed.clone());
    let mut track = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (mut level, mut held) = (0.0, 1.0);
    let mut follower = Follower::default();
    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
            // Never waits: if somebody is just exchanging it, the next call sees the new one.
            if let Ok(now) = shared.try_lock()
                && !Arc::ptr_eq(&now, &track)
            {
                track = now.clone();
            }
            let ts = info.timestamp();
            let heard = Instant::now() + ts.playback.duration_since(ts.callback);
            let at = clock.lock().unwrap_or_else(|e| e.into_inner()).dub_time(heard);
            let start = follower.start(at, &track);
            (level, held) = fill(data, channels, |i| start.map_or(0.0, |s| track.sample(s + i as f64 / rate)), (level, gain.get()), held, rate);
            follower.advance((data.len() / channels) as f64 / rate);
        },
        move |e| {
            tracing::warn!("audio output: {e}");
            failed.store(true, Ordering::SeqCst);
        },
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

/// Where the loudest words are held, under full scale.
const CEILING: f32 = 0.89;
/// How fast a held level comes back, per second.
const RELEASE: f32 = 3.0;

/// Writes one buffer: the sample of each frame, at a gain going from `from` to `to`, so that a
/// change of volume makes no click. A gain above 1 (the booster) would push loud words past
/// full scale: then the gain is held down, already by the end of the buffer before a loud word
/// (it looks one buffer ahead), and let go slowly, as a limiter does. `sample` is asked for up
/// to two buffers. Returns the gain reached and how far it is held.
fn fill(data: &mut [f32], channels: usize, sample: impl Fn(usize) -> f32, (from, to): (f32, f32), held: f32, rate: f64) -> (f32, f32) {
    let frames = (data.len() / channels).max(1);
    let peak = (0..2 * frames).map(|i| sample(i).abs()).fold(0.0, f32::max) * to;
    let held = (held + RELEASE * frames as f32 / rate as f32).min(1.0).min(if peak > CEILING { CEILING / peak } else { 1.0 });
    let to = to * held;
    for (i, frame) in data.chunks_mut(channels).enumerate() {
        let g = from + (to - from) * (i + 1) as f32 / frames as f32;
        frame.fill(anuvox_core::mix::amplify(sample(i), g));
    }
    (to, held)
}

/// Plays a sound once, beside everything else, and returns when it has been heard.
pub fn play_once(audio: &Audio, device: Option<&str>) -> Result<()> {
    let track = Arc::new(Mutex::new(Arc::new(Track::new([(0.0, Sound::new(audio), Some(samples(audio)))]))));
    let (clock, gain) = (Arc::new(Mutex::new(Clock::default())), Arc::new(Gain::default()));
    gain.set(1.0);
    let stream = open(&track, &clock, &gain, device, &Arc::default())?;
    clock.lock().unwrap_or_else(|e| e.into_inner()).update(-0.1, Instant::now());
    std::thread::sleep(std::time::Duration::from_secs_f64(audio.seconds() + 0.4));
    drop(stream);
    Ok(())
}

/// Held by tests that open connections or count them: they share one process.
#[cfg(test)]
pub(crate) static CONNECTIONS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        let clip = |at: f64, v: f32| {
            let a = Audio { rate: 1000, samples: vec![v; 1000] };
            (at, Sound::new(&a), Some(samples(&a)))
        };
        Track::new([clip(5.0, -0.5), clip(2.0, 0.5)])
    }

    #[test]
    fn a_boosted_voice_is_held_under_full_scale() {
        // Silence, as between lines, with the gain all open; then loud speech, eight times as
        // loud: without holding, the knee would flatten it.
        let (mut data, mut state) = (vec![0.0f32; 2 * 480], (8.0, 1.0));
        let mut peak: f32 = 0.0;
        for n in 0..20 {
            let speech = |i: usize| if n * 480 + i < 3 * 480 { 0.0 } else { 0.6 * (i as f32 * 0.05).sin() };
            let (level, held) = fill(&mut data, 2, speech, (state.0, 8.0), state.1, 48_000.0);
            state = (level, held);
            peak = data.iter().fold(peak, |p, s| p.max(s.abs()));
        }
        assert!(peak <= 0.9, "{peak}");
        assert!((state.0 - CEILING / 0.6).abs() < 0.1, "held at {}", state.0);
        // Quiet again: the hold lets go.
        let quiet = |i: usize| 0.01 * (i as f32 * 0.05).sin();
        for _ in 0..30 {
            state = fill(&mut data, 2, quiet, (state.0, 8.0), state.1, 48_000.0);
        }
        assert!((state.1 - 1.0).abs() < 1e-6 && (state.0 - 8.0).abs() < 1e-3, "{state:?}");
    }

    #[test]
    fn a_grown_track_takes_over_only_where_nobody_is_cut_off() {
        let (first, second) = (Sound::new(&Audio { rate: 1000, samples: vec![0.5; 1000] }), Sound::new(&Audio { rate: 1000, samples: vec![0.1; 500] }));
        let old = Track::new([(2.0, first.clone(), None)]);
        let more = Track::new([(2.0, first, None), (5.0, second.clone(), None)]);
        let other = Track::new([(2.0, second, None)]);
        assert!(!old.changes_at(2.5, &more) && !old.changes_at(4.0, &other), "the same clip, or silence");
        assert!(old.changes_at(2.5, &other), "another text for the line that is being spoken");
    }

    #[test]
    fn reads_any_position() {
        let t = track();
        assert_eq!(t.spans().collect::<Vec<_>>(), [(2.0, 3.0), (5.0, 6.0)]);
        assert_eq!(t.sample(1.999), 0.0);
        assert!((t.sample(2.5) - 0.5).abs() < 1e-3);
        assert_eq!(t.sample(4.0), 0.0);
        assert!((t.sample(5.0) + 0.5).abs() < 1e-3);
        assert_eq!(t.sample(99.0), 0.0);
    }

    #[test]
    fn small_drift_waits_for_silence_and_seeks_are_followed() {
        let (t, mut f) = (track(), Follower::default());
        assert_eq!(f.start(None, &t), None);
        assert_eq!(f.start(Some(2.1), &t), Some(2.1));
        f.advance(0.1);
        assert_eq!(f.start(Some(2.23), &t), Some(2.2), "no jump inside a word");
        f.advance(0.9);
        assert_eq!(f.start(Some(3.15), &t), Some(3.15), "corrected in silence");
        assert_eq!(f.start(Some(5.5), &t), Some(5.5), "a seek is followed at once");
        assert_eq!(f.start(None, &t), None, "silent while paused");
    }

    /// Connections this program holds (Linux): every socket among its open files.
    #[cfg(target_os = "linux")]
    fn sockets() -> usize {
        std::fs::read_dir("/proc/self/fd").map_or(0, |d| d.flatten().filter(|f| std::fs::read_link(f.path()).is_ok_and(|l| l.to_string_lossy().starts_with("socket:"))).count())
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn asking_for_the_system_output_again_and_again_opens_no_new_connections() {
        let _alone = CONNECTIONS.lock().unwrap_or_else(|e| e.into_inner());
        system_output();
        let before = sockets();
        for _ in 0..20 {
            system_output();
        }
        // Each new sound system used to leave a connection to the sound server open.
        assert!(sockets() <= before + 1, "{before} sockets before, {} after", sockets());
    }
}
