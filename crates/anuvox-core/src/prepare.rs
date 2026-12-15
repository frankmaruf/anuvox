//! "Prepare in advance": turns a local file into a finished dub, stage by stage.

use crate::{
    Line,
    cache::{Cache, Translation, key},
    engine::{Asr, Audio, Misaligned, Region, TranslateItem, Translator, Tts},
    fit::{self, Fit},
    lang::Lang,
    media::{self, Media},
    mix, timing, wav,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

/// Raised when line building changes, so that old transcripts are made again.
const TIMING_VERSION: &str = "timing-2";
const LINES_PER_BATCH: usize = 40;
const WINDOWS_PER_RUN: usize = 48;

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
}

fn unchanged() -> f32 {
    1.0
}

/// Below this a clip is silence: voice engines sometimes fail on one-letter lines.
const SILENT_DB: f64 = -40.0;

impl Dub {
    /// Reads all clips at their final loudness, with the time each one starts.
    pub fn clips(&self, folder: &Path) -> Result<Vec<(f64, Audio)>> {
        self.lines
            .iter()
            .filter_map(|l| Some((l.start, l.clip.as_ref()?)))
            .map(|(start, name)| {
                let mut a = wav::read(&folder.join(name)).context("the dub is incomplete; run prepare again")?;
                a.samples.iter_mut().for_each(|s| *s = mix::amplify(*s, self.gain));
                Ok((start, a))
            })
            .collect()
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
}

pub struct Options {
    pub target: Lang,
    /// Spoken language, when the user overrides detection.
    pub source: Option<String>,
    pub max_rate: f64,
}

pub struct Engines<'a> {
    pub asr: &'a dyn Asr,
    pub translator: &'a mut dyn Translator,
    pub tts: &'a dyn Tts,
}

/// Progress for people: which stage, and how far along it is.
pub type Report<'a> = &'a mut (dyn FnMut(&str, usize, usize) + Send);

/// Recognizes the speech of a file, without translating it.
pub async fn transcript(media: &Media, cache: &Cache, asr: &dyn Asr, source: Option<&str>, report: Report<'_>) -> Result<(String, Vec<Line>)> {
    let (_, lang, lines) = transcribe(media, cache, asr, source, report).await?;
    Ok((lang, lines))
}

