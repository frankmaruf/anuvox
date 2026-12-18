//! Measures a real run of the window (`--check FILE`): the same 30 seconds with one seek that
//! `spikes/s4-windows` runs with mpv alone, so that both can be compared.

use anuvox_player::control::{Command, State, Status};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

const SEEK_AT: f64 = 15.0;
const END_AT: f64 = 30.0;

#[derive(Default)]
struct Frames {
    recording: bool,
    last: Option<Instant>,
    ms: Vec<f64>,
    pictures: u32,
    /// Since 1970, to compare with the moment the program was started.
    first_picture_ms: Option<u128>,
}

pub struct Check {
    frames: Arc<Mutex<Frames>>,
    states: Sender<State>,
}

impl Check {
    pub fn start(file: PathBuf, send: Sender<Command>) -> Check {
        let (states, received) = channel::<State>();
        let frames: Arc<Mutex<Frames>> = Arc::default();
        let shared = frames.clone();
        std::thread::spawn(move || {
            let frames = || shared.lock().unwrap_or_else(|e| e.into_inner());
            let (mut s, mut start, mut sought, mut arrived) = (State::default(), None::<Instant>, None::<Instant>, None);
            let (mut seen, mut lost) = (0, [0i64; 3]); // at the start, around the seek, the rest
            let (mut heard, mut then) = (0.0, 0.0); // seconds the dub was speaking
            loop {
                match received.recv_timeout(Duration::from_millis(20)) {
                    Ok(new) => s = new,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                if start.is_none() && s.status == Status::Playing {
                    start = Some(Instant::now());
                    frames().recording = true;
                }
                let Some(t) = start.map(|s| s.elapsed().as_secs_f64()) else { continue };
                if s.speaking {
                    heard += t - then;
                }
                then = t;
                // mpv counts from zero again after a seek.
                if s.picture.lost != seen {
                    let new = if s.picture.lost > seen { s.picture.lost - seen } else { s.picture.lost };
                    seen = s.picture.lost;
                    lost[if t < 5.0 {
                        0
                    } else if (SEEK_AT..SEEK_AT + 3.0).contains(&t) {
                        1
                    } else {
                        2
                    }] += new;
                }
                if sought.is_none() && t >= SEEK_AT {
                    sought = Some(Instant::now());
                    send.send(Command::Seek { to: 5.0, rough: false }).ok();
                }
                // The position stands still until the new picture is there.
                if let Some(at) = sought.filter(|at| arrived.is_none() && at.elapsed().as_millis() > 30)
                    && s.position > 5.0
                    && s.position < 10.0
                {
                    arrived = Some(at.elapsed().as_millis() as u64);
                }
                if t >= END_AT {
                    break;
                }
            }
            let mut f = frames();
            f.ms.sort_by(f64::total_cmp);
            let at = |p: f64| f.ms.get(((f.ms.len().max(1) - 1) as f64 * p) as usize).map_or(0.0, |x| (x * 10.0).round() / 10.0);
            let report = json!({
                "first_picture_at_ms": f.first_picture_ms.map(|t| t as u64), "lost_start": lost[0], "lost_seek": lost[1], "lost_steady": lost[2],
                "seek_ms": arrived, "window_frames": f.ms.len(), "pictures": f.pictures, "frame_ms_median": at(0.5), "frame_ms_p95": at(0.95), "frame_ms_max": at(1.0),
                "decoder": s.hardware_decoder, "codec": s.picture.codec, "size": format!("{}x{}", s.picture.width, s.picture.height),
                "dub_heard_s": (heard * 10.0_f64).round() / 10.0, "sound": format!("{:?}", s.sound),
            });
            if let Err(e) = std::fs::write(&file, format!("{report}\n")) {
                tracing::error!("{}: {e}", file.display());
            }
            send.send(Command::Quit).ok();
        });
        Check { frames, states }
    }

    pub fn states(&self) -> Sender<State> {
        self.states.clone()
    }

    /// The window draws a frame, with or without a new picture of the film in it.
    pub fn frame(&mut self, new_picture: bool) {
        let (mut f, now) = (self.frames.lock().unwrap_or_else(|e| e.into_inner()), Instant::now());
        if !f.recording || f.first_picture_ms.is_none() {
            if new_picture {
                // The last one before playback is known to run: the film's first.
                f.first_picture_ms = UNIX_EPOCH.elapsed().ok().map(|t| t.as_millis());
            }
            return;
        }
        f.pictures += u32::from(new_picture);
        if let Some(last) = f.last.replace(now) {
            f.ms.push((now - last).as_secs_f64() * 1000.0);
        }
    }
}
