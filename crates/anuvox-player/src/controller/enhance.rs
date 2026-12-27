//! Enhancing the picture while it plays: sharper enlarging, less banding, less noise. mpv does
//! it on the graphics chip; the film itself stays as it is, and so do saved pictures.

use super::{Controller, Status};
use anuvox_core::config::Enhance;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// What both levels ask of mpv.
const LIGHT: [(&str, &str); 5] = [("scale", "ewa_lanczossharp"), ("scale-antiring", "0.6"), ("deband", "yes"), ("deband-iterations", "2"), ("deband-grain", "16")];

/// What the strong one adds. mpv only reads these from files.
const SHADERS: [(&str, &str); 2] = [("clean.glsl", include_str!("../shaders/clean.glsl")), ("crisp.glsl", include_str!("../shaders/crisp.glsl"))];

#[derive(Default)]
pub(super) struct Enhancing {
    /// What mpv does now.
    now: Enhance,
    /// The most this film may have, once the graphics chip could not keep up.
    most: Option<Enhance>,
    /// The picture is shown as it is, to compare.
    comparing: bool,
    /// What mpv had before, which the user may have set with options of their own.
    before: Vec<(&'static str, Value)>,
    files: Option<tempfile::TempDir>,
    watch: Watch,
}

impl Controller {
    pub(super) fn compare(&mut self, on: bool) {
        self.enhancing.comparing = on;
        self.enhance();
    }

    /// Another film, or another choice: it is tried in full again.
    pub(super) fn enhance_anew(&mut self) {
        (self.enhancing.most, self.enhancing.comparing) = (None, false);
        self.enhance();
    }

    /// Brings mpv to what is wanted now. A film plays also when mpv refuses.
    fn enhance(&mut self) {
        let e = &self.enhancing;
        let wished = self.settings.player.enhance;
        let allowed = e.most.map_or(wished, |m| m.min(wished));
        let to = if e.comparing { Enhance::Off } else { allowed };
        (self.state.enhance, self.state.enhance_reduced, self.changed) = (to, allowed < wished, true);
        if to != self.enhancing.now
            && let Err(e) = self.enhance_to(to)
        {
            tracing::warn!("enhancing the picture: {e:#}");
        }
    }

    fn enhance_to(&mut self, to: Enhance) -> Result<()> {
        let from = std::mem::replace(&mut self.enhancing.now, to);
        self.enhancing.watch = Watch::default();
        if from == Enhance::Strong || to == Enhance::Strong {
            let does = if to == Enhance::Strong { "append" } else { "remove" };
            if self.enhancing.files.is_none() {
                let folder = tempfile::Builder::new().prefix("anuvox-").tempdir()?;
                for (name, text) in SHADERS {
                    std::fs::write(folder.path().join(name), text)?;
                }
                self.enhancing.files = Some(folder);
            }
            let folder = self.enhancing.files.as_ref().map(|f| f.path().to_owned()).unwrap_or_default();
            for (name, _) in SHADERS {
                // Only ours come and go: the user may have shaders of their own.
                self.mpv.command(&["change-list", "glsl-shaders", does, path(&folder.join(name))?])?;
            }
        }
        if from == Enhance::Off {
            let read = LIGHT.iter().map(|(name, _)| Ok((*name, self.mpv.get(name)?))).collect::<Result<_>>()?;
            self.enhancing.before = read;
            for (name, value) in LIGHT {
                self.mpv.set(name, json!(value))?;
            }
        } else if to == Enhance::Off {
            for (name, value) in std::mem::take(&mut self.enhancing.before) {
                self.mpv.set(name, value)?;
            }
        }
        Ok(())
    }