pub async fn prepare(media: &Media, cache: &mut Cache, engines: Engines<'_>, opts: &Options, report: Report<'_>) -> Result<Dub> {
    let Engines { asr, translator, tts } = engines;
    let (transcript, source, lines) = transcribe(media, cache, asr, opts.source.as_deref(), report).await?;
    if source == opts.target.code {
        bail!("the speech is already in {}, so there is nothing to dub", opts.target.name);
    }
    let slots: HashMap<u32, f64> = (0..lines.len()).map(|i| (lines[i].id, fit::slot(&lines, i, media.seconds))).collect();

    let mut texts = translate(cache, translator, &transcript, &lines, &slots, opts.target, report).await?;
    let mut spoken = speak(cache, tts, &texts, opts.target, report).await?;

    // Lines too long even at the fastest rate get one shorter translation.
    let engine = translator.id();
    let long: Vec<TranslateItem> = lines
        .iter()
        .filter_map(|l| {
            let (t, s) = (texts.get(&l.id)?, spoken.get(&l.id)?);
            let too_long = fit::fit(s.seconds, slots[&l.id], opts.max_rate) == Fit::TooLong && !t.shortened;
            too_long.then(|| TranslateItem { id: l.id, text: l.text.clone(), seconds: slots[&l.id], too_long: Some(t.text.clone()) })
        })
        .collect();
    for (n, batch) in long.chunks(LINES_PER_BATCH).enumerate() {
        report("Shortening lines that are too long", n * LINES_PER_BATCH, long.len());
        // A failure here is not worth losing the run for: the longer text still works.
        match translator.translate(batch).await {
            Ok(rows) => {
                let wanted: HashSet<u32> = batch.iter().map(|i| i.id).collect();
                let rows: Vec<_> = rows.into_iter().filter(|(id, t)| wanted.contains(id) && !t.trim().is_empty()).collect();
                cache.save_translations(&transcript, &engine, opts.target.code, &rows, true)?;
                texts.extend(rows.into_iter().map(|(id, text)| (id, Translation { text, shortened: true })));
            }
            Err(e) => tracing::warn!("shortening failed, keeping the longer lines: {e:#}"),
        }
    }
    if !long.is_empty() {
        report("Shortening lines that are too long", long.len(), long.len());
        spoken = speak(cache, tts, &texts, opts.target, report).await?;
    }

    // Fit each clip to its time and place it.
    let mut clips: HashMap<u32, (String, f64, f64)> = HashMap::new();
    for (id, Spoken { name, seconds, .. }) in &spoken {
        let rate = match fit::fit(*seconds, slots[id], opts.max_rate) {
            Fit::Natural => 1.0,
            Fit::Faster(r) => r,
            Fit::TooLong => opts.max_rate,
        };
        let placed = if rate > 1.001 {
            let quick = name.replace(".wav", &format!(".x{:04}.wav", (rate * 1000.0).round() as u32));
            let file = cache.clips().join(&quick);
            if !file.exists() {
                media::faster(&cache.clips().join(name), &file, rate)?;
            }
            (quick, wav::read(&file)?.seconds(), rate)
        } else {
            (name.clone(), *seconds, 1.0)
        };
        clips.insert(*id, placed);
    }
    let order: Vec<_> = lines.iter().filter_map(|l| clips.get(&l.id).map(|c| (l.id, l.start, c.1))).collect();
    let starts: HashMap<u32, f64> = fit::place(&order).into_iter().map(|p| (p.id, p.start)).collect();

    let film = speech_level(media, cache, &transcript, &lines).await?;
    let voice = mix::median(spoken.values().map(|s| s.level).collect());
    let dub = Dub {
        gain: voice.map_or(1.0, |v| mix::match_level(film, v)),
        source,
        target: opts.target.code.into(),
        made_with: format!("{engine} + {}", tts.id()),
        lines: lines
            .into_iter()
            .map(|line| {
                let clip = clips.remove(&line.id);
                DubLine {
                    translation: texts.get(&line.id).map(|t| t.text.clone()).unwrap_or_default(),
                    start: starts.get(&line.id).copied().unwrap_or(line.start),
                    seconds: clip.as_ref().map_or(0.0, |c| c.1),
                    rate: clip.as_ref().map_or(1.0, |c| c.2),
                    clip: clip.map(|c| c.0),
                    line,
                }
            })
            .collect(),
    };
    cache.save_dub(&media.id, &dub)?;
    Ok(dub)
}

