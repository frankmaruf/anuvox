//! A film's own subtitles as the words of its dub, instead of listening (FR-ASR-005). They are
//! held against the speech that is found, moved and stretched until they fit it (FR-ASR-008),
//! and refused when they belong to another cut of the film. Why it works so: M3-progress.md.

use crate::{
    Line,
    engine::Region,
    lang,
    media::{self, Media},
    srt,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// Raised when subtitles are read, fitted or placed differently, so that old results are made again.
pub const VERSION: &str = "subtitles-1";

/// Codecs that hold text. Pictures of text, as on Blu-ray and DVD, would have to be read first.
const TEXT: &[&str] =
    &["subrip", "srt", "ass", "ssa", "webvtt", "mov_text", "text", "microdvd", "subviewer", "subviewer1", "sami", "realtext", "mpl2", "pjs", "vplayer", "stl", "jacosub", "ttml"];
const EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "smi"];

/// Whether subtitles of this codec are text, which can be read.
pub fn is_text(codec: &str) -> bool {
    TEXT.contains(&codec)
}
/// Folders that releases keep their subtitles in.
const FOLDERS: &[&str] = &["subs", "subtitles", "sub"];
/// Styles of subtitles that are not speech: signs, songs, titles.
const NOT_SPOKEN: &[&str] =
    &["sign", "signs", "ts", "op", "ed", "song", "songs", "lyric", "lyrics", "kara", "karaoke", "insert", "title", "titles", "note", "notes", "opening", "ending"];

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// A track inside the film, counted from zero among its subtitle tracks.
    Track(usize),
    File(PathBuf),
}

/// Subtitles that could be used.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub pick: Pick,
    /// As the file names it; two letters for the languages Anuvox knows.
    pub language: Option<String>,
    /// Only for what is not in the film's language, such as signs.
    pub forced: bool,
    pub hearing_impaired: bool,
    pub default: bool,
}

impl Offer {
    pub fn source(&self) -> Source {
        Source { pick: self.pick.clone(), language: self.language.clone() }
    }
    /// For people: "the English subtitles".
    pub fn name(&self) -> String {
        self.source().name()
    }
}

/// The subtitles a dub was made from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub pick: Pick,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl Source {
    /// For people: "the English subtitles".
    pub fn name(&self) -> String {
        match self.language.as_deref().and_then(lang::name) {
            Some(l) => format!("the {l} subtitles"),
            None => "the subtitles".into(),
        }
    }
}

/// One subtitle as shown, without what is not said.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    /// What each person says, when one subtitle shows two of them with a dash each.
    pub turns: Vec<String>,
}

impl Cue {
    fn text(&self) -> String {
        self.turns.join(" ")
    }
}

/// Subtitles as read.
#[derive(Clone, Debug)]
pub struct Subtitles {
    pub offer: Offer,
    /// Of the text, so that a changed file is another source.
    pub id: String,
    pub cues: Vec<Cue>,
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// What a name or title says about subtitles: language, only signs, for the deaf.
fn read_name(text: &str) -> (Option<String>, bool, bool) {
    let (languages, forced, deaf) = read_names(text);
    (languages.first().cloned(), forced, deaf)
}

/// The same, with every language that is named.
fn read_names(text: &str) -> (Vec<String>, bool, bool) {
    let (mut languages, mut forced, mut deaf) = (Vec::<String>::new(), false, false);
    for w in words(text) {
        match w.as_str() {
            "forced" | "signs" => forced = true,
            "sdh" | "cc" => deaf = true,
            _ => {
                if let Some(code) = lang::code(&w).filter(|c| !languages.iter().any(|l| l == c)) {
                    languages.push(code.into());
                }
            }
        }
    }
    (languages, forced, deaf)
}

/// All subtitles of a film that hold text: its own tracks, then files beside it.
pub fn offers(media: &Media) -> Vec<Offer> {
    let mut out: Vec<Offer> = (media.subtitles.iter().enumerate())
        .filter(|(_, t)| TEXT.contains(&t.codec.as_str()))
        .map(|(i, t)| {
            let (named, forced, deaf) = read_name(t.title.as_deref().unwrap_or_default());
            let language = t.language.as_deref().map(|l| lang::code(l).map_or(l.to_string(), String::from)).or(named);
            Offer { pick: Pick::Track(i), language, forced: t.forced || forced, hearing_impaired: t.hearing_impaired || deaf, default: t.default }
        })
        .collect();
    out.extend(beside(&media.path));
    out
}

/// Subtitle files named after the film, next to it or in a folder for subtitles.
fn beside(film: &Path) -> Vec<Offer> {
    let (Some(dir), Some(stem)) = (film.parent(), film.file_stem().and_then(|s| s.to_str())) else { return vec![] };
    let stem = stem.to_lowercase();
    let mut found = Vec::new();
    let mut look = |folder: &Path, named: bool| {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for path in entries.flatten().map(|e| e.path()) {
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_lowercase) else { continue };
            let Some((rest, ext)) = name.rsplit_once('.') else { continue };
            // What Anuvox saved itself is its own words, not the film's.
            if !EXTENSIONS.contains(&ext) || !path.is_file() || words(&name).any(|w| w == "anuvox") {
                continue;
            }
            let rest = if named {
                // "Ep1" is not "Ep10".
                match rest.strip_prefix(&stem) {
                    Some(r) if !r.starts_with(char::is_alphanumeric) => r,
                    _ => continue,
                }
            } else {
                rest
            };
            let (languages, forced, hearing_impaired) = read_names(rest);
            if languages.len() > 1 {
                continue; // two languages in one, as Anuvox saves a transcript with both: "film.bn-ja.srt"
            }
            found.push(Offer { pick: Pick::File(path), language: languages.into_iter().next(), forced, hearing_impaired, default: false });
        }
    };
    look(dir, true);
    let folders = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir());
    for folder in folders.filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| FOLDERS.contains(&n.to_lowercase().as_str()))) {
        look(&folder, true);
        let own = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path());
        for inner in own.filter(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_lowercase() == stem)) {
            look(&inner, false);
        }
    }
    found.sort_by(|a, b| format!("{:?}", a.pick).cmp(&format!("{:?}", b.pick)));
    found
}

