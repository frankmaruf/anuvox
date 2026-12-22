//! "Prepare in advance": turns a local file into a finished dub. The work itself is in
//! [`crate::pieces`].

use crate::{
    Line,
    cache::Cache,
    engine::{Asr, Audio, Prints, Translator, Tts},
    lang::Lang,
    media::Media,
    mix,
    pieces::{self, Ear, Step, Want},
    subtitles::{Pick, Source},
    wav,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// One dubbed line, ready to play.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DubLine {
    pub line: Line,
    /// Empty when the line could not be translated; the original is heard then.
    pub translation: String,
    /// File name relative to the clip folder.
    pub clip: Option<String>,
    pub start: f64,
    pub seconds: f64,
    /// How much faster than natural the clip is.
    pub rate: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dub {
    pub source: String,
    pub target: String,
    /// The translator and voice that made it.
    pub made_with: String,
    /// Factor that brings the voice to the level of the film's own speech.
    #[serde(default = "unchanged")]
    pub gain: f32,
    pub lines: Vec<DubLine>,
    /// The stretches of the film it covers so far. Nothing here means: all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Vec<(f64, f64)>>,
    /// The audio track it was made from, counted from zero.
    #[serde(default, skip_serializing_if = "is_first")]
    pub track: usize,
    /// Made from these subtitles; from listening when there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<Source>,
    /// Every speaker has a voice of their own; otherwise one voice speaks everybody.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub speakers: bool,
}

fn is_first(track: &usize) -> bool {
    *track == 0
}

fn unchanged() -> f32 {
    1.0
}

/// A clip of a dub, at the dub's gain.
pub fn clip(folder: &Path, name: &str, gain: f32) -> Result<Audio> {
    let mut a = wav::read(&folder.join(name)).context("the dub is incomplete; run prepare again")?;
    a.samples.iter_mut().for_each(|s| *s = mix::amplify(*s, gain));
    Ok(a)
}

impl Dub {
    /// Reads all clips at their final loudness, with the time each one starts.
    pub fn clips(&self, folder: &Path) -> Result<Vec<(f64, Audio)>> {
        self.lines.iter().filter_map(|l| Some((l.start, l.clip.as_ref()?))).map(|(start, name)| Ok((start, self.clip(folder, name)?))).collect()
    }
    /// One clip at its final loudness.
    pub fn clip(&self, folder: &Path, name: &str) -> Result<Audio> {
        clip(folder, name, self.gain)
    }
    pub fn original(&self) -> Vec<Line> {
        self.lines.iter().map(|l| l.line.clone()).collect()
    }
    pub fn translated(&self) -> Vec<Line> {
        self.lines.iter().filter(|l| !l.translation.is_empty()).map(|l| Line { text: l.translation.clone(), ..l.line.clone() }).collect()
    }
    /// Seconds each line starts after its original line.
    pub fn lateness(&self) -> impl Iterator<Item = f64> {
        self.lines.iter().filter(|l| l.clip.is_some()).map(|l| l.start - l.line.start)
    }
    /// Until when it can be heard without a gap from here on; infinity for a whole dub.
    pub fn ready_until(&self, at: f64) -> Option<f64> {
        match &self.ready {
            None => Some(f64::INFINITY),
            Some(r) => r.iter().find(|(a, b)| (*a..*b).contains(&at)).map(|(_, b)| *b),
        }
    }
    /// Seconds of the film it covers.
    pub fn covered(&self, film: f64) -> f64 {
        self.ready.as_ref().map_or(film, |r| r.iter().map(|(a, b)| b - a).sum())
    }
}

#[derive(Clone)]
pub struct Options {
    pub target: Lang,
    /// Spoken language, when the user overrides detection.
    pub source: Option<String>,
    pub max_rate: f64,
    pub origin: Origin,
    /// A new dub may read the film's subtitles, as [`Origin::Best`] does.
    pub subtitles: bool,
    /// Only this version may be gone on with, as `made_with` names it.
    pub version: Option<String>,
    /// A new dub gives each speaker a voice of their own, if the engines can tell them apart.
    pub speakers: bool,
    /// Asked for by name: a voice for each speaker, or one for everybody, whatever exists.
    pub voices: Option<bool>,
}

/// Where the words of a dub come from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Origin {
    /// As the dub that exists already; for a new one, the film's subtitles when they fit it
    /// and the options allow it, and otherwise listening.
    #[default]
    Best,
    /// Recognizing the speech.
    Speech,
    /// Subtitles: these, or the best that fit. When none fit, nothing is made.
    Subtitles(Option<Pick>),
}

