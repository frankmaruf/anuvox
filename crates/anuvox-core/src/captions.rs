//! Subtitles made by Anuvox (FR-ASR-009): what is said in a film, heard and translated as for a dub,
//! but written down instead of spoken. Everything heard and translated is kept where dubs keep
//! it, so what is known already costs nothing.

use crate::{
    Line,
    cache::Cache,
    engine::{Asr, Hopeless, TranslateItem, Translator},
    fit,
    lang::{self, Lang},
    media::Media,
    online,
    pieces::{Ear, Heard, LINES_PER_BATCH, Step, Want, ask},
    prepare::{Options, Origin},
    srt,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};

/// The folder of all of them, beside the database.
pub const FOLDER: &str = "made-subtitles";
/// The file is not written more often than this while it grows.
const TELL_EVERY: Duration = Duration::from_secs(4);
/// Pieces that go into one question at most, as for a dub.
const TOGETHER: usize = 4;
/// More letters than this do not fit into two lines on the screen.
const LETTERS: usize = 84;
/// Nobody reads a word that is shown for less time.
const SHORTEST: f64 = 1.0;

/// Subtitles on their way.
#[derive(Clone, Debug, PartialEq)]
pub struct Captions {
    pub lines: Vec<Line>,
    pub step: Step,
    /// How much of the film they cover, 0.0 to 1.0.
    pub done: f64,
    pub whole: bool,
}

/// Those of a film that are there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    /// Language code.
    pub language: String,
    pub whole: bool,
    pub file: PathBuf,
}

/// Their file for a film, one of its sound tracks and a language.
pub fn file(cache: &Cache, key: &str, track: usize, target: &str) -> PathBuf {
    let track = if track == 0 { String::new() } else { format!(".{}", track + 1) };
    cache.folder(FOLDER).join(format!("{}{track}.{target}.srt", online::file_stem(key)))
}

/// The language of a file, if Anuvox has made it.
pub fn language_of(file: &Path) -> Option<Lang> {
    let ours = file.parent()?.file_name()? == FOLDER && file.extension()? == "srt";
    let code = Path::new(file.file_stem()?).extension()?.to_str()?.to_string();
    lang::target(&code).ok().filter(|_| ours)
}

fn note(file: &Path) -> String {
    format!("captions {}", file.file_name().unwrap_or_default().to_string_lossy())
}

/// Writes them down as far as they go. Written aside and swapped, so a player never reads half.
pub fn save(cache: &Cache, file: &Path, made: &Captions) -> Result<()> {
    use std::io::Write;
    let folder = file.parent().context("no folder")?;
    std::fs::create_dir_all(folder)?;
    let mut new = tempfile::NamedTempFile::new_in(folder)?;
    new.write_all(srt::write(&made.lines).as_bytes())?;
    new.persist(file)?;
    cache.keep(&note(file), &made.whole)
}

/// All that were made for a film with this sound track.
pub fn made(cache: &Cache, key: &str, track: usize) -> Vec<Made> {
    let one = |l: &Lang| {
        let file = file(cache, key, track, l.code);
        file.is_file().then(|| Made { language: l.code.into(), whole: cache.recall(&note(&file)).ok().flatten().unwrap_or(false), file })
    };
    lang::TARGETS.iter().filter_map(one).collect()
}

/// A line as it is shown: long ones in parts, each as long as its share of the letters.
fn shown(line: &Line, text: &str, until: f64) -> Vec<Line> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let letters: usize = words.iter().map(|w| w.chars().count() + 1).sum();
    let parts = letters.div_ceil(LETTERS).clamp(1, words.len().max(1));
    let mut texts = vec![String::new()];
    let mut before = 0;
    for w in words {
        let n = w.chars().count() + 1;
        // By the middle of the word, so that the parts come out alike.
        if (before + n / 2) * parts / letters >= texts.len() && texts.len() < parts {
            texts.push(String::new());
        }
        let now = texts.last_mut().expect("there is always one");
        if !now.is_empty() {
            now.push(' ');
        }
        now.push_str(w);
        before += n;
    }
    let end = line.end.max((line.start + SHORTEST).min(until));
    let (all, mut at) = (texts.iter().map(|t| t.chars().count()).sum::<usize>().max(1) as f64, line.start);
    let mut out = Vec::with_capacity(texts.len());
    for t in texts {
        let to = at + (end - line.start) * t.chars().count() as f64 / all;
        out.push(Line { start: at, end: to, text: t, ..line.clone() });
        at = to;
    }
    out
}

