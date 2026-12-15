//! Line timing. Voice activity detection on the full audio is the only clock: the
//! recognizer's own segment times were measured up to three seconds off (see M0-results.md).

use crate::{
    Line,
    engine::{Region, Segment, Token},
};

/// Longest window given to the recognizer (Whisper works on 30 s).
const MAX_WINDOW: f64 = 25.0;
/// Silence longer than this splits windows; shorter silence is kept inside them.
const SPLIT_SILENCE: f64 = 1.5;
const PAD_BEFORE: f64 = 0.2;
const PAD_AFTER: f64 = 0.3;
/// How far a recognized start may be from a speech onset and still belong to it.
const SNAP: f64 = 0.7;
/// Lines starting closer together than this are one utterance; alone, neither could be spoken.
const MERGE: f64 = 0.35;

/// Groups speech regions into windows for the recognizer, keeping the silence inside them
/// so that times in a window are real times plus its start.
pub fn windows(regions: &[Region], media_end: f64) -> Vec<Region> {
    let mut out: Vec<Region> = Vec::new();
    for r in regions {
        match out.last_mut() {
            Some(w) if r.start - w.end < SPLIT_SILENCE && r.end - w.start <= MAX_WINDOW => w.end = r.end,
            _ => out.push(*r),
        }
    }
    for i in 0..out.len() {
        let floor = if i == 0 { 0.0 } else { out[i - 1].end };
        out[i].start = (out[i].start - PAD_BEFORE).max(floor);
        let ceil = out.get(i + 1).map_or(media_end, |n| n.start);
        out[i].end = (out[i].end + PAD_AFTER).min(ceil).max(out[i].start);
    }
    out
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['.', '!', '?', '…', '。', '！', '？', '।'])
}

fn is_marker(t: &Token) -> bool {
    t.text.starts_with("[_")
}

/// Splits a segment where one sentence ends and a new speech onset follows.
fn split_segment(seg: &Segment, offset: f64, onsets: &[f64]) -> Vec<(f64, f64, String)> {
    let whole = vec![(offset + seg.start, offset + seg.end, seg.text.trim().to_string())];
    let tokens: Vec<&Token> = seg.tokens.iter().filter(|t| !is_marker(t)).collect();
    let mut cuts = vec![0];
    for i in 1..tokens.len() {
        let at = offset + tokens[i].start;
        let onset = onsets.iter().any(|o| (o - at).abs() <= 0.6 && *o > offset + seg.start + 0.4);
        if ends_sentence(&tokens[i - 1].text) && !ends_sentence(&tokens[i].text) && onset {
            cuts.push(i);
        }
    }
    if cuts.len() == 1 {
        return whole;
    }
    cuts.push(tokens.len());
    let parts: Vec<_> = cuts
        .windows(2)
        .map(|c| {
            let part = &tokens[c[0]..c[1]];
            let text: String = part.iter().map(|t| t.text.as_str()).collect();
            (offset + part[0].start, offset + part[part.len() - 1].end, text.trim().to_string())
        })
        .collect();
    // Tokens can split a character in the middle; the segment text is then the only safe text.
    if parts.iter().any(|p| p.2.contains('\u{fffd}')) { whole } else { parts }
}

