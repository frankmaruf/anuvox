//! Telling speakers apart (FR-ASR-007), so that each gets a voice of their own (FR-DUB-008).
//! A voice print from a program tells who speaks; the pitch tells man, woman or child.
//! Why it is done so, and how well it works: M3-progress.md.

use serde::{Deserialize, Serialize};

/// What kind of voice a speaker has, guessed from the pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Man,
    Woman,
    Child,
}

/// Below this most men speak, above it most women.
const WOMAN_FROM: f64 = 165.0;
/// Above this, children. Women's voices rise high when they are excited, and a woman taken for
/// a child is worse than the other way round.
const CHILD_FROM: f64 = 330.0;

impl Kind {
    pub fn of(pitch: f64) -> Kind {
        if pitch < WOMAN_FROM {
            Kind::Man
        } else if pitch < CHILD_FROM {
            Kind::Woman
        } else {
            Kind::Child
        }
    }
}

/// Raised when speakers are told apart or given voices differently: dubs and notes made
/// before stay as they were.
pub const VERSION: &str = "voices-1";

/// From this similarity of voice prints on, two lines have one speaker. Measured on clips with
/// known speakers: M3-progress.md. Film sound, with music under it, needs it low.
pub const SAME: f32 = 0.3;
/// Pitches of so many lines decide a speaker's kind; later ones do not change it. A single line
/// is often wrong.
const DECIDING: usize = 9;
/// After so many lines a speaker is sure enough to get a voice of their own. Before, and for
/// those who never say as much, the voice is borrowed: film sound splits people, and the bits
/// are better spoken by the voice of whom they most likely belong to.
const PLACED_AFTER: usize = 5;

/// One speaker of a film, as far as heard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speaker {
    pub id: u32,
    /// The voice prints of their lines, each of length one, added up.
    sum: Vec<f32>,
    pub lines: u32,
    /// Pitches of their first lines.
    pitches: Vec<f64>,
    /// Their place among speakers of their kind, which picks their voice. Given once they have
    /// said enough to be sure of them, and never changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<usize>,
    /// The kind as it was when the place was given, which it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fixed: Option<Kind>,
}

impl Speaker {
    /// Man, woman or child, once a line with a pitch was heard.
    pub fn kind(&self) -> Option<Kind> {
        if self.fixed.is_some() {
            return self.fixed;
        }
        let mut p = self.pitches.clone();
        p.sort_by(f64::total_cmp);
        p.get(p.len() / 2).map(|m| Kind::of(*m))
    }
}

/// The speakers of a film. Kept with the film, since its pieces are heard in any order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cast {
    pub speakers: Vec<Speaker>,
}