/// Told whenever there are more; an error ends the work.
pub type Tell<'a> = &'a mut dyn FnMut(&Captions) -> Result<()>;

struct Work<'a, 't> {
    ear: Ear<'a>,
    media: &'a Media,
    cache: &'a Cache,
    target: Lang,
    ready: RefCell<BTreeMap<usize, Vec<Line>>>,
    told: Cell<Option<Instant>>,
    tell: RefCell<Tell<'t>>,
}

/// Makes subtitles for the whole film, beginning where it is being watched. `translator` may be
/// missing: a film that speaks the language already only has to be heard.
pub async fn make(
    media: &Media,
    cache: &Cache,
    (asr, translator): (&dyn Asr, Result<&mut dyn Translator>),
    target: Lang,
    source: Option<&str>,
    want: watch::Receiver<Want>,
    tell: Tell<'_>,
) -> Result<()> {
    let mut ear = Ear::hearing(media, cache, asr, source, true)?;
    // A dub that was made from subtitles has its words translated already. Not one that speaks
    // subtitles in this very language: those are there to be shown, and somebody asked for others.
    let dub = cache.dubs(&media.id)?.into_iter().map(|d| d.dub).find(|d| d.target == target.code && d.track == media.track);
    let read = dub.and_then(|d| d.subtitles).filter(|s| !s.language.as_deref().is_some_and(|l| lang::same(l, target.code)));
    if let Some(s) = read.filter(|_| source.is_none()) {
        let origin = Origin::Subtitles(Some(s.pick));
        let opts = Options { target, source: None, max_rate: 1.0, origin, subtitles: true, version: None, speakers: false, voices: None };
        if let Err(e) = ear.take_subtitles(&opts, None, &cache.folder("subtitles")).await {
            tracing::info!("the film is listened to for its subtitles: {e:#}");
        }
    }
    let work = Work { ear, media, cache, target, ready: RefCell::default(), told: Cell::default(), tell: RefCell::new(tell) };
    let (send, heard) = mpsc::channel(TOGETHER * 2);
    tokio::try_join!(work.listen(want, send), work.translate(translator, heard))?;
    if work.ready.borrow().values().all(Vec::is_empty) {
        return Err(Hopeless(format!("no speech found in {}", media.path.display())).into());
    }
    work.show(Step::Translating, true)
}

impl Work<'_, '_> {
    async fn listen(&self, want: watch::Receiver<Want>, out: mpsc::Sender<(usize, Heard)>) -> Result<()> {
        let mut begun = BTreeSet::new();
        loop {
            let at = want.borrow().position.clamp(0.0, self.media.seconds);
            let first = self.ear.at(at).await?;
            let Some(k) = (first..self.ear.count()).chain(0..first).find(|k| !begun.contains(k)) else { return Ok(()) };
            begun.insert(k);
            let heard = self.ear.hear(k).await?;
            if out.send((k, heard)).await.is_err() {
                return Ok(()); // the other stage has failed and says why
            }
        }
    }

