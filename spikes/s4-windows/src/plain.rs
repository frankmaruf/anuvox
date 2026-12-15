//! The measure to compare with: the same libmpv in its own window, drawing as it likes best
//! (Direct3D on Windows), or with the plain OpenGL that the Slint window has to use.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

pub fn run(clip: &Path, log: &Path, told: &str, opengl: bool) -> Result<Value> {
    let (api, context) = if !opengl { ("auto", "auto") } else { ("opengl", if cfg!(windows) { "win" } else { "auto" }) };
    let m = crate::mpv(log, &[("gpu-api", api), ("gpu-context", context), ("vo", "gpu"), ("geometry", "1280x720"), ("osd-level", "1"), ("osd-msg1", told), ("title", "mpv alone")])?;
    let nap = || std::thread::sleep(Duration::from_millis(5));
    let opened = Instant::now();
    m.command("loadfile", &[&clip.to_string_lossy()]).map_err(|e| anyhow::anyhow!("{e}"))?;
    while !(m.get_property::<bool>("vo-configured").unwrap_or(false) && m.get_property::<f64>("time-pos").is_ok()) {
        ensure!(opened.elapsed().as_secs() < 20, "no picture after 20 s");
        nap();
    }
    let first = opened.elapsed().as_millis();
    std::thread::sleep(Duration::from_secs(1));
    m.set_property("pause", false).ok();
    let (start, mut drops, mut sampled, mut seeked) = (Instant::now(), crate::Drops::default(), 0.0, false);
    loop {
        let t = start.elapsed().as_secs_f64();
        if t >= crate::SEEK_AT && !seeked {
            seeked = true;
            m.command("seek", &[&crate::SEEK_TO.to_string(), "absolute"]).ok();
        }
        if t >= sampled + 1.0 {
            sampled += 1.0;
            drops.sample(t, m.get_property("frame-drop-count").unwrap_or(0));
        }
        if t >= crate::END_AT {
            break;
        }
        nap();
    }
    let mut v = crate::facts(&m);
    v["first_picture_ms"] = json!(first);
    drops.write(&mut v);
    Ok(v)
}