fn unit(v: &[f32]) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 { v.iter().map(|x| x / n).collect() } else { v.to_vec() }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Cast {
    /// Who says a line, from its voice print and pitch: someone like it, or someone new. A line
    /// too short for a print goes to whoever of its kind has said most, or nobody.
    pub fn assign(&mut self, print: Option<&[f32]>, pitch: Option<f64>) -> Option<u32> {
        let Some(print) = print.filter(|p| !p.is_empty()) else {
            let kind = pitch.map(Kind::of)?;
            return self.speakers.iter().filter(|s| s.kind() == Some(kind)).max_by_key(|s| s.lines).map(|s| s.id);
        };
        let print = unit(print);
        let best = self.speakers.iter_mut().filter(|s| s.sum.len() == print.len()).map(|s| (dot(&unit(&s.sum), &print), s)).max_by(|a, b| a.0.total_cmp(&b.0));
        let speaker = match best {
            Some((similar, s)) if similar >= SAME => s,
            _ => {
                let id = self.speakers.len() as u32 + 1;
                self.speakers.push(Speaker { id, sum: vec![0.0; print.len()], lines: 0, pitches: vec![], place: None, fixed: None });
                self.speakers.last_mut().expect("just added")
            }
        };
        speaker.sum.iter_mut().zip(&print).for_each(|(s, p)| *s += p);
        speaker.lines += 1;
        if let Some(p) = pitch.filter(|_| speaker.pitches.len() < DECIDING) {
            speaker.pitches.push(p);
        }
        let (id, kind, sure) = (speaker.id, speaker.kind(), speaker.place.is_none() && speaker.lines as usize >= PLACED_AFTER);
        if let Some(kind) = kind.filter(|_| sure) {
            let place = self.speakers.iter().filter(|s| s.place.is_some() && s.kind() == Some(kind)).count();
            if let Some(s) = self.speakers.iter_mut().find(|s| s.id == id) {
                (s.place, s.fixed) = (Some(place), Some(kind));
            }
        }
        Some(id)
    }

    pub fn get(&self, id: u32) -> Option<&Speaker> {
        self.speakers.iter().find(|s| s.id == id)
    }

    /// The kind of a speaker, and their place among those of that kind, which picks a voice.
    /// Someone heard only a few times is most likely one of the others heard badly, with music
    /// or a shout: they speak with the voice of the one of their kind they are most like.
    pub fn role(&self, id: u32) -> Option<(Kind, usize)> {
        let s = self.get(id)?;
        let kind = s.kind()?;
        if let Some(place) = s.place {
            return Some((kind, place));
        }
        let like = |o: &Speaker| dot(&unit(&o.sum), &unit(&s.sum));
        let nearest = self.speakers.iter().filter(|o| o.place.is_some() && o.kind() == Some(kind)).max_by(|a, b| like(a).total_cmp(&like(b)));
        Some((kind, nearest.and_then(|o| o.place).unwrap_or(0)))
    }
}

