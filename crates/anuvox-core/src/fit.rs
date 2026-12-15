//! Fitting a spoken translation into the time of the original line.

use crate::Line;

/// Silence kept between one dubbed line and the next.
const GAP: f64 = 0.08;
/// A line may run this far into the silence after the original speech.
const MAX_OVERRUN: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Fits as spoken.
    Natural,
    /// Fits when played this much faster (at most the configured cap).
    Faster(f64),
    /// Too long even at the cap: ask for a shorter translation.
    TooLong,
}

/// Seconds available to speak line `i`: the original line plus the silence after it.
pub fn slot(lines: &[Line], i: usize, media_end: f64) -> f64 {
    let line = &lines[i];
    let next = lines.get(i + 1).map_or(media_end, |n| n.start - GAP);
    (next.min(line.end + MAX_OVERRUN) - line.start).max(0.2)
}

pub fn fit(spoken: f64, slot: f64, max_rate: f64) -> Fit {
    if spoken <= slot {
        Fit::Natural
    } else if spoken <= slot * max_rate {
        Fit::Faster(spoken / slot)
    } else {
        Fit::TooLong
    }
}

/// A clip with its place on the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub id: u32,
    pub start: f64,
    pub seconds: f64,
    /// How much later than the original line it starts, when the line before it ran over.
    pub late: f64,
}

/// Places clips in order. A clip is never cut: if one runs over, the next starts later.
pub fn place(clips: &[(u32, f64, f64)]) -> Vec<Placed> {
    let mut free = 0.0_f64;
    clips
        .iter()
        .map(|&(id, start, seconds)| {
            let at = start.max(free);
            free = at + seconds;
            Placed { id, start: at, seconds, late: at - start }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(id: u32, start: f64, end: f64) -> Line {
        Line { id, start, end, text: String::new(), speaker: None }
    }

    #[test]
    fn slot_uses_following_silence_but_not_the_next_line() {
        let lines = [l(1, 0.0, 1.0), l(2, 2.0, 3.0), l(3, 60.0, 61.0)];
        assert!((slot(&lines, 0, 70.0) - 1.92).abs() < 1e-9);
        assert!((slot(&lines, 1, 70.0) - 5.0).abs() < 1e-9, "limited overrun into long silence");
        assert!((slot(&lines, 2, 61.5) - 1.5).abs() < 1e-9, "ends with the media");
    }

    #[test]
    fn fitting_ladder() {
        assert_eq!(fit(1.0, 2.0, 1.25), Fit::Natural, "short lines are never stretched");
        assert_eq!(fit(2.4, 2.0, 1.25), Fit::Faster(1.2));
        assert_eq!(fit(2.6, 2.0, 1.25), Fit::TooLong);
    }

    #[test]
    fn overrun_delays_the_next_line_and_then_recovers() {
        let p = place(&[(1, 0.0, 2.5), (2, 2.0, 1.0), (3, 10.0, 1.0)]);
        assert_eq!(p[1].start, 2.5);
        assert_eq!(p[1].late, 0.5);
        assert_eq!(p[2].late, 0.0, "lateness does not accumulate");
    }
}