    /// Enhances less when pictures keep getting lost.
    pub(super) fn follow_enhancing(&mut self) {
        let s = &self.state;
        let runs = s.status == Status::Playing && self.enhancing.now > Enhance::Off && self.seeking.is_none() && !s.buffering && !s.waiting_for_dub;
        if !self.enhancing.watch.too_much(Instant::now(), runs, s.picture.lost, s.picture.fps * s.speed) {
            return;
        }
        let less = if self.enhancing.now == Enhance::Strong { Enhance::Light } else { Enhance::Off };
        self.enhancing.most = Some(less);
        self.enhance();
        self.notice(match less {
            Enhance::Off => "The picture is not enhanced for this film: it did not run smoothly",
            _ => "The picture is enhanced less for this film: it did not run smoothly",
        });
    }
}

fn path(file: &Path) -> Result<&str> {
    file.to_str().context("the folder for temporary files has an odd name")
}

const SPAN: Duration = Duration::from_secs(5);

/// Counts lost pictures over stretches of a film that runs without interruption.
#[derive(Default)]
struct Watch {
    /// When the stretch began, and how many were lost by then.
    from: Option<(Instant, i64)>,
    /// The first stretch does not count: a film stutters at its start and after a jump.
    warm: bool,
    bad: u32,
}

impl Watch {
    /// `rate` is pictures per second. True when three stretches in a row were bad: one bad
    /// moment can lie in two of them.
    fn too_much(&mut self, now: Instant, runs: bool, lost: i64, rate: f64) -> bool {
        // Faster than usual screens, pictures are lost in any case.
        if !runs || !(1.0..=61.0).contains(&rate) {
            *self = Watch::default();
            return false;
        }
        let Some((since, before)) = self.from else {
            self.from = Some((now, lost));
            return false;
        };
        // mpv counts from zero again after a jump.
        if lost < before {
            *self = Watch { from: Some((now, lost)), ..Watch::default() };
            return false;
        }
        let passed = now.saturating_duration_since(since);
        if passed < SPAN {
            return false;
        }
        let share = (lost - before) as f64 / (rate * passed.as_secs_f64());
        self.from = Some((now, lost));
        if !std::mem::replace(&mut self.warm, true) {
            return false;
        }
        // Nearly all of them: the window is hidden and draws nothing, which is no fault.
        self.bad = if (0.08..0.9).contains(&share) { self.bad + 1 } else { 0 };
        self.bad >= 3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds until it is too much, when each second loses so many of 24 pictures.
    fn after(watch: &mut Watch, start: Instant, lost: impl Fn(u64) -> i64) -> Option<u64> {
        let mut all = 0;
        (0..60).find(|s| {
            all += lost(*s);
            watch.too_much(start + Duration::from_secs(*s), true, all, 24.0)
        })
    }

    #[test]
    fn only_a_film_that_keeps_losing_pictures_is_too_much() {
        let t = Instant::now();
        assert_eq!(after(&mut Watch::default(), t, |_| 0), None);
        assert_eq!(after(&mut Watch::default(), t, |_| 1), None, "a few are nothing");
        assert_eq!(after(&mut Watch::default(), t, |_| 6), Some(20));
        assert_eq!(after(&mut Watch::default(), t, |s| if s < 9 { 20 } else { 0 }), None, "a bad start");
        assert_eq!(after(&mut Watch::default(), t, |s| if (20..24).contains(&s) { 12 } else { 0 }), None, "one bad moment");
        assert_eq!(after(&mut Watch::default(), t, |_| 24), None, "a hidden window");
    }

    #[test]
    fn a_pause_a_jump_and_fast_films_do_not_count() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut w = Watch::default();
        for s in 0..60 {
            assert!(!w.too_much(at(s), s % 12 != 0, s as i64 * 6, 24.0), "interrupted every 12 seconds");
        }
        let mut w = Watch::default();
        for s in 0..60 {
            assert!(!w.too_much(at(s), true, (s % 12) as i64 * 6, 24.0), "jumps every 12 seconds");
        }
        let mut w = Watch::default();
        assert!((0..60).all(|s| !w.too_much(at(s), true, s as i64 * 30, 120.0)));
    }
}
