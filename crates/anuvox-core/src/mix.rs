//! Mixing the dub over the original: duck the original while a dubbed line speaks.

use crate::engine::Audio;

pub const RATE: u32 = 48_000;
const ATTACK: f64 = 0.12;
const RELEASE: f64 = 0.35;
/// The original stays low across pauses shorter than this, so it does not pump.
const HOLD: f64 = 0.5;

/// Loudest and quietest the dub is adjusted to match the film's own speech, in dB.
const GAIN_DB: std::ops::RangeInclusive<f64> = -6.0..=9.0;

/// Average level in dB; digital silence is far below anything audible.
pub fn level(samples: &[f32]) -> f64 {
    let power = samples.iter().map(|s| f64::from(s * s)).sum::<f64>() / samples.len().max(1) as f64;
    10.0 * power.max(1e-12).log10()
}

pub fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Factor that brings the dub to the level of the film's own speech.
pub fn match_level(film: f64, dub: f64) -> f32 {
    10f64.powf((film - dub).clamp(*GAIN_DB.start(), *GAIN_DB.end()) / 20.0) as f32
}

/// Applies a gain without hard clipping: peaks above 0.7 are rounded off.
pub fn amplify(s: f32, gain: f32) -> f32 {
    const KNEE: f32 = 0.7;
    let x = s * gain;
    if x.abs() <= KNEE { x } else { x.signum() * (KNEE + (1.0 - KNEE) * ((x.abs() - KNEE) / (1.0 - KNEE)).tanh()) }
}

/// A clip resampled to the mix rate, with its start in samples.
pub struct Clip {
    pub start: u64,
    pub samples: Vec<f32>,
}

impl Clip {
    pub fn new(start: f64, audio: &Audio) -> Self {
        Clip { start: (start.max(0.0) * RATE as f64).round() as u64, samples: resample(audio) }
    }
    fn end(&self) -> u64 {
        self.start + self.samples.len() as u64
    }
}

/// Linear resampling: enough for speech going up from 16 or 24 kHz.
fn resample(a: &Audio) -> Vec<f32> {
    if a.rate == RATE || a.samples.is_empty() {
        return a.samples.clone();
    }
    let n = (a.samples.len() as u64 * RATE as u64 / a.rate as u64) as usize;
    let step = a.rate as f64 / RATE as f64;
    (0..n)
        .map(|i| {
            let x = i as f64 * step;
            let k = x as usize;
            let next = a.samples.get(k + 1).copied().unwrap_or(0.0);
            a.samples[k] + (next - a.samples[k]) * (x - k as f64) as f32
        })
        .collect()
}

/// Spans, in samples, where the original is lowered. `clips` are (start, end) in seconds.
pub fn duck_spans(clips: impl Iterator<Item = (f64, f64)>) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (a, b) in clips {
        match out.last_mut() {
            Some(last) if a - last.1 < HOLD => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Gain of the original at time `t`: fully lowered when a line starts, back after it ends.
pub fn duck_gain(spans: &[(f64, f64)], t: f64, level: f32) -> f32 {
    let i = spans.partition_point(|s| s.1 + RELEASE < t);
    let depth = spans[i..].iter().take(2).map(|&(a, b)| {
        if t < a - ATTACK {
            0.0
        } else if t < a {
            1.0 - (a - t) / ATTACK
        } else if t <= b {
            1.0
        } else {
            (1.0 - (t - b) / RELEASE).max(0.0)
        }
    });
    1.0 - (1.0 - level) * depth.fold(0.0, f64::max) as f32
}

/// Mixes a stream of interleaved stereo blocks.
pub struct Mixer {
    clips: Vec<Clip>,
    spans: Vec<(f64, f64)>,
    level: f32,
    pos: u64,
    first: usize,
}

impl Mixer {
    pub fn new(mut clips: Vec<Clip>, level: f32) -> Self {
        clips.sort_by_key(|c| c.start);
        let s = |x: u64| x as f64 / RATE as f64;
        let spans = duck_spans(clips.iter().map(|c| (s(c.start), s(c.end()))));
        Mixer { clips, spans, level, pos: 0, first: 0 }
    }

    /// Where the last clip ends, in samples: the mix must run at least this long.
    pub fn end(&self) -> u64 {
        self.clips.iter().map(Clip::end).max().unwrap_or(0)
    }

    pub fn pos(&self) -> u64 {
        self.pos
    }

    pub fn process(&mut self, stereo: &mut [f32]) {
        while self.clips.get(self.first).is_some_and(|c| c.end() <= self.pos) {
            self.first += 1;
        }
        for frame in stereo.as_chunks_mut::<2>().0 {
            let mut dub = 0.0;
            for c in self.clips[self.first..].iter().take_while(|c| c.start <= self.pos) {
                dub += c.samples.get((self.pos - c.start) as usize).copied().unwrap_or(0.0);
            }
            let g = duck_gain(&self.spans, self.pos as f64 / RATE as f64, self.level);
            for s in frame {
                *s = (*s * g + dub).clamp(-1.0, 1.0);
            }
            self.pos += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_is_already_low_when_the_dub_starts() {
        let spans = duck_spans([(10.0, 11.0), (11.2, 12.0), (20.0, 21.0)].into_iter());
        assert_eq!(spans, [(10.0, 12.0), (20.0, 21.0)], "short pauses stay ducked");
        let g = |t| duck_gain(&spans, t, 0.15);
        assert_eq!(g(9.0), 1.0);
        assert!((g(10.0) - 0.15).abs() < 1e-6);
        assert!((g(11.1) - 0.15).abs() < 1e-6);
        assert!(g(12.1) > 0.15 && g(12.1) < 1.0);
        assert_eq!(g(15.0), 1.0);
        assert_eq!(duck_gain(&[], 5.0, 0.15), 1.0);
    }

    #[test]
    fn clip_lands_on_its_exact_sample_across_block_borders() {
        let clip = Clip::new(0.5, &Audio { rate: RATE, samples: vec![0.5; 100] });
        let mut m = Mixer::new(vec![clip], 0.0);
        let mut out = Vec::new();
        for _ in 0..40 {
            let mut block = vec![0.0; 2 * 701];
            m.process(&mut block);
            out.extend(block);
        }
        let first = out.iter().position(|s| *s != 0.0).unwrap();
        assert_eq!(first, 24_000 * 2);
        assert_eq!(out.iter().filter(|s| **s != 0.0).count(), 200);
        assert_eq!(m.end(), 24_100);
    }

    #[test]
    fn the_dub_matches_the_film_within_limits_and_never_clips() {
        assert!((level(&[0.5; 100]) + 6.02).abs() < 0.01);
        assert_eq!(median(vec![3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![]), None);
        assert!((match_level(-15.0, -18.0) - 1.4125).abs() < 1e-3);
        assert!((match_level(0.0, -60.0) - 2.818).abs() < 1e-3, "a silent measurement cannot blow up the sound");
        assert_eq!(amplify(0.5, 1.0), 0.5);
        assert!(amplify(1.0, 2.8) <= 1.0 && amplify(-1.0, 2.8) >= -1.0);
    }

    #[test]
    fn resampling_keeps_the_length() {
        let a = Audio { rate: 24_000, samples: vec![0.1; 24_000] };
        assert_eq!(resample(&a).len(), 48_000);
    }
}
