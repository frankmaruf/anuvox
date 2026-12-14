//! S-2 audio sync spike (throwaway).
//!
//! Plays a test file in mpv (original audio carries 1 kHz beeps at known media
//! times) and plays 3 kHz "dub" beeps through our own cpal stream, scheduled
//! against mpv's clock read over JSON IPC. A recording of the shared sink then
//! shows the offset between each pair of beeps.
//!
//! usage: s2-sync <mpv-ipc-socket> <beep-times-csv> <run-seconds> [script]
//!   script: comma list of `<wall_s>:<command>` where command is
//!   `seek=<abs_s>`, `pause`, `resume`, `speed=<x>`
//! Output device: ALSA "pulse" PCM, so `PULSE_SINK` selects the sink.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BEEP_HZ: f32 = 3000.0;
const BEEP_S: f32 = 0.020;

/// Media clock estimate from mpv: position at a wall instant, advancing at `speed` unless paused.
#[derive(Clone, Copy, Debug)]
struct Clock {
    pts: f64,
    at: Instant,
    speed: f64,
    paused: bool,
    valid: bool,
    /// Incremented on every discontinuity (seek) so the scheduler can resync.
    epoch: u64,
}

impl Clock {
    fn media_at(&self, t: Instant) -> Option<f64> {
        if !self.valid {
            return None;
        }
        if self.paused {
            return Some(self.pts);
        }
        let dt = if t >= self.at {
            t.duration_since(self.at).as_secs_f64()
        } else {
            -(self.at.duration_since(t).as_secs_f64())
        };
        Some(self.pts + dt * self.speed)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sock = &args[1];
    let beeps: Vec<f64> = args[2].split(',').map(|s| s.parse().unwrap()).collect();
    let run_s: f64 = args[3].parse().unwrap();
    let script: Vec<(f64, String)> = args
        .get(4)
        .map(|s| {
            s.split(',')
                .filter(|x| !x.is_empty())
                .map(|x| {
                    let (t, c) = x.split_once(':').unwrap();
                    (t.parse().unwrap(), c.to_string())
                })
                .collect()
        })
        .unwrap_or_default();

    let clock = Arc::new(Mutex::new(Clock {
        pts: 0.0,
        at: Instant::now(),
        speed: 1.0,
        paused: true,
        valid: false,
        epoch: 0,
    }));

    // --- mpv IPC: poll audio-pts often; observe pause/speed/seek events.
    let stream = UnixStream::connect(sock).expect("connect mpv ipc");
    let mut writer = stream.try_clone().unwrap();
    let reader_clock = clock.clone();
    let t0 = Instant::now();
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader_log = log.clone();
    std::thread::spawn(move || {
        let mut sent_at: std::collections::HashMap<u64, Instant> = Default::default();
        let _ = &mut sent_at;
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            let now = Instant::now();
            let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            let mut c = reader_clock.lock().unwrap();
            if v.get("request_id").and_then(Value::as_u64) == Some(7) {
                if let Some(p) = v.get("data").and_then(Value::as_f64) {
                    // Reply arrives slightly after mpv sampled it; ignore the small IPC latency.
                    let predicted = c.media_at(now);
                    c.pts = p;
                    c.at = now;
                    c.valid = true;
                    if let Some(pr) = predicted {
                        let err = (p - pr) * 1000.0;
                        if err.abs() > 50.0 {
                            c.epoch += 1;
                        }
                    }
                }
                continue;
            }
            match v.get("event").and_then(Value::as_str) {
                Some("property-change") => match v.get("name").and_then(Value::as_str) {
                    Some("pause") => c.paused = v["data"].as_bool().unwrap_or(true),
                    Some("speed") => c.speed = v["data"].as_f64().unwrap_or(1.0),
                    _ => {}
                },
                Some("seek") => {
                    c.valid = false;
                    c.epoch += 1;
                }
                Some(ev) => reader_log
                    .lock()
                    .unwrap()
                    .push(format!("{:.3} event {}", t0.elapsed().as_secs_f64(), ev)),
                None => {}
            }
        }
    });
    let send = |w: &mut UnixStream, v: Value| {
        w.write_all(format!("{v}\n").as_bytes()).unwrap();
    };
    send(&mut writer, json!({"command": ["observe_property", 1, "pause"]}));
    send(&mut writer, json!({"command": ["observe_property", 2, "speed"]}));