async fn transcribe(media: &Media, cache: &Cache, asr: &dyn Asr, source: Option<&str>, report: Report<'_>) -> Result<(String, String, Vec<Line>)> {
    if media.audio_tracks == 0 {
        bail!("{} has no sound, so there is nothing to dub", media.path.display());
    }
    if media.seconds <= 0.0 {
        bail!("{} has no known length, so it cannot be prepared", media.path.display());
    }
    let id = key(&[&media.id, &asr.id(), TIMING_VERSION, source.unwrap_or("auto")]);
    if let Some((lang, lines)) = cache.transcript(&id)? {
        report("Transcript (from cache)", lines.len(), lines.len());
        return Ok((id, lang, lines));
    }
    let dir = tempfile::tempdir()?;
    let audio = dir.path().join("audio.wav");
    report("Reading audio", 0, 1);
    let (m, a) = (media.clone(), audio.clone());
    tokio::task::spawn_blocking(move || m.extract_speech(&a)).await??;

    report("Finding speech", 0, 1);
    let regions = asr.detect_speech(&audio).await?;
    let windows = timing::windows(&regions, media.seconds);
    let Some(longest) = windows.iter().take(8).max_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start))) else {
        bail!("no speech found in {}", media.path.display());
    };
    let cut = |name: String, w: &Region| -> Result<PathBuf> {
        let path = dir.path().join(name);
        wav::write(&path, &wav::read_part(&audio, w.start, w.end)?)?;
        Ok(path)
    };
    let lang = match source {
        Some(l) => l.to_string(),
        None => asr.detect_language(&cut("language.wav".into(), longest)?).await?,
    };
    let mut segments = Vec::with_capacity(windows.len());
    for (n, group) in windows.chunks(WINDOWS_PER_RUN).enumerate() {
        report("Recognizing speech", n * WINDOWS_PER_RUN, windows.len());
        let files = group.iter().enumerate().map(|(i, w)| cut(format!("w{i:03}.wav"), w)).collect::<Result<Vec<_>>>()?;
        let got = asr.transcribe(&files.iter().map(PathBuf::as_path).collect::<Vec<_>>(), &lang).await?;
        if got.len() != group.len() {
            bail!("speech recognition returned {} results for {} windows", got.len(), group.len());
        }
        segments.extend(got);
    }
    let lines = timing::lines(&windows, &segments, &regions);
    if lines.is_empty() {
        bail!("speech was found but no words were recognized");
    }
    report("Recognizing speech", windows.len(), windows.len());
    cache.save_transcript(&id, &media.id, &lang, &lines)?;
    Ok((id, lang, lines))
}

/// The film's own loudness while its lines are spoken.
async fn speech_level(media: &Media, cache: &Cache, transcript: &str, lines: &[Line]) -> Result<f64> {
    if let Some(level) = cache.speech_level(transcript)? {
        return Ok(level);
    }
    let dir = tempfile::tempdir()?;
    let wav = dir.path().join("audio.wav");
    let (m, w) = (media.clone(), wav.clone());
    tokio::task::spawn_blocking(move || m.extract_speech(&w)).await??;
    let levels = lines.iter().map(|l| Ok(mix::level(&wav::read_part(&wav, l.start, l.end)?.samples))).collect::<Result<Vec<_>>>()?;
    let level = mix::median(levels).unwrap_or(0.0);
    cache.save_speech_level(transcript, level)?;
    Ok(level)
}

async fn translate(
    cache: &mut Cache,
    translator: &mut dyn Translator,
    transcript: &str,
    lines: &[Line],
    slots: &HashMap<u32, f64>,
    target: Lang,
    report: Report<'_>,
) -> Result<HashMap<u32, Translation>> {
    let engine = translator.id();
    let mut have = cache.translations(transcript, &engine, target.code)?;
    for round in 0..2 {
        let missing: Vec<_> =
            lines.iter().filter(|l| !have.contains_key(&l.id)).map(|l| TranslateItem { id: l.id, text: l.text.clone(), seconds: slots[&l.id], too_long: None }).collect();
        if missing.is_empty() {
            break;
        }
        if round > 0 {
            tracing::warn!("{} lines came back without a translation, asking again", missing.len());
        }
        for batch in missing.chunks(LINES_PER_BATCH) {
            report("Translating", have.len(), lines.len());
            let rows = with_retry(translator, batch)
                .await
                .with_context(|| format!("translation stopped after {} of {} lines. Finished lines are saved; run the same command to continue", have.len(), lines.len()))?;
            let wanted: HashSet<u32> = batch.iter().map(|i| i.id).collect();
            let rows: Vec<_> = rows.into_iter().filter(|(id, t)| wanted.contains(id) && !t.trim().is_empty()).collect();
            cache.save_translations(transcript, &engine, target.code, &rows, false)?;
            have.extend(rows.into_iter().map(|(id, text)| (id, Translation { text, shortened: false })));
        }
    }
    report("Translating", have.len(), lines.len());
    Ok(have)
}

