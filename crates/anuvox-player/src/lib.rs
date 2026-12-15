//! Plays a media file in mpv together with its dub.
//!
//! The dub is Anuvox's own audio stream, scheduled against mpv's playback clock, so it stays
//! in place through seeks and pauses. mpv keeps full control of the original.

mod clock;
mod mpv;
mod output;

use anuvox_core::{mix, prepare::Dub, wav};
use anyhow::{Context, Result};
use clock::Clock;
use mpv::{Event, Mpv};
use output::Track;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub struct Options {
    pub duck_level: f32,
    /// Moves the dub later (positive) or earlier, in seconds.
    pub offset: f64,
    /// Plays through this output (a PulseAudio or PipeWire sink name) instead of the default.
    pub device: Option<String>,
    /// Passed to mpv as they are.
    pub mpv_args: Vec<String>,
}

/// How often mpv is asked for its position and the ducking is updated.
const TICK: Duration = Duration::from_millis(10);
/// mpv applies a gain change to audio it has not yet written out, so it is asked for early.
const DUCK_LEAD: f64 = 0.08;

/// Plays until mpv is closed.
pub fn play(media: &Path, dub: &Dub, opts: &Options) -> Result<()> {
    let clips = dub.lines.iter().filter_map(|l| Some((l.start + opts.offset, l.clip.as_ref()?)));
    let clips = clips.map(|(start, path)| Ok((start, wav::read(path)?))).collect::<Result<Vec<_>>>().context("the dub is incomplete; run prepare again")?;
    let track = Track::new(clips);
    let spans = mix::duck_spans(track.spans());

    let mut mpv = Mpv::start(media, opts.device.as_deref(), &opts.mpv_args)?;
    let clock = Arc::new(Mutex::new(Clock::default()));
    let failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let track = Arc::new(track);
    let mut stream = Some(output::open(&track, &clock, opts.device.as_deref(), &failed)?);

    let mut sent_gain = 0.0_f64;
    let mut warned = false;
    loop {
        let tick = Instant::now();
        while let Some(event) = mpv.next_event() {
            let mut c = clock.lock().unwrap_or_else(|e| e.into_inner());
            match event {
                Event::Position(at, seen) => c.update(at, seen),
                Event::Pause(p) => c.set_paused(p, Instant::now()),
                Event::Speed(s) => {
                    c.set_speed(s, Instant::now());
                    if (s - 1.0).abs() > 1e-3 && !warned {
                        warned = true;
                        mpv.show_text("Dub is off while the speed is not 1.0x")?;
                    }
                }
                Event::Seek => c.invalidate(),
                Event::Closed => return mpv.finish(),
            }
        }
        // The sound server can drop a stream, for example when headphones disconnect.
        if failed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            drop(stream.take());
            std::thread::sleep(Duration::from_millis(300));
        }
        if stream.is_none() {
            stream = output::open(&track, &clock, opts.device.as_deref(), &failed).map_err(|e| tracing::warn!("audio output: {e:#}")).ok();
        }

        mpv.ask_position()?;
        let now = clock.lock().unwrap_or_else(|e| e.into_inner()).dub_time(Instant::now());
        let gain = now.filter(|_| stream.is_some()).map_or(1.0, |t| mix::duck_gain(&spans, t + DUCK_LEAD, opts.duck_level));
        let db = 20.0 * f64::from(gain.max(1e-3)).log10();
        if (db - sent_gain).abs() > 0.3 || (db == 0.0 && sent_gain != 0.0) {
            mpv.set_gain(db)?;
            sent_gain = db;
        }
        std::thread::sleep(TICK.saturating_sub(tick.elapsed()));
    }
}