    async fn translate(&self, translator: Result<&mut dyn Translator>, mut from: mpsc::Receiver<(usize, Heard)>) -> Result<()> {
        let mut translator = Some(translator);
        let mut usable: Option<&mut dyn Translator> = None;
        let mut group = Vec::new();
        while from.recv_many(&mut group, TOGETHER).await > 0 {
            let speaks = self.ear.language().unwrap_or_default();
            let as_heard = self.ear.subtitles().is_none() && lang::same(&speaks, self.target.code);
            if !as_heard && usable.is_none() && group.iter().any(|(_, h)| !h.lines.is_empty()) {
                let t = translator.take().context("no translator")??;
                t.learn(self.cache.recall(&format!("terms {} {}", self.media.id, self.target.code))?.unwrap_or_default());
                usable = Some(t);
            }
            if let Some(t) = usable.as_deref_mut().filter(|_| !as_heard) {
                self.find_words(t, &group).await?;
            }
            for (k, h) in group.drain(..) {
                let texts = match usable.as_deref().filter(|_| !as_heard) {
                    Some(t) => self.cache.translations(&h.transcript, &t.id(), self.target.code)?,
                    None => Default::default(),
                };
                let one = |(i, l): (usize, &Line)| {
                    // A line nobody could translate is shown as it was said.
                    let text = texts.get(&l.id).map_or(l.text.as_str(), |t| t.text.as_str());
                    shown(l, text, h.lines.get(i + 1).map_or(h.end, |n| n.start))
                };
                self.ready.borrow_mut().insert(k, h.lines.iter().enumerate().flat_map(one).collect());
            }
            self.show(if as_heard { Step::Listening } else { Step::Translating }, false)?;
        }
        Ok(())
    }

    async fn find_words(&self, translator: &mut dyn Translator, group: &[(usize, Heard)]) -> Result<()> {
        let engine = translator.id();
        for round in 0..2 {
            let mut missing = Vec::new();
            for (_, h) in group {
                let have = self.cache.translations(&h.transcript, &engine, self.target.code)?;
                let item = |(i, l): (usize, &Line)| TranslateItem { id: l.id, text: l.text.clone(), seconds: fit::slot(&h.lines, i, h.end), too_long: None };
                missing.extend(h.lines.iter().enumerate().filter(|(_, l)| !have.contains_key(&l.id)).map(item));
            }
            if missing.is_empty() {
                break;
            }
            if round > 0 {
                tracing::warn!("{} lines came back without a translation, asking again", missing.len());
            }
            for batch in missing.chunks(LINES_PER_BATCH) {
                let rows = ask(translator, self.cache, &self.media.id, self.target.code, batch, true).await.context("translation stopped. Finished lines are saved")?;
                for (_, h) in group {
                    let asked = |id: u32| batch.iter().any(|b| b.id == id) && h.lines.iter().any(|l| l.id == id);
                    let own: Vec<_> = rows.iter().filter(|(id, t)| asked(*id) && !t.trim().is_empty()).cloned().collect();
                    self.cache.save_translations(&h.transcript, &engine, self.target.code, &own, false)?;
                }
            }
        }
        Ok(())
    }

    fn show(&self, step: Step, whole: bool) -> Result<()> {
        let ready = self.ready.borrow();
        let lines: Vec<Line> = ready.values().flatten().cloned().collect();
        if !whole && (lines.is_empty() || self.told.get().is_some_and(|t| t.elapsed() < TELL_EVERY)) {
            return Ok(());
        }
        self.told.set(Some(Instant::now()));
        let done = if whole { 1.0 } else { ready.len() as f64 / self.ear.count() as f64 };
        (self.tell.borrow_mut())(&Captions { lines, step, done, whole })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_shown_in_parts_and_short_ones_long_enough() {
        let line = Line { id: 3, start: 10.0, end: 16.0, text: String::new(), speaker: None };
        let text = "one two three four five six seven eight nine ten ".repeat(3);
        let parts = shown(&line, &text, 20.0);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" "), text.trim());
        assert!(parts.iter().all(|p| p.text.chars().count() <= LETTERS + 8) && parts[0].end == parts[1].start && (parts[1].end - 16.0).abs() < 1e-9, "{parts:?}");
        let short = Line { end: 10.2, ..line };
        assert_eq!(shown(&short, "Oh!", 20.0)[0].end, 11.0);
        assert_eq!(shown(&short, "Oh!", 10.5)[0].end, 10.5, "not into the next line");
        assert_eq!(shown(&short, "", 20.0).len(), 1);
    }

    #[test]
    fn a_file_says_its_language_and_only_in_its_folder() {
        assert_eq!(language_of(Path::new("/d/made-subtitles/abc.2.bn.srt")).unwrap().name, "Bengali");
        assert!(language_of(Path::new("/films/abc.bn.srt")).is_none());
        assert!(language_of(Path::new("/d/made-subtitles/abc.xx.srt")).is_none());
    }
}