    // --- cpal output.
    let host = cpal::default_host();
    let device = host
        .output_devices()
        .unwrap()
        .find(|d| d.id().map(|i| i.to_string().contains("pulse")).unwrap_or(false))
        .or_else(|| host.default_output_device())
        .expect("no output device");
    eprintln!(
        "output device: {:?}",
        device.description().map(|d| d.name().to_string())
    );
    let sr: u32 = 48_000;
    let config = cpal::StreamConfig {
        channels: 2,
        sample_rate: sr,
        buffer_size: cpal::BufferSize::Default,
    };
    let cb_clock = clock.clone();
    let mut beep_left: u32 = 0; // samples remaining in the current beep
    let mut beep_phase: u32 = 0;
    let mut next_idx = 0usize;
    let mut epoch_seen = 0u64;
    let beep_len = (BEEP_S * sr as f32) as u32;
    let lat_log = Arc::new(Mutex::new(Vec::<f64>::new()));
    let cb_lat = lat_log.clone();
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                let now = Instant::now();
                let ts = info.timestamp();
                let delay = ts.playback.duration_since(ts.callback);
                if let Ok(mut l) = cb_lat.try_lock() {
                    if l.len() < 100_000 {
                        l.push(delay.as_secs_f64() * 1000.0);
                    }
                }
                let c = *cb_clock.lock().unwrap();
                if c.epoch != epoch_seen {
                    epoch_seen = c.epoch;
                    beep_left = 0;
                }
                let frames = data.len() / 2;
                // Media time of the first frame of this buffer when it is heard.
                let start_media = c.media_at(now + delay);
                if let Some(m0) = start_media {
                    while next_idx < beeps.len() && beeps[next_idx] < m0 - 0.005 {
                        next_idx += 1; // skip beeps already in the past (after a seek)
                    }
                    if next_idx > 0 && beeps[next_idx - 1] > m0 + 1.0 {
                        next_idx = beeps.partition_point(|b| *b < m0 - 0.005);
                    }
                }
                for f in 0..frames {
                    if beep_left == 0 && !c.paused {
                        if let (Some(m0), Some(&b)) = (start_media, beeps.get(next_idx)) {
                            let mf = m0 + (f as f64 / sr as f64) * c.speed;
                            if mf >= b {
                                beep_left = beep_len;
                                beep_phase = 0;
                                next_idx += 1;
                            }
                        }
                    }
                    let s = if beep_left > 0 {
                        beep_left -= 1;
                        beep_phase += 1;
                        0.5 * (2.0 * std::f32::consts::PI * BEEP_HZ * beep_phase as f32 / sr as f32)
                            .sin()
                    } else {
                        0.0
                    };
                    data[2 * f] = s;
                    data[2 * f + 1] = s;
                }
            },
            |e| eprintln!("stream error: {e}"),
            None,
        )
        .expect("build stream");
    stream.play().unwrap();

    // --- poll loop + script.
    let mut script_i = 0;
    let mut req_i = 0u64;
    while t0.elapsed().as_secs_f64() < run_s {
        let el = t0.elapsed().as_secs_f64();
        while script_i < script.len() && script[script_i].0 <= el {
            let cmd = &script[script_i].1;
            let v = if let Some(x) = cmd.strip_prefix("seek=") {
                json!({"command": ["seek", x.parse::<f64>().unwrap(), "absolute", "exact"]})
            } else if let Some(x) = cmd.strip_prefix("speed=") {
                json!({"command": ["set_property", "speed", x.parse::<f64>().unwrap()]})
            } else if cmd == "pause" {
                json!({"command": ["set_property", "pause", true]})
            } else {
                json!({"command": ["set_property", "pause", false]})
            };
            send(&mut writer, v);
            log.lock().unwrap().push(format!("{el:.3} script {cmd}"));
            script_i += 1;
        }
        send(&mut writer, json!({"command": ["get_property", "audio-pts"], "request_id": 7}));
        req_i += 1;
        std::thread::sleep(Duration::from_millis(20));
    }
    let lat = lat_log.lock().unwrap();
    let mut sorted = lat.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if !sorted.is_empty() {
        eprintln!(
            "cpal reported output delay ms: min={:.1} median={:.1} max={:.1} (n={})",
            sorted[0],
            sorted[sorted.len() / 2],
            sorted[sorted.len() - 1],
            sorted.len()
        );
    }
    eprintln!("polls sent: {req_i}");
    for l in log.lock().unwrap().iter() {
        eprintln!("{l}");
    }
}