async fn with_retry(translator: &mut dyn Translator, batch: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
    let mut wait = Duration::from_millis(500);
    for _ in 0..2 {
        match translator.translate(batch).await {
            Ok(rows) => return Ok(rows),
            Err(e) => tracing::warn!("translation failed, trying again: {e:#}"),
        }
        tokio::time::sleep(wait).await;
        wait *= 6;
    }
    translator.translate(batch).await
}

struct Spoken {
    name: String,
    seconds: f64,
    /// Loudness in dB.
    level: f64,
}

/// Speaks every text that has no clip yet; returns the audible clips.
async fn speak(cache: &Cache, tts: &dyn Tts, texts: &HashMap<u32, Translation>, target: Lang, report: Report<'_>) -> Result<HashMap<u32, Spoken>> {
    let engine = tts.id();
    let names: HashMap<u32, String> = texts.iter().map(|(id, t)| (*id, Cache::clip_name(&key(&[&engine, target.code, &t.text])))).collect();
    let mut todo: Vec<(u32, String)> = Vec::new();
    let mut seen = HashSet::new();
    for (id, t) in texts {
        if !cache.clips().join(&names[id]).exists() && seen.insert(&names[id]) {
            todo.push((*id, t.text.clone()));
        }
    }
    todo.sort();
    let total = texts.len();
    let mut done = total - todo.len();
    report("Speaking", done, total);
    if !todo.is_empty() {
        let mut made = Vec::new();
        let folder = cache.clips();
        let result = tts
            .speak(&todo, target, &mut |id, audio| {
                let path = folder.join(names.get(&id).context("the voice engine returned an unknown line")?);
                // A silent clip is stored too, so the line is not tried forever; it is skipped below.
                wav::write(&path, &wav::trim(&audio))?;
                made.push(path);
                done += 1;
                report("Speaking", done, total);
                Ok(())
            })
            .await;
        if let Err(e) = result {
            if e.is::<Misaligned>() {
                made.into_iter().try_for_each(std::fs::remove_file)?;
            }
            return Err(e);
        }
    }
    let mut out = HashMap::new();
    for (id, name) in names {
        let path = cache.clips().join(&name);
        if !path.exists() {
            tracing::warn!("line {id} has no voice clip; the original is heard there");
            continue;
        }
        let clip = wav::read(&path)?;
        let (seconds, level) = (clip.seconds(), mix::level(&clip.samples));
        if seconds > 0.05 && level > SILENT_DB {
            out.insert(id, Spoken { name, seconds, level });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{Segment, Token},
        lang,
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
        let opts = Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25 };
        prepare(&s.media, &mut s.cache, Engines { asr, translator: tr, tts }, &opts, &mut |_, _, _| {}).await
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
        let opts = Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25 };
        let engines = Engines { asr: &asr("ja"), translator: &mut translator(8, 4), tts: &Miscounts };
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
        let opts = Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25 };
        let engines = Engines { asr: &asr("ja"), translator: &mut translator(8, 4), tts: &Mute };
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
        s.media.write_dubbed(&out, bn, crate::mix::Mixer::new(clips, 0.15)).unwrap();
        assert_eq!(std::fs::read(&s.media.path).unwrap(), before);
        let copy = Media::open(&out).unwrap();
        assert_eq!(copy.audio_tracks, 2);
        assert!((copy.seconds - 30.0).abs() < 0.2, "{}", copy.seconds);
        let tags =
            media::run(Command::new("ffprobe").args(["-v", "error", "-select_streams", "a:1", "-show_entries", "stream_tags=language,title", "-of", "csv=p=0"]).arg(&out)).unwrap();
        assert_eq!(String::from_utf8(tags).unwrap().trim(), "ben,Bengali (Anuvox dub)");
        assert!(s.media.write_dubbed(&s.media.path, bn, crate::mix::Mixer::new(vec![], 0.15)).is_err());
    }
}
