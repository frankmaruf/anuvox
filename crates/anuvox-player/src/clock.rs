//! An estimate of mpv's playback position between its answers.

use std::time::Instant;

#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    /// Media position and the moment it was true. Unknown right after a seek.
    at: Option<(f64, Instant)>,
    paused: bool,
    speed: Option<f64>,
}

/// Small disagreements are timing noise of the question and answer; they are smoothed out.
const NOISE: f64 = 0.04;

impl Clock {
    fn speed(&self) -> f64 {
        self.speed.unwrap_or(1.0)
    }

    pub fn now(&self, t: Instant) -> Option<f64> {
        let (pos, seen) = self.at?;
        if self.paused {
            return Some(pos);
        }
        let dt = if t >= seen { (t - seen).as_secs_f64() } else { -(seen - t).as_secs_f64() };
        Some(pos + dt * self.speed())
    }

    /// The position for the dub: none while it must be silent.
    pub fn dub_time(&self, t: Instant) -> Option<f64> {
        if self.paused || (self.speed() - 1.0).abs() > 1e-3 { None } else { self.now(t) }
    }

    /// Like [`Clock::dub_time`], but also known while paused.
    pub fn dub_position(&self, t: Instant) -> Option<f64> {
        if (self.speed() - 1.0).abs() > 1e-3 { None } else { self.now(t) }
    }

    pub fn update(&mut self, pos: f64, seen: Instant) {
        let smoothed = match self.now(seen) {
            Some(expected) if (pos - expected).abs() < NOISE && !self.paused => expected + (pos - expected) * 0.1,
            _ => pos,
        };
        self.at = Some((smoothed, seen));
    }

    pub fn set_paused(&mut self, paused: bool, t: Instant) {
        self.at = self.now(t).map(|p| (p, t));
        self.paused = paused;
    }

    pub fn set_speed(&mut self, speed: f64, t: Instant) {
        self.at = self.now(t).map(|p| (p, t));
        self.speed = Some(speed);
    }

    pub fn invalidate(&mut self) {
        self.at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn runs_between_answers_and_stops_when_paused() {
        let (mut c, t) = (Clock::default(), Instant::now());
        let s = |x: f64| t + Duration::from_secs_f64(x);
        assert_eq!(c.now(t), None);
        c.update(10.0, t);
        assert!((c.now(s(0.5)).unwrap() - 10.5).abs() < 1e-9);
        c.set_paused(true, s(1.0));
        assert!((c.now(s(9.0)).unwrap() - 11.0).abs() < 1e-9);
        assert_eq!(c.dub_time(s(9.0)), None);
        assert!(c.dub_position(s(9.0)).is_some(), "the original stays low while paused in a line");
        c.set_paused(false, s(9.0));
        assert!((c.now(s(10.0)).unwrap() - 12.0).abs() < 1e-9);
    }

    #[test]
    fn smooths_noise_but_follows_jumps() {
        let (mut c, t) = (Clock::default(), Instant::now());
        c.update(10.0, t);
        c.update(10.02, t);
        assert!((c.now(t).unwrap() - 10.002).abs() < 1e-9);
        c.update(50.0, t);
        assert_eq!(c.now(t), Some(50.0));
        c.invalidate();
        assert_eq!(c.now(t), None);
    }

    #[test]
    fn the_dub_is_silent_at_other_speeds() {
        let (mut c, t) = (Clock::default(), Instant::now());
        c.update(1.0, t);
        c.set_speed(1.5, t);
        assert_eq!(c.dub_time(t), None);
        assert!((c.now(t + Duration::from_secs(2)).unwrap() - 4.0).abs() < 1e-9);
    }
}