/// The middle pitch of the voiced parts of speech, in Hz; nothing when too little is voiced.
/// Frames of 40 ms are compared with themselves a period later, as autocorrelation does.
/// Looks at the first three seconds.
pub fn pitch(samples: &[f32], rate: u32) -> Option<f64> {
    // Voices are below 500 Hz: half the samples are enough, and three seconds tell it.
    let (samples, rate): (Vec<f32>, u32) = if rate >= 16_000 {
        (samples.as_chunks::<2>().0.iter().take(3 * rate as usize / 2).map(|p| (p[0] + p[1]) / 2.0).collect(), rate / 2)
    } else {
        (samples.iter().take(3 * rate as usize).copied().collect(), rate)
    };
    let samples = samples.as_slice();
    let rate_f = f64::from(rate);
    let (frame, hop) = ((rate_f * 0.04) as usize, (rate_f * 0.02) as usize);
    let (shortest, longest) = ((rate_f / 500.0) as usize, (rate_f / 70.0) as usize);
    let mut found = Vec::new();
    let mut at = 0;
    while at + frame + longest <= samples.len() {
        let x = &samples[at..at + frame + longest];
        let mean = x.iter().map(|v| f64::from(*v)).sum::<f64>() / x.len() as f64;
        let x: Vec<f64> = x.iter().map(|v| f64::from(*v) - mean).collect();
        let energy = x[..frame].iter().map(|v| v * v).sum::<f64>();
        if (energy / frame as f64).sqrt() >= 0.01 {
            let similar = |lag: usize| {
                let (a, b) = (&x[..frame], &x[lag..lag + frame]);
                let ab: f64 = a.iter().zip(b).map(|(p, q)| p * q).sum();
                let bb: f64 = b.iter().map(|q| q * q).sum();
                if bb <= 0.0 { 0.0 } else { ab / (energy * bb).sqrt() }
            };
            let scores: Vec<f64> = (shortest..=longest).map(similar).collect();
            let best = scores.iter().copied().fold(f64::MIN, f64::max);
            // The first peak that is nearly as good: a period twice as long fits as well.
            if best > 0.6
                && let Some(mut i) = scores.iter().position(|s| *s >= best * 0.9)
            {
                while i + 1 < scores.len() && scores[i + 1] > scores[i] {
                    i += 1;
                }
                // Between whole samples, where a parabola through the peak has its top.
                let (a, b, c) = (scores[i.saturating_sub(1)], scores[i], scores[(i + 1).min(scores.len() - 1)]);
                let bend = a - 2.0 * b + c;
                let shift = if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
                found.push(rate_f / ((shortest + i) as f64 + shift));
            }
        }
        at += hop;
    }
    if found.len() < 5 {
        return None;
    }
    found.sort_by(f64::total_cmp);
    Some(found[found.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like sound: a tone with its overtones, weaker as they rise.
    fn voice(hz: f64, seconds: f64) -> Vec<f32> {
        (0..(16_000.0 * seconds) as usize)
            .map(|n| {
                let t = n as f64 / 16_000.0;
                (1..6).map(|k| (2.0 * std::f64::consts::PI * hz * f64::from(k) * t).sin() * 0.3 / f64::from(k)).sum::<f64>() as f32
            })
            .collect()
    }

    #[test]
    fn lines_go_to_the_speaker_whose_voice_they_have() {
        let mut cast = Cast::default();
        let (a, b) = ([1.0, 0.1, 0.0], [0.0, 0.2, 1.0]);
        assert_eq!(cast.assign(Some(&a), Some(120.0)), Some(1));
        assert_eq!(cast.assign(Some(&b), Some(220.0)), Some(2));
        assert_eq!(cast.assign(Some(&[0.9, 0.2, 0.1]), Some(125.0)), Some(1), "like the first");
        assert_eq!(cast.assign(None, Some(230.0)), Some(2), "too short for a print: the woman who said most");
        assert_eq!(cast.assign(None, None), None);
        assert_eq!(cast.assign(Some(&[0.1, 1.0, 0.0]), Some(110.0)), Some(3), "like nobody");
        assert_eq!((cast.role(1), cast.role(2), cast.role(3)), (Some((Kind::Man, 0)), Some((Kind::Woman, 0)), Some((Kind::Man, 0))), "nobody is sure yet");
        let kept: Cast = serde_json::from_str(&serde_json::to_string(&cast).unwrap()).unwrap();
        assert_eq!(kept, cast);
    }

    #[test]
    fn a_voice_of_their_own_for_those_heard_often_and_borrowed_for_the_others() {
        let mut cast = Cast::default();
        let (a, b, c) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.05, 1.0]);
        // Two men speak often, one a single time; the second man's place is given when he is sure.
        for _ in 0..PLACED_AFTER {
            cast.assign(Some(&b), Some(130.0));
        }
        for _ in 0..PLACED_AFTER {
            cast.assign(Some(&a), Some(110.0));
        }
        let once = cast.assign(Some(&c), Some(120.0)).unwrap();
        assert_eq!((cast.role(1), cast.role(2), cast.role(once)), (Some((Kind::Man, 0)), Some((Kind::Man, 1)), Some((Kind::Man, 0))));
        // More lines change nobody's place, nor a kind once a place is given.
        for _ in 0..20 {
            cast.assign(Some(&c), Some(120.0));
            cast.assign(Some(&b), Some(240.0));
        }
        assert_eq!((cast.role(1), cast.role(2), cast.role(once)), (Some((Kind::Man, 0)), Some((Kind::Man, 1)), Some((Kind::Man, 2))));
    }

    #[test]
    fn tells_men_women_and_children_by_their_pitch() {
        for (hz, kind) in [(110.0, Kind::Man), (145.0, Kind::Man), (210.0, Kind::Woman), (290.0, Kind::Woman), (360.0, Kind::Child)] {
            let p = pitch(&voice(hz, 1.0), 16_000).unwrap();
            assert_eq!(pitch(&voice(hz, 1.0), 16_000), pitch(&voice(hz, 5.0), 16_000), "three seconds are enough");
            assert!((p - hz).abs() < hz * 0.03, "{hz} Hz heard as {p}");
            assert_eq!(Kind::of(p), kind);
        }
        assert_eq!(pitch(&vec![0.0; 16_000], 16_000), None, "silence has none");
    }
}