/// Whether subtitles are worth trying without being asked for: in the language of the dub, the
/// spoken one or English, or in one that is not known. Others would be a translation of a
/// translation, perhaps of a machine's.
pub fn likely(offer: &Offer, target: &str, spoken: Option<&str>) -> bool {
    offer.language.as_deref().is_none_or(|l| lang::same(l, target) || lang::same(l, "en") || spoken.is_some_and(|s| lang::same(l, s)))
}

/// The order to try them in. Subtitles in the language of the dub need no translation; those
/// in the spoken language say what is said; English ones are the most common translation.
pub fn ranked(mut offers: Vec<Offer>, target: &str, spoken: Option<&str>) -> Vec<Offer> {
    offers.retain(|o| !o.forced);
    let rank = |o: &Offer| {
        let language = o.language.as_deref();
        let is = |l: Option<&str>| language.zip(l).is_some_and(|(a, b)| lang::same(a, b));
        let first = if is(Some(target)) {
            0
        } else if is(spoken) {
            1
        } else if is(Some("en")) {
            2
        } else if language.is_none() {
            3
        } else {
            4
        };
        (first, o.hearing_impaired, !o.default)
    };
    offers.sort_by_key(rank);
    offers
}

fn ass_time(t: &str) -> Option<f64> {
    let mut parts = t.trim().split(':').map(|p| p.parse::<f64>().ok());
    Some(parts.next()?? * 3600.0 + parts.next()?? * 60.0 + parts.next()??)
}

/// Removes everything between `open` and `close`, also more than once.
fn without(text: &str, open: char, close: char) -> String {
    let (mut out, mut depth) = (String::new(), 0);
    for c in text.chars() {
        if c == open {
            depth += 1;
        } else if c == close && depth > 0 {
            depth -= 1;
        } else if depth == 0 {
            out.push(c);
        }
    }
    out
}

/// A name in capitals before what someone says, as subtitles for the deaf have it: "JOHN: Hi".
fn without_speaker(line: &str) -> &str {
    let Some((name, said)) = line.split_once(':') else { return line };
    let capitals = name.chars().filter(|c| c.is_uppercase()).count();
    let fits = name.chars().all(|c| c.is_uppercase() || c.is_ascii_digit() || " .'-#".contains(c));
    if name.chars().count() <= 32 && capitals >= 2 && fits && !said.trim().is_empty() { said } else { line }
}