/// Turns recognizer output into lines whose starts are real speech onsets.
pub fn lines(windows: &[Region], segments: &[Vec<Segment>], regions: &[Region]) -> Vec<Line> {
    let onsets: Vec<f64> = regions.iter().map(|r| r.start).collect();
    let mut raw: Vec<(f64, f64, String)> = windows
        .iter()
        .zip(segments)
        .flat_map(|(w, segs)| segs.iter().flat_map(|s| split_segment(s, w.start, &onsets)))
        .map(|(a, b, t)| (a, b, t.replace('\u{fffd}', "")))
        .filter(|(_, _, t)| t.chars().any(char::is_alphanumeric))
        .collect();
    raw.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Each onset belongs to at most one line.
    let mut used = vec![false; onsets.len()];
    for line in &mut raw {
        let best = (0..onsets.len()).filter(|i| !used[*i]).min_by(|a, b| (onsets[*a] - line.0).abs().total_cmp(&(onsets[*b] - line.0).abs()));
        if let Some(i) = best.filter(|i| (onsets[*i] - line.0).abs() <= SNAP) {
            used[i] = true;
            line.0 = onsets[i];
        }
    }
    raw.sort_by(|a, b| a.0.total_cmp(&b.0));
    raw.dedup_by(|b, a| {
        let close = b.0 - a.0 < MERGE;
        if close {
            a.1 = a.1.max(b.1);
            if a.2 != b.2 {
                a.2 = format!("{} {}", a.2, b.2);
            }
        }
        close
    });

    let mut out: Vec<Line> = Vec::new();
    for i in 0..raw.len() {
        let (start, end, text) = &raw[i];
        // The recognizer repeats itself on noise; three identical lines in a row is a loop.
        if out.len() >= 2 && out[out.len() - 2..].iter().all(|l| l.text == *text) {
            continue;
        }
        let next = raw.get(i + 1).map_or(f64::INFINITY, |n| n.0);
        // The line ends with the last speech that starts inside it.
        let spoken = regions.iter().filter(|r| r.start < end.min(next) && r.end > *start).map(|r| r.end).fold(f64::NAN, f64::max);
        let end = if spoken.is_nan() { *end } else { spoken }.max(start + MERGE).min(next);
        out.push(Line { id: out.len() as u32 + 1, start: *start, end, text: text.clone(), speaker: None });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(start: f64, end: f64) -> Region {
        Region { start, end }
    }
    fn seg(start: f64, end: f64, toks: &[(f64, f64, &str)]) -> Segment {
        let tokens: Vec<_> = toks.iter().map(|(s, e, t)| Token { start: *s, end: *e, text: t.to_string() }).collect();
        Segment { start, end, text: tokens.iter().map(|t| t.text.as_str()).collect(), tokens }
    }

    #[test]
    fn windows_keep_short_silence_and_split_at_long_silence() {
        let w = windows(&[r(1.0, 2.0), r(2.5, 4.0), r(8.0, 9.0)], 9.1);
        assert_eq!(w.len(), 2);
        assert!((w[0].start - 0.8).abs() < 1e-9 && (w[0].end - 4.3).abs() < 1e-9);
        assert!((w[1].start - 7.8).abs() < 1e-9 && (w[1].end - 9.1).abs() < 1e-9, "padding stays inside the media");
    }

    #[test]
    fn windows_never_exceed_the_limit_or_overlap() {
        let speech: Vec<_> = (0..100).map(|i| r(i as f64, i as f64 + 0.9)).collect();
        let w = windows(&speech, 100.0);
        assert!(w.iter().all(|w| w.end - w.start <= MAX_WINDOW + PAD_BEFORE + PAD_AFTER));
        assert!(w.windows(2).all(|p| p[0].end <= p[1].start));
    }

    #[test]
    fn starts_snap_to_speech_onsets_not_to_recognizer_times() {
        let regions = [r(1.2, 3.0), r(8.99, 10.0)];
        let w = [r(1.0, 10.3)];
        let segs = vec![vec![seg(0.0, 2.0, &[(0.0, 2.0, "one")]), seg(7.5, 9.0, &[(7.5, 9.0, "two")])]];
        let l = lines(&w, &segs, &regions);
        assert_eq!((l[0].start, l[1].start), (1.2, 8.99));
        assert_eq!((l[0].end, l[1].end), (3.0, 10.0));
    }

    #[test]
    fn two_lines_never_share_an_onset() {
        let l = lines(&[r(0.0, 5.0)], &[vec![seg(1.0, 2.0, &[(1.0, 2.0, "a")]), seg(1.5, 3.0, &[(1.5, 3.0, "b")])]], &[r(1.0, 3.0)]);
        assert_eq!(l.len(), 2);
        assert!(l[0].start < l[1].start && l[0].end <= l[1].start);
    }

    #[test]
    fn lines_too_close_to_speak_are_merged_and_nothing_overlaps() {
        let w = [r(0.0, 5.0)];
        let s = vec![seg(1.0, 1.2, &[(1.0, 1.2, "Hm?")]), seg(1.1, 1.3, &[(1.1, 1.3, "Ayako!")]), seg(2.0, 3.0, &[(2.0, 3.0, "Hello")])];
        let l = lines(&w, &[s], &[r(1.0, 1.05), r(1.1, 1.3), r(2.0, 3.0)]);
        assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hm? Ayako!", "Hello"]);
        assert!(l.windows(2).all(|p| p[0].end <= p[1].start));
    }

    #[test]
    fn segment_with_two_sentences_splits_at_the_second_onset() {
        let s = seg(0.0, 4.0, &[(0.0, 1.0, "Really"), (1.0, 1.1, "?"), (2.1, 3.0, " Yes"), (3.0, 3.1, ".")]);
        let l = lines(&[r(0.0, 5.0)], &[vec![s]], &[r(0.1, 1.1), r(2.0, 3.1)]);
        assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Really?", "Yes."]);
        assert_eq!(l[1].start, 2.0);
    }

    #[test]
    fn broken_characters_and_noise_lines_are_dropped() {
        let s = vec![seg(0.0, 1.0, &[(0.0, 1.0, "\u{fffd}ok")]), seg(1.0, 2.0, &[(1.0, 2.0, "...")])];
        let l = lines(&[r(0.0, 5.0)], &[s], &[r(0.0, 2.0)]);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].text, "ok");
    }

    #[test]
    fn repeated_hallucination_is_limited() {
        let s: Vec<_> = (0..6).map(|i| seg(i as f64, i as f64 + 1.0, &[(i as f64, i as f64 + 1.0, "thanks")])).collect();
        assert_eq!(lines(&[r(0.0, 9.0)], &[s], &[r(0.0, 6.0)]).len(), 2);
    }
}