pub struct Engines<'a> {
    pub asr: &'a dyn Asr,
    pub translator: &'a mut dyn Translator,
    pub tts: &'a dyn Tts,
    /// Tells speakers apart, so that each gets a voice of their own. Without, one voice speaks.
    pub prints: Option<&'a dyn Prints>,
}

/// Progress for people: which stage, and how far along it is.
pub type Report<'a> = &'a mut (dyn FnMut(&str, usize, usize) + Send);

/// Recognizes the speech of a file, without translating it.
pub async fn transcript(media: &Media, cache: &Cache, asr: &dyn Asr, source: Option<&str>, report: Report<'_>) -> Result<(String, Vec<Line>)> {
    let ear = Ear::new(media, cache, asr, source)?;
    let mut lines = Vec::new();
    for k in 0..ear.count() {
        report("Recognizing speech", k, ear.count());
        lines.extend(ear.hear(k).await?.lines);
    }
    report("Recognizing speech", ear.count(), ear.count());
    if lines.is_empty() {
        bail!("no speech found in {}", media.path.display());
    }
    Ok((ear.language().unwrap_or_default(), lines))
}

/// Makes the whole dub, from the first minute to the last. One that exists costs nothing.
pub async fn prepare(media: &Media, cache: &mut Cache, engines: Engines<'_>, opts: &Options, report: Report<'_>) -> Result<Dub> {
    let (_open, want) = tokio::sync::watch::channel(Want { whole: true, ..Want::default() });
    let seconds = media.seconds;
    let mut tell = |dub: &Dub, _: Step| report("Seconds of the film", dub.covered(seconds) as usize, seconds as usize);
    pieces::make(media, cache, engines, opts, want, &mut tell).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cache::key,
        engine::{Misaligned, Region, Segment, Token, TranslateItem},
        lang, media, timing,
    };
    use async_trait::async_trait;
    use std::{
        process::Command,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering::SeqCst},
        },
    };

    /// Recognizes one word per speech region, wherever the windows were cut.
    struct FakeAsr {
        regions: Vec<Region>,
        lang: &'static str,
        runs: AtomicUsize,
    }
    #[async_trait]
    impl Asr for FakeAsr {
        fn id(&self) -> String {
            "fake-asr".into()
        }
        async fn detect_speech(&self, _: &Path) -> Result<Vec<Region>> {
            Ok(self.regions.clone())
        }
        async fn detect_language(&self, _: &Path) -> Result<String> {
            Ok(self.lang.into())
        }
        async fn transcribe(&self, windows: &[&Path], _: &str) -> Result<Vec<Vec<Segment>>> {
            self.runs.fetch_add(1, SeqCst);
            let w = timing::windows(&self.regions, 30.0);
            assert_eq!(windows.len(), w.len());
            Ok(w.iter()
                .map(|w| {
                    self.regions
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| r.start >= w.start && r.end <= w.end)
                        .map(|(i, r)| {
                            let (start, end, text) = (r.start - w.start, r.end - w.start, format!("line{i}"));
                            Segment { start, end, text: text.clone(), tokens: vec![Token { start, end, text }] }
                        })
                        .collect()
                })
                .collect())
        }
    }

    /// Translates to the given number of characters; the fake voice speaks 10 per second.
    struct FakeTranslator {
        length: usize,
        short: usize,
        fail_after: usize,
        calls: usize,
        items: Vec<(u32, bool)>,
        skip_once: Option<u32>,
    }
    #[async_trait]
    impl Translator for FakeTranslator {
        fn id(&self) -> String {
            "fake-tr".into()
        }
        async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
            self.calls += 1;
            if self.calls > self.fail_after {
                bail!("usage limit reached");
            }
            self.items.extend(items.iter().map(|i| (i.id, i.too_long.is_some())));
            let skip = self.skip_once.take();
            let n = |i: &TranslateItem| if i.too_long.is_some() { self.short } else { self.length };
            Ok(items.iter().filter(|i| Some(i.id) != skip).map(|i| (i.id, format!("{:0>w$}", i.id, w = n(i)))).collect())
        }
    }
    fn translator(length: usize, short: usize) -> FakeTranslator {
        FakeTranslator { length, short, fail_after: usize::MAX, calls: 0, items: vec![], skip_once: None }
    }

    #[derive(Default)]
    struct FakeTts {
        spoken: Mutex<Vec<String>>,
        crash_after: Option<usize>,
    }
    #[async_trait]
    impl Tts for FakeTts {
        fn id(&self) -> String {
            "fake-tts".into()
        }
        async fn speak(&self, items: &[(u32, String)], _: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()> {
            for (n, (id, text)) in items.iter().enumerate() {
                if Some(n) == self.crash_after {
                    bail!("engine crashed");
                }
                self.spoken.lock().unwrap().push(text.clone());
                on_clip(*id, Audio { rate: 8000, samples: (0..text.len() * 800).map(|i| (i as f32).sin() * 0.5).collect() })?;
            }
            Ok(())
        }
    }

    struct Setup {
        _dir: tempfile::TempDir,
        media: Media,
        cache: Cache,
    }
    /// A 30 second file made by ffmpeg, so no film material is needed in the repository.
    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        // On Unix a name may look like a protocol; Windows does not allow the colon.
        let file = dir.path().join(if cfg!(windows) { "film one.mkv" } else { "film: one.mkv" });
        let ok = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "sine=f=300:d=30", "-f", "lavfi", "-i", "color=s=64x64:r=5:d=30", "-map", "1", "-map", "0", "-c:a", "flac"])
            .arg(format!("file:{}", file.display()))
            .status()
            .expect("these tests need ffmpeg");
        assert!(ok.success());
        let cache = Cache::open(&dir.path().join("a.db"), &dir.path().join("clips")).unwrap();
        Setup { media: Media::open(&file).unwrap(), cache, _dir: dir }
    }
    fn asr(lang: &'static str) -> FakeAsr {
        let r = |start, end| Region { start, end };
        FakeAsr { regions: vec![r(1.0, 2.0), r(3.0, 4.0), r(10.0, 11.5), r(29.0, 29.9)], lang, runs: AtomicUsize::new(0) }
    }
    async fn go(s: &mut Setup, asr: &FakeAsr, tr: &mut FakeTranslator, tts: &FakeTts) -> Result<Dub> {
        let opts =
            Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25, origin: Origin::Speech, subtitles: false, version: None, speakers: true, voices: None };
        prepare(&s.media, &mut s.cache, Engines { asr, translator: tr, tts, prints: None }, &opts, &mut |_, _, _| {}).await
    }

    #[tokio::test]
    async fn dubs_every_line_at_its_start_and_reuses_everything_the_second_time() {
        let mut s = setup();
        let (asr, tts) = (asr("ja"), FakeTts::default());
        let dub = go(&mut s, &asr, &mut translator(8, 4), &tts).await.unwrap();
        assert_eq!(dub.lines.len(), 4);
        assert_eq!(dub.lines.iter().map(|l| l.start).collect::<Vec<_>>(), [1.0, 3.0, 10.0, 29.0]);
        assert!(dub.lines.iter().all(|l| s.cache.clips().join(l.clip.as_ref().unwrap()).exists() && l.rate == 1.0));
        assert!(!serde_json::to_string(&dub).unwrap().contains(s._dir.path().to_str().unwrap()), "a dub can move to another computer");
        assert_eq!(s.cache.dub(&s.media.id, Some("bn")).unwrap().unwrap(), dub);
        assert!(s.cache.dub(&s.media.id, Some("hi")).unwrap().is_none());

        let (spoken, mut again) = (tts.spoken.lock().unwrap().len(), translator(8, 4));
        assert_eq!(go(&mut s, &asr, &mut again, &tts).await.unwrap(), dub);
        assert_eq!((asr.runs.load(SeqCst), again.calls, tts.spoken.lock().unwrap().len()), (1, 0, spoken));
    }

    #[tokio::test]
    async fn long_lines_are_sped_up_then_shortened_and_never_cut() {
        let mut s = setup();
        // Slots are 1.9, 5.0, 5.5 and 1.0 s; 22 characters take 2.2 s.
        let mut tr = translator(22, 20);
        let dub = go(&mut s, &asr("ja"), &mut tr, &FakeTts::default()).await.unwrap();
        assert!(dub.lines[0].rate > 1.1 && dub.lines[0].rate <= 1.25, "slightly long: faster");
        assert_eq!(dub.lines[1].rate, 1.0);
        assert_eq!(tr.items.iter().filter(|i| i.1).map(|i| i.0).collect::<Vec<_>>(), [4], "only the hopeless line is shortened");
        let last = &dub.lines[3];
        assert_eq!((last.rate, last.translation.len()), (1.25, 20));
        assert!((last.seconds - 1.6).abs() < 0.1, "still too long, but complete: {}", last.seconds);

        let mut again = translator(22, 20);
        go(&mut s, &asr("ja"), &mut again, &FakeTts::default()).await.unwrap();
        assert_eq!(again.calls, 0, "a shortened line is not shortened again");
    }

    #[tokio::test]
    async fn clips_of_a_miscounting_engine_are_thrown_away() {
        struct Miscounts;
        #[async_trait]
        impl Tts for Miscounts {
            fn id(&self) -> String {
                "miscounts".into()
            }
            async fn speak(&self, items: &[(u32, String)], _: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()> {
                on_clip(items[0].0, Audio { rate: 8000, samples: vec![0.5; 8000] })?;
                Err(Misaligned("1 clip for 4 lines".into()).into())
            }
        }
        let mut s = setup();
        let opts =
            Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25, origin: Origin::Speech, subtitles: false, version: None, speakers: true, voices: None };
        let engines = Engines { asr: &asr("ja"), translator: &mut translator(8, 4), tts: &Miscounts, prints: None };
        assert!(prepare(&s.media, &mut s.cache, engines, &opts, &mut |_, _, _| {}).await.is_err());
        assert!(!s.cache.clips().join(Cache::clip_name(&key(&["miscounts", "bn", "00000001"]))).exists());
    }

    #[tokio::test]
    async fn a_silent_film_opens_but_cannot_be_dubbed() {
        let mut s = setup();
        let file = s._dir.path().join("silent.mkv");
        media::run(Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=64x64:r=5:d=2"]).arg(&file)).unwrap();
        s.media = Media::open(&file).unwrap();
        let e = go(&mut s, &asr("ja"), &mut translator(8, 4), &FakeTts::default()).await.unwrap_err();
        assert!(e.to_string().contains("no sound"), "{e}");
    }

    #[tokio::test]
    async fn a_silent_clip_leaves_the_original_alone() {
        struct Mute;
        #[async_trait]
        impl Tts for Mute {
            fn id(&self) -> String {
                "mute".into()
            }
            async fn speak(&self, items: &[(u32, String)], _: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()> {
                let noise = |v: f32| Audio { rate: 8000, samples: (0..8000).map(|i| (i as f32).sin() * v).collect() };
                items.iter().try_for_each(|(id, _)| on_clip(*id, noise(if *id == 2 { 0.004 } else { 0.4 })))
            }
        }
        let mut s = setup();
        let opts =
            Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25, origin: Origin::Speech, subtitles: false, version: None, speakers: true, voices: None };
        let engines = Engines { asr: &asr("ja"), translator: &mut translator(8, 4), tts: &Mute, prints: None };
        let dub = prepare(&s.media, &mut s.cache, engines, &opts, &mut |_, _, _| {}).await.unwrap();
        assert_eq!(dub.lines.iter().filter(|l| l.clip.is_none()).map(|l| l.line.id).collect::<Vec<_>>(), [2]);
        assert_eq!((dub.clips(s.cache.clips()).unwrap().len(), dub.translated().len()), (3, 4), "the translation is still exported");
        assert!(dub.gain < 1.0, "the test film's quiet tone lowers the loud voice: {}", dub.gain);
    }

    #[tokio::test]
    async fn a_failed_run_keeps_its_work() {
        let mut s = setup();
        let crash = FakeTts { crash_after: Some(2), ..Default::default() };
        assert!(go(&mut s, &asr("ja"), &mut translator(8, 4), &crash).await.is_err());
        let (mut tr, tts) = (translator(8, 4), FakeTts::default());
        go(&mut s, &asr("ja"), &mut tr, &tts).await.unwrap();
        assert_eq!((tr.calls, tts.spoken.lock().unwrap().len()), (0, 2));
    }

    #[tokio::test(start_paused = true)]
    async fn a_skipped_line_is_asked_again_and_a_dead_translator_is_reported() {
        let mut s = setup();
        let mut tr = FakeTranslator { skip_once: Some(2), ..translator(8, 4) };
        let dub = go(&mut s, &asr("ja"), &mut tr, &FakeTts::default()).await.unwrap();
        assert!(dub.lines.iter().all(|l| !l.translation.is_empty()));

        let mut s = setup();
        let mut dead = FakeTranslator { fail_after: 0, ..translator(8, 4) };
        let e = format!("{:#}", go(&mut s, &asr("ja"), &mut dead, &FakeTts::default()).await.unwrap_err());
        assert!(e.contains("run the same command to continue") && e.contains("usage limit"), "{e}");
        assert_eq!(dead.calls, 3);
    }

    #[tokio::test]
    async fn speech_already_in_the_target_language_is_not_dubbed() {
        let e = go(&mut setup(), &asr("bn"), &mut translator(8, 4), &FakeTts::default()).await.unwrap_err();
        assert!(e.to_string().contains("already in Bengali"));
    }

    #[tokio::test]
    async fn the_dubbed_copy_has_one_more_track_and_the_original_is_untouched() {
        let mut s = setup();
        let before = std::fs::read(&s.media.path).unwrap();
        let dub = go(&mut s, &asr("ja"), &mut translator(8, 4), &FakeTts::default()).await.unwrap();
        let clips = dub.clips(s.cache.clips()).unwrap().iter().map(|(at, a)| crate::mix::Clip::new(*at, a)).collect();
        let out = s.media.dubbed_path();
        let bn = lang::target("bn").unwrap();
        s.media.write_dubbed(&out, bn, crate::mix::Mixer::new(clips, 0.15), &false.into()).unwrap();
        assert_eq!(std::fs::read(&s.media.path).unwrap(), before);
        let copy = Media::open(&out).unwrap();
        assert_eq!(copy.audio_tracks, 2);
        assert!((copy.seconds - 30.0).abs() < 0.2, "{}", copy.seconds);
        let tags =
            media::run(Command::new("ffprobe").args(["-v", "error", "-select_streams", "a:1", "-show_entries", "stream_tags=language,title", "-of", "csv=p=0"]).arg(&out)).unwrap();
        assert_eq!(String::from_utf8(tags).unwrap().trim(), "ben,Bengali (Anuvox dub)");
        assert!(s.media.write_dubbed(&s.media.path, bn, crate::mix::Mixer::new(vec![], 0.15), &false.into()).is_err());
        let late = s._dir.path().join("stopped.mkv");
        assert!(s.media.write_dubbed(&late, bn, crate::mix::Mixer::new(vec![], 0.15), &true.into()).is_err());
        let left: Vec<_> = std::fs::read_dir(s._dir.path()).unwrap().flatten().map(|f| f.file_name()).filter(|n| n.to_string_lossy().starts_with(".anuvox")).collect();
        assert!(!late.exists() && left.is_empty(), "nothing is left of a stopped copy: {left:?}");
    }
}