/// What is said in one subtitle, by turns; nothing for what is not speech.
fn clean(text: &str) -> Vec<String> {
    if text.contains("\\p1") || text.contains("\\p2") || text.contains("\\p4") {
        return vec![]; // a drawing
    }
    let text = without(text, '{', '}').replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ");
    let text = without(&text, '<', '>');
    let mut turns: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.contains(['♪', '♫', '♬']) || line.trim().starts_with('#') {
            continue; // sung
        }
        let line = without(&without(&without(&without(line, '[', ']'), '(', ')'), '（', '）'), '【', '】');
        let line = without_speaker(line.trim()).trim();
        let (new, said) = match line.strip_prefix(['-', '‐', '–', '—']) {
            Some(rest) => (true, rest.trim()),
            None => (turns.is_empty(), line),
        };
        let said = without_speaker(said).trim();
        if new || turns.is_empty() {
            turns.push(said.to_string());
        } else if let Some(last) = turns.last_mut() {
            *last = format!("{last} {said}").trim().to_string();
        }
    }
    turns.into_iter().map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| t.chars().any(char::is_alphanumeric)).collect()
}

/// Reads subtitles in the format of Advanced SubStation, which ffmpeg turns every kind into.
fn parse_ass(text: &str) -> Vec<Cue> {
    let mut format: Vec<String> = Vec::new();
    let mut cues = Vec::new();
    let mut events = false;
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            events = line.trim().eq_ignore_ascii_case("[events]");
            continue;
        }
        if !events {
            continue;
        }
        if let Some(f) = line.strip_prefix("Format:") {
            format = f.split(',').map(|x| x.trim().to_lowercase()).collect();
            continue;
        }
        let Some(rest) = line.strip_prefix("Dialogue:") else { continue };
        if format.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rest.splitn(format.len(), ',').collect();
        let field = |name: &str| format.iter().position(|f| f == name).and_then(|i| fields.get(i)).map(|f| f.trim()).unwrap_or_default();
        let (Some(start), Some(end)) = (ass_time(field("start")), ass_time(field("end"))) else { continue };
        if words(field("style")).any(|w| NOT_SPOKEN.contains(&w.as_str())) || !field("effect").is_empty() {
            continue;
        }
        let text = format.iter().position(|f| f == "text").and_then(|i| fields.get(i)).copied().unwrap_or_default();
        let turns = clean(text);
        if !turns.is_empty() && end > start {
            cues.push(Cue { start, end, turns });
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

fn as_srt(cues: &[Cue]) -> String {
    let lines: Vec<Line> = (cues.iter().enumerate())
        .map(|(i, c)| {
            let text = if c.turns.len() > 1 { c.turns.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n") } else { c.text() };
            Line { id: i as u32 + 1, start: c.start, end: c.end, text, speaker: None }
        })
        .collect();
    srt::write(&lines)
}

fn from_srt(text: &str) -> Vec<Cue> {
    srt::read(text).into_iter().map(|(start, end, text)| Cue { start, end, turns: clean(&text) }).filter(|c| !c.turns.is_empty()).collect()
}

fn subtitles(offer: &Offer, cues: Vec<Cue>) -> Result<Subtitles> {
    if cues.is_empty() {
        bail!("{} hold nothing that is said", offer.name());
    }
    let id = blake3::hash(as_srt(&cues).as_bytes()).to_hex()[..16].to_string();
    Ok(Subtitles { offer: offer.clone(), id, cues })
}

/// Reads subtitles. Those of the film's own tracks are kept in `folder` as SubRip, since
/// reading them means reading the whole film.
pub fn read(media: &Media, offer: &Offer, folder: &Path) -> Result<Subtitles> {
    match &offer.pick {
        Pick::File(path) => {
            let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
            if std::str::from_utf8(&bytes).is_err() {
                bail!("{} is not written in UTF-8, so its letters cannot be known", path.display());
            }
            let out = media::run(Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(media::input(path)).args(["-f", "ass", "pipe:1"]))?;
            subtitles(offer, parse_ass(&String::from_utf8_lossy(&out)))
        }
        Pick::Track(n) => {
            let kept = |i: usize| folder.join(format!("{}.{i}.{VERSION}.srt", media.id));
            if let Ok(text) = std::fs::read_to_string(kept(*n)) {
                return subtitles(offer, from_srt(&text));
            }
            // All text tracks at once: each would cost a reading of the whole film.
            std::fs::create_dir_all(folder)?;
            let tracks: Vec<usize> = (media.subtitles.iter().enumerate()).filter(|(_, t)| TEXT.contains(&t.codec.as_str())).map(|(i, _)| i).collect();
            let dir = tempfile::tempdir()?;
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-nostdin", "-v", "error", "-i"]).arg(media::input(&media.path));
            for i in &tracks {
                cmd.args(["-map", &format!("0:s:{i}"), "-f", "ass"]).arg(dir.path().join(format!("{i}.ass")));
            }
            media::run(&mut cmd)?;
            for i in tracks {
                let text = std::fs::read_to_string(dir.path().join(format!("{i}.ass"))).unwrap_or_default();
                let tmp = tempfile::NamedTempFile::new_in(folder)?;
                std::fs::write(tmp.path(), as_srt(&parse_ass(&text)))?;
                tmp.persist(kept(i))?;
            }
            subtitles(offer, from_srt(&std::fs::read_to_string(kept(*n)).context("the subtitle track could not be read")?))
        }
    }
}

/// How subtitle times become film times: film = scale × subtitle + shift.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sync {
    pub scale: f64,
    pub shift: f64,
}

impl Sync {
    pub const SAME: Sync = Sync { scale: 1.0, shift: 0.0 };
    pub fn map(&self, t: f64) -> f64 {
        self.scale * t + self.shift
    }
}

/// Speech found in a stretch of the film. All times are the film's.
#[derive(Clone, Debug)]
pub struct Heard {
    pub start: f64,
    pub end: f64,
    pub speech: Vec<Region>,
}

/// Subtitles that do not belong to this film, or to this cut of it.
#[derive(Debug)]
pub struct Unfit(pub String);

impl std::fmt::Display for Unfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unfit {}

/// Long enough to hold a few exchanges, short enough to be listened to in a second.
const SAMPLE: f64 = 90.0;
/// With four, the wrong subtitles of fast talk came near the right ones; with six never.
const SAMPLES: usize = 6;

/// Stretches of the film to hold the subtitles against: one in each part of it, where most is said.
pub fn samples(cues: &[Cue], seconds: f64) -> Vec<(f64, f64)> {
    if seconds <= SAMPLE * 1.5 {
        return vec![(0.0, seconds)];
    }
    let n = ((seconds / SAMPLE) as usize).clamp(1, SAMPLES);
    let part = seconds / n as f64;
    (0..n)
        .map(|i| {
            let (from, to) = (i as f64 * part, ((i + 1) as f64 * part).min(seconds));
            let said = |a: f64| cues.iter().filter(|c| c.start >= a && c.start < a + SAMPLE).count();
            let starts = (0..).map(|s| from + f64::from(s) * 5.0).take_while(|a| *a + SAMPLE <= to.max(from + SAMPLE));
            let best = starts.max_by_key(|a| said(*a)).unwrap_or(from);
            (best, (best + SAMPLE).min(seconds))
        })
        .collect()
}

/// A sample as it is compared: where speech begins after a pause.
struct Sample {
    start: f64,
    end: f64,
    onsets: Vec<f64>,
}

/// Silence before speech that makes a new beginning.
const PAUSE: f64 = 0.1;
/// How near a subtitle must begin to where speech begins to count, a little less the farther.
const NEAR: f64 = 0.3;

impl Sample {
    fn new(h: &Heard) -> Sample {
        let mut speech: Vec<Region> = h.speech.clone();
        speech.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut onsets = Vec::new();
        let mut last = h.start;
        for (i, r) in speech.iter().enumerate() {
            // The first may have begun before the sample did.
            if (i > 0 || r.start > h.start + PAUSE) && r.start - last >= PAUSE {
                onsets.push(r.start);
            }
            last = last.max(r.end);
        }
        Sample { start: h.start, end: h.end, onsets }
    }

    /// How near it is to where speech begins: 1 at it, 0 from `NEAR` on.
    fn near(&self, t: f64) -> f64 {
        let i = self.onsets.partition_point(|o| *o < t);
        let d = [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|k| self.onsets.get(k)).map(|o| (o - t).abs()).fold(f64::MAX, f64::min);
        (1.0 - d / NEAR).max(0.0)
    }
}

/// Of 0 to 1: how many subtitles begin where speech begins. Subtitles continue from one to the
/// next where people talk without end, so where they begin says more than how long they show.
fn fit_of(cues: &[Cue], samples: &[Sample], s: Sync) -> f64 {
    let (mut sum, mut n) = (0.0, 0);
    for h in samples {
        let first = cues.partition_point(|c| s.map(c.start) < h.start + 1.0);
        for c in cues[first..].iter().take_while(|c| s.map(c.start) < h.end - 1.0) {
            sum += h.near(s.map(c.start));
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { sum / f64::from(n) }
}

/// Frame rates that films are converted between, as the factor it makes; also from 30 to 29.97.
const SCALES: &[f64] = &[1.0, 25.0 / 23.976, 23.976 / 25.0, 25.0 / 24.0, 24.0 / 25.0, 24.0 / 23.976, 23.976 / 24.0, 1.001, 1.0 / 1.001];
/// How far subtitles may be off, either way.
const FARTHEST: f64 = 60.0;
const STEP: f64 = 0.05;

/// How well subtitles fit, for the record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fitted {
    pub sync: Sync,
    /// At the best place: how many subtitles begin with speech, 0 to 1, weighed by how near.
    pub fit: f64,
    /// The same at the best place elsewhere, which chance makes.
    pub chance: f64,
    /// Seconds each sample is off from the line through all of them.
    pub off: Vec<f64>,
    /// Samples that clearly belong somewhere else than the rest.
    pub elsewhere: usize,
    /// Subtitles in the samples.
    pub counted: usize,
}

/// Finds where the subtitles belong. Refuses them when they fit nowhere clearly better than by
/// chance, or not the same way everywhere.
pub fn sync(cues: &[Cue], heard: &[Heard]) -> std::result::Result<Fitted, Unfit> {
    judge(measure(cues, heard))
}

/// The best place and the best elsewhere: where no sample comes within `away` seconds of
/// where the best puts it.
fn search(cues: &[Cue], samples: &[Sample], scales: &[f64], away: f64) -> ((f64, Sync), f64) {
    let tried: Vec<(f64, Sync)> = (scales.iter())
        .flat_map(|scale| (0..=(2.0 * FARTHEST / STEP).round() as u32).map(move |i| Sync { scale: *scale, shift: -FARTHEST + f64::from(i) * STEP }))
        .map(|s| (fit_of(cues, samples, s), s))
        .collect();
    let best = tried.iter().copied().fold((f64::MIN, Sync::SAME), |a, b| if b.0 > a.0 + 1e-9 { b } else { a });
    let middles: Vec<f64> = samples.iter().map(|h| (h.start + h.end) / 2.0).collect();
    let apart = |s: &Sync| middles.iter().all(|t| (s.map((t - best.1.shift) / best.1.scale) - t).abs() > away);
    let elsewhere = tried.iter().filter(|(_, s)| apart(s)).map(|t| t.0).fold(0.0, f64::max);
    (best, elsewhere)
}

/// Where the subtitles fit best, and how well.
pub fn measure(cues: &[Cue], heard: &[Heard]) -> Fitted {
    let samples: Vec<Sample> = heard.iter().map(Sample::new).collect();
    let ((_, best), chance) = search(cues, &samples, SCALES, 1.5);
    let near = |samples: &[Sample], around: Sync| {
        middle((0..=150).map(|i| around.shift - 1.5 + f64::from(i) * 0.02).map(|shift| (shift, fit_of(cues, samples, Sync { shift, ..around }))))
    };
    // Each sample by itself: near the best place, and anywhere.
    let mut points = Vec::new();
    let mut elsewhere = 0;
    for h in &samples {
        let one = std::slice::from_ref(h);
        if cues.iter().filter(|c| (h.start..h.end).contains(&best.map(c.start))).count() < 4 {
            continue;
        }
        let (shift, here) = near(one, best);
        let ((own, there), other) = search(cues, one, &[best.scale], 1.5);
        if own > here * CLEARLY && own > other * CLEARLY && (there.shift - shift).abs() > 1.5 {
            elsewhere += 1;
        } else if here > other * CLEARLY {
            // Only a sample that is sure of its place says where the line goes.
            points.push(((h.start + h.end) / 2.0, shift));
        }
    }
    // One shift for all, or a line through them for what is left of a stretch: whichever fits better.
    let mut sync = Sync { shift: near(&samples, best).0, ..best };
    let mut off: Vec<f64> = points.iter().map(|p| p.1 - sync.shift).collect();
    if points.len() >= 2 {
        let n = points.len() as f64;
        let (mt, ms) = (points.iter().map(|p| p.0).sum::<f64>() / n, points.iter().map(|p| p.1).sum::<f64>() / n);
        let spread: f64 = points.iter().map(|p| (p.0 - mt).powi(2)).sum();
        let slope = if spread > 0.0 { points.iter().map(|p| (p.0 - mt) * (p.1 - ms)).sum::<f64>() / spread } else { 0.0 };
        // shift(t) = ms + slope·(t − mt), with t ≈ scale·x: film = scale·(1 + slope)·x + ms − slope·mt.
        let line = Sync { scale: best.scale * (1.0 + slope), shift: ms - slope * mt };
        if fit_of(cues, &samples, line) > fit_of(cues, &samples, sync) + 0.005 {
            sync = line;
            off = points.iter().map(|p| p.1 - (ms + slope * (p.0 - mt))).collect();
        }
    }
    let counted = samples.iter().map(|h| cues.iter().filter(|c| (h.start + 1.0..h.end - 1.0).contains(&sync.map(c.start))).count()).sum();
    let fitted = Fitted { sync, fit: fit_of(cues, &samples, sync), chance, off, elsewhere, counted };
    tracing::debug!("subtitles fit {fitted:?}");
    fitted
}

fn judge(fitted: Fitted) -> std::result::Result<Fitted, Unfit> {
    if fitted.elsewhere > 0 || fitted.off.iter().any(|o| o.abs() > MAX_OFF) {
        return Err(Unfit("they belong to another cut of the film".into()));
    }
    if fitted.counted < FEWEST {
        return Err(Unfit("too few of them could be checked against the speech".into()));
    }
    if fitted.fit < fitted.chance * LEAD {
        return Err(Unfit("they do not match its speech".into()));
    }
    Ok(fitted)
}

/// The middle of the best: a range of places may fit equally well.
fn middle(tried: impl Iterator<Item = (f64, f64)>) -> (f64, f64) {
    let tried: Vec<(f64, f64)> = tried.collect();
    let top = tried.iter().map(|t| t.1).fold(f64::MIN, f64::max);
    let Some(at) = tried.iter().position(|t| t.1 >= top - 1e-9) else { return (0.0, top) };
    let good = |t: &&(f64, f64)| t.1 >= top - 0.003;
    let after = tried[at..].iter().take_while(good).count();
    let before = tried[..at].iter().rev().take_while(good).count();
    let run = &tried[at - before..at + after];
    (run.iter().map(|t| t.0).sum::<f64>() / run.len() as f64, top)
}

/// Found by holding the subtitles of four public clips against their own speech, moved and
/// stretched, and against each other's: M3-progress.md. Right ones came to 1.48 times the best
/// elsewhere and more, wrong ones to 1.15 at most.
const LEAD: f64 = 1.35;
const FEWEST: usize = 15;
/// A sample that fits by itself this much better somewhere else belongs to another cut.
const CLEARLY: f64 = 1.6;
const MAX_OFF: f64 = 0.5;

/// A line may begin this much before its subtitle shows, at the speech that it belongs to.
const EARLY: f64 = 0.5;
/// Two lines closer than this are one; alone, neither could be spoken.
const MERGE: f64 = 0.35;

/// The lines of a piece of the film, from the subtitles that show in it. Each begins where its
/// speech begins; a subtitle under which nobody speaks is left out.
pub fn lines(cues: &[Cue], sync: Sync, start: f64, end: f64, speech: &[Region]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for c in cues {
        let (from, to) = (sync.map(c.start), sync.map(c.end));
        if !(start..end).contains(&((from + to) / 2.0)) {
            continue;
        }
        let (from, to) = (from.max(start), to.min(end));
        let under: Vec<&Region> = speech.iter().filter(|r| r.end > from - EARLY && r.start < to).collect();
        let (Some(first), Some(last)) = (under.first(), under.last()) else { continue };
        let begin = if first.start >= from - EARLY { first.start } else { from };
        let finish = to.min(last.end + 0.1).max(begin + 0.3);
        // One subtitle, two people: each turn begins at an onset of speech, nearest to where
        // its words would be.
        let onsets: Vec<f64> = under.iter().map(|r| r.start).filter(|t| *t > begin + 0.3 && *t < finish - 0.3).collect();
        let mut starts = vec![begin];
        if c.turns.len() > 1 && onsets.len() >= c.turns.len() - 1 {
            let total = c.turns.iter().map(|t| t.chars().count()).sum::<usize>().max(1) as f64;
            let mut before = 0.0;
            for t in &c.turns[..c.turns.len() - 1] {
                before += t.chars().count() as f64;
                let guess = begin + (finish - begin) * before / total;
                let free = onsets.iter().filter(|o| **o > *starts.last().unwrap_or(&begin));
                if let Some(o) = free.min_by(|a, b| (*a - guess).abs().total_cmp(&(*b - guess).abs())) {
                    starts.push(*o);
                }
            }
        }
        let texts: Vec<String> = if starts.len() == c.turns.len() { c.turns.clone() } else { vec![c.text()] };
        for (i, text) in texts.into_iter().enumerate() {
            let line_end = starts.get(i + 1).map_or(finish, |n| n - 0.05);
            let ms = |t: f64| (t * 1000.0).round() / 1000.0;
            let line = Line { id: 0, start: ms(starts[i]), end: ms(line_end), text, speaker: None };
            match out.last_mut() {
                Some(prev) if line.start < prev.start + MERGE => {
                    prev.text = format!("{} {}", prev.text, line.text);
                    prev.end = prev.end.max(line.end);
                }
                Some(prev) => {
                    prev.end = ((prev.end.min(line.start - 0.05).max(prev.start + 0.1)) * 1000.0).round() / 1000.0;
                    out.push(line);
                }
                None => out.push(line),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: f64, end: f64, text: &str) -> Cue {
        Cue { start, end, turns: vec![text.into()] }
    }

    #[test]
    fn keeps_only_what_is_said() {
        assert_eq!(clean("{\\i1}Hello{\\i0} there,\\Nmy friend."), ["Hello there, my friend."]);
        assert_eq!(clean("<i>JOHN: [sighs] Where were you?</i>"), ["Where were you?"]);
        assert_eq!(clean("- Who are you?\\N- Nobody."), ["Who are you?", "Nobody."]);
        assert_eq!(clean("♪ Singing in the rain ♪"), Vec::<String>::new());
        assert_eq!(clean("[DOOR CLOSES]"), Vec::<String>::new());
        assert_eq!(clean("(Japanese) Hi everyone!"), ["Hi everyone!"]);
        assert_eq!(clean("（男性）こんにちは"), ["こんにちは"]);
        assert_eq!(clean("{\\p1}m 0 0 l 100 0 100 100{\\p0}"), Vec::<String>::new());
        assert_eq!(clean("Note: it is 5:30."), ["Note: it is 5:30."], "not a speaker");
    }

    #[test]
    fn reads_what_ffmpeg_writes_and_leaves_out_signs() {
        let ass = "[Script Info]\nTitle: x\n\n[V4+ Styles]\nFormat: Name, Fontname\nStyle: Default,Arial\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
            Dialogue: 0,0:00:02.50,0:00:04.00,Default,,0,0,0,,Hello, you.\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,First\n\
            Dialogue: 0,0:00:03.00,0:00:09.00,Signs,,0,0,0,,{\\pos(10,10)}CAFE\n\
            Dialogue: 0,1:00:03.00,1:00:04.25,Default,,0,0,0,,{\\an8}Late, line\n";
        let cues = parse_ass(ass);
        assert_eq!(cues, [cue(1.0, 2.0, "First"), cue(2.5, 4.0, "Hello, you."), cue(3603.0, 3604.25, "Late, line")]);
        assert_eq!(from_srt(&as_srt(&cues)), cues, "kept and read again unchanged");
        let two = vec![Cue { start: 1.0, end: 2.0, turns: vec!["a".into(), "b".into()] }];
        assert_eq!(from_srt(&as_srt(&two)), two);
    }

    #[test]
    fn finds_files_named_after_the_film() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for f in [
            "Film.mkv",
            "Film.en.srt",
            "Film.Bengali.forced.srt",
            "Film.SDH.ass",
            "Other.srt",
            "Film.txt",
            "Subs/Film/2_Hindi.srt",
            "Subs/Film.ja.vtt",
            "Film2.en.srt",
            "Film.bn-ja.srt",
            "Film.anuvox.bn.srt",
        ] {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), "").unwrap();
        }
        let found: Vec<(String, Option<String>, bool, bool)> = beside(&d.join("Film.mkv"))
            .into_iter()
            .map(|o| match o.pick {
                Pick::File(p) => (p.strip_prefix(d).unwrap().display().to_string(), o.language, o.forced, o.hearing_impaired),
                Pick::Track(_) => unreachable!(),
            })
            .collect();
        let o = |p: &str, l: Option<&str>, f, h| (p.to_string(), l.map(String::from), f, h);
        assert_eq!(
            found,
            [
                o("Film.Bengali.forced.srt", Some("bn"), true, false),
                o("Film.SDH.ass", None, false, true),
                o("Film.en.srt", Some("en"), false, false),
                o("Subs/Film.ja.vtt", Some("ja"), false, false),
                o("Subs/Film/2_Hindi.srt", Some("hi"), false, false)
            ]
        );
        let ranked: Vec<Option<String>> = ranked(beside(&d.join("Film.mkv")), "hi", Some("ja")).into_iter().map(|o| o.language).collect();
        let l = |c: &str| Some(c.to_string());
        assert_eq!(ranked, [l("hi"), l("ja"), l("en"), None], "the dub's language, the spoken one, English; never signs only");
        let likely: Vec<Option<String>> = beside(&d.join("Film.mkv")).into_iter().filter(|o| likely(o, "en", Some("fr"))).map(|o| o.language).collect();
        assert_eq!(likely, [None, l("en")], "not Bengali, Hindi or Japanese for an English dub of a French film");
    }

    /// Speech every few seconds, irregular as in a film.
    fn talk(seconds: f64) -> Vec<Region> {
        let mut out = vec![];
        let mut t = 2.0;
        let mut n = 0u32;
        while t < seconds - 5.0 {
            let long = 0.8 + f64::from(n * 7 % 11) * 0.3;
            out.push(Region { start: t, end: t + long });
            t += long + 0.6 + f64::from(n * 5 % 13) * 0.4;
            n += 1;
        }
        out
    }

    fn heard(speech: &[Region], seconds: f64, cues: &[Cue]) -> Vec<Heard> {
        samples(cues, seconds).into_iter().map(|(a, b)| Heard { start: a, end: b, speech: speech.iter().filter(|r| r.start >= a && r.end <= b).copied().collect() }).collect()
    }

    #[test]
    fn subtitles_that_are_late_or_too_slow_are_brought_to_the_speech() {
        let seconds = 1800.0;
        let speech = talk(seconds);
        // As subtitles show it: a little early, a little longer.
        let truth: Vec<Cue> = speech.iter().map(|r| cue(r.start - 0.1, r.end + 0.4, "x")).collect();
        for wrong in [Sync { scale: 1.0, shift: 2.5 }, Sync { scale: 23.976 / 25.0, shift: -1.0 }, Sync { scale: 1.001, shift: 0.0 }] {
            // Subtitle times such that wrong.map(subtitle) is where they would be shown.
            let off: Vec<Cue> = truth.iter().map(|c| cue((c.start - wrong.shift) / wrong.scale, (c.end - wrong.shift) / wrong.scale, "x")).collect();
            let found = sync(&off, &heard(&speech, seconds, &off)).unwrap();
            for c in [&off[10], &off[off.len() / 2], &off[off.len() - 3]] {
                let (want, got) = (wrong.map(c.start), found.sync.map(c.start));
                // Subtitles show from a little before to well after the speech: a place in
                // between is as good, and lines then begin with their speech.
                assert!((want - got).abs() < 0.3, "{wrong:?}: {got} instead of {want}, {found:?}");
            }
        }
        // Subtitles of something else.
        let other: Vec<Cue> = talk(seconds + 300.0).iter().skip(40).map(|r| cue(r.start * 1.13 - 20.0, r.end * 1.13 - 19.6, "x")).collect();
        assert!(sync(&other, &heard(&speech, seconds, &other)).is_err());
    }

    #[test]
    fn another_cut_is_refused() {
        let seconds = 1800.0;
        let speech = talk(seconds);
        // Twelve seconds missing in the middle of the film the subtitles were made for.
        let cues: Vec<Cue> = speech.iter().map(|r| if r.start < 900.0 { cue(r.start, r.end, "x") } else { cue(r.start + 12.0, r.end + 12.0, "x") }).collect();
        let e = sync(&cues, &heard(&speech, seconds, &cues)).unwrap_err();
        assert!(e.0.contains("another cut"), "{e}");
    }

    #[test]
    fn lines_begin_with_their_speech() {
        let speech = [Region { start: 10.2, end: 11.5 }, Region { start: 13.0, end: 14.0 }, Region { start: 14.8, end: 16.0 }, Region { start: 30.0, end: 31.0 }];
        let cues = [
            cue(9.9, 12.0, "One."),
            Cue { start: 12.8, end: 16.5, turns: vec!["Two?".into(), "Three!".into()] },
            cue(20.0, 24.0, "Nobody speaks here."),
            cue(29.0, 31.5, "Across the border"),
        ];
        let lines = lines(&cues, Sync::SAME, 0.0, 30.2, &speech);
        let got: Vec<(f64, f64, &str)> = lines.iter().map(|l| (l.start, l.end, l.text.as_str())).collect();
        assert_eq!(got, [(10.2, 11.6, "One."), (13.0, 14.75, "Two?"), (14.8, 16.1, "Three!")], "{got:?}");
    }
}
