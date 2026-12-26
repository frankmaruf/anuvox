//! A dub is made of pieces of about a minute, so that the first lines of a film can be heard
//! while the rest is still being made. How it works and why: M3-progress.md.

use crate::{
    Line,
    cache::{Cache, Translation, key},
    engine::{Asr, Hopeless, Misaligned, Prints, Region, TranslateItem, Translator, Tts},
    fit::{self, Fit},
    lang::Lang,
    media::{self, Media},
    mix,
    prepare::{Dub, DubLine, Engines, Options, Origin},
    speakers::{self, Cast, Kind},
    subtitles::{self, Heard as Sampled, Offer, Pick, Subtitles, Sync, Unfit},
    timing, wav,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Notify, mpsc, watch};

const PIECE: f64 = 60.0;
/// A piece may end this much earlier or later, where the silence is longest.
const REACH: f64 = 10.0;
/// Raised when pieces or their lines are made differently, so that old transcripts are made again.
const VERSION: &str = "pieces-1";
/// Line numbers are the piece times this, plus the place in it.
const NUMBERS: u32 = 1000;
/// How much is made ahead of the film. Less, and talkative scenes catch up with the voice.
const AHEAD: f64 = 300.0;
pub(crate) const LINES_PER_BATCH: usize = 40;
/// Recognition runs this many windows at a time, so that the voice can come in between.
const WINDOWS_PER_RUN: usize = 4;
/// A jump makes the voice turn to the new place when that needs words within this time.
const NEEDED_SOON: f64 = 60.0;
const NOTE_EVERY: Duration = Duration::from_secs(5);
/// So many lines of a piece are spoken in the order of the film, whoever says them.
const FIRST_IN_TURN: usize = 4;
/// Below this a clip is silence: voice engines sometimes fail on one-letter lines.
const SILENT_DB: f64 = -40.0;
/// From this on the recognizer is believed when it names the language.
const SURE: f64 = 0.8;
/// So many lines decide how loud the voice is. Later ones must not change what is being heard.
const LINES_FOR_LEVEL: usize = 10;

/// What is wanted at this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    /// Where the film is.
    pub position: f64,
    /// Goes up with every jump, as opposed to playing on.
    pub jumps: u64,
    /// The whole film, not only what comes next.
    pub whole: bool,
}

/// What is being done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Listening,
    Translating,
    Speaking,
}

/// Told after every change: the dub as it is now.
pub type Tell<'a> = &'a mut (dyn FnMut(&Dub, Step) + Send);

/// Joins stretches that touch, in order.
fn join(mut all: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (a, b) in all {
        match out.last_mut() {
            Some(last) if a <= last.1 + 0.01 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Whether one of the stretches holds all of this.
fn covers(ready: &[(f64, f64)], from: f64, to: f64) -> bool {
    ready.iter().any(|(a, b)| *a <= from + 0.01 && *b >= to - 0.01)
}

/// Subtitles that could not be read.
#[derive(Debug)]
struct Unreadable(String);

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreadable {}

/// Subtitles in the language of the dub: they are spoken as they are written.
struct AsWritten;

#[async_trait::async_trait]
impl Translator for AsWritten {
    fn id(&self) -> String {
        "as written".into()
    }
    async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
        Ok(items.iter().map(|i| (i.id, i.too_long.clone().unwrap_or_else(|| i.text.clone()))).collect())
    }
}

/// The part of the work that needs neither translation nor voice.
pub(crate) struct Ear<'a> {
    media: &'a Media,
    cache: &'a Cache,
    asr: &'a dyn Asr,
    /// The spoken language as the user named it, for this film from now on (FR-ASR-002).
    source: Option<String>,
    /// Speech recognition and voice share the graphics chip. At the same time both are slow.
    chip: Mutex<()>,
    /// The voice waits for the chip. It goes first: what it makes is heard soonest.
    voice_waits: Cell<bool>,
    chip_free: Notify,
    borders: RefCell<BTreeMap<usize, f64>>,
    language: RefCell<Option<String>>,
    /// Subtitles that are read instead of listening, and where they belong.
    written: Option<(Subtitles, Sync)>,
    /// Tells speakers apart, when there is something to do it with.
    prints: Option<&'a dyn Prints>,
    cast: RefCell<Cast>,
}

/// What is known of subtitles once they have been held against the speech.
#[derive(Serialize, Deserialize)]
enum Held {
    Fits(Sync),
    Unfit(String),
}

/// The sound of one piece and the speech in it.
struct Sound {
    dir: tempfile::TempDir,
    wav: PathBuf,
    regions: Vec<Region>,
    windows: Vec<Region>,
}

impl Sound {
    fn cut(&self, name: &str, w: &Region) -> Result<PathBuf> {
        let path = self.dir.path().join(name);
        wav::write(&path, &wav::read_part(&self.wav, w.start, w.end)?)?;
        Ok(path)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Heard {
    start: f64,
    pub end: f64,
    pub transcript: String,
    pub lines: Vec<Line>,
}

impl<'a> Ear<'a> {
    pub fn new(media: &'a Media, cache: &'a Cache, asr: &'a dyn Asr, source: Option<&'a str>) -> Result<Ear<'a>> {
        Ear::hearing(media, cache, asr, source, true)
    }

    /// As `new`; a language named with `keep` false counts for this run only, as when an older
    /// version is gone on with: choosing it does not undo what the film was last said to speak.
    pub fn hearing(media: &'a Media, cache: &'a Cache, asr: &'a dyn Asr, source: Option<&'a str>, keep: bool) -> Result<Ear<'a>> {
        if media.audio_tracks == 0 {
            return Err(Hopeless(format!("{} has no sound, so there is nothing to dub", media.path.display())).into());
        }
        if media.seconds <= 0.0 {
            return Err(Hopeless(format!("{} has no known length, so it cannot be prepared", media.path.display())).into());
        }
        // A language named once counts for the film from then on, so that its pieces are all
        // heard in it and found again under the same name.
        let named = format!("spoken {}/{}", media.id, media.track);
        // Naming the language that was found by listening changes nothing: no new dub, no new
        // translation for a click on what is marked already.
        let track = if media.track == 0 { String::new() } else { format!("/{}", media.track + 1) };
        let found: Option<String> = cache.recall(&format!("language {}{track} {} {VERSION}", media.id, asr.id()))?;
        let source = source.map(|s| if found.as_deref().is_some_and(|f| crate::lang::same(f, s)) { "" } else { s });
        // Named as nothing: found by listening again, as before it was named.
        let source = match source {
            Some(s) => {
                if keep && cache.recall::<String>(&named)?.as_deref() != Some(s) {
                    cache.keep(&named, &s.to_string())?;
                }
                Some(s.to_string()).filter(|s| !s.is_empty())
            }
            None => cache.recall::<String>(&named)?.filter(|s| !s.is_empty()),
        };
        let ear = Ear {
            media,
            cache,
            asr,
            source,
            chip: Mutex::new(()),
            voice_waits: Cell::new(false),
            chip_free: Notify::new(),
            borders: RefCell::default(),
            language: RefCell::default(),
            written: None,
            prints: None,
            cast: RefCell::default(),
        };
        *ear.borders.borrow_mut() = cache.recall(&ear.note("borders"))?.unwrap_or_default();
        *ear.language.borrow_mut() = ear.source.clone().or(cache.recall(&ear.note("language"))?);
        Ok(ear)
    }

    /// The name under which something about this film is kept.
    fn note(&self, what: &str) -> String {
        format!("{what} {}{} {} {VERSION}", self.media.id, self.other_track(), self.asr.id())
    }

    pub fn count(&self) -> usize {
        // The last piece takes a rest of less than half a piece with it.
        ((self.media.seconds / PIECE).round() as usize).max(1)
    }

    /// The spoken language, once it is known; of subtitles, theirs, which may be unknown.
    pub fn language(&self) -> Option<String> {
        match &self.written {
            Some((s, _)) => Some(s.offer.language.clone().unwrap_or_default()),
            None => self.language.borrow().clone(),
        }
    }

    /// The subtitles that are read, if they are.
    pub fn subtitles(&self) -> Option<&Subtitles> {
        self.written.as_ref().map(|w| &w.0)
    }

    /// Reads the film's subtitles instead of listening, if they fit it. `before` is the source
    /// of a dub that is being continued.
    pub async fn take_subtitles(&mut self, opts: &Options, before: Option<Option<&Pick>>, folder: &Path) -> Result<()> {
        let target = opts.target.code;
        let (first, must) = match &opts.origin {
            Origin::Speech => return Ok(()),
            Origin::Best => match before {
                Some(None) => return Ok(()), // it was listened to
                Some(Some(p)) => (Some(p), false),
                None if opts.subtitles => (None, false),
                None => return Ok(()),
            },
            Origin::Subtitles(p) => (p.as_ref(), true),
        };
        let mut offers = subtitles::offers(self.media);
        // Which language is spoken decides between the rest. The file may say, but that can
        // be wrong; it is asked only when it matters.
        let mut spoken = self.media.audio_languages.get(self.media.track).cloned().flatten();
        let unusual = |l: &str| !crate::lang::same(l, target) && !crate::lang::same(l, "en");
        // A site says it as it was uploaded; a file's own word can be wrong.
        let believed = spoken.is_some() && self.media.site;
        // A site that does not say what its film speaks may still have subtitles in that
        // language: they are fetched once it has been heard.
        let site_offers = self.media.site_subtitles.iter().any(|(l, ..)| unusual(l));
        if first.is_none() && !must && (offers.iter().any(|o| o.language.as_deref().is_some_and(unusual)) || site_offers) && !believed {
            spoken = self.spoken().await.or(spoken);
            if let Some(l) = spoken.clone().filter(|_| site_offers) {
                let media = self.media.clone();
                if tokio::task::spawn_blocking(move || media.fetch_site_subtitles(&l)).await.unwrap_or(false) {
                    offers = subtitles::offers(self.media);
                }
            }
        }
        if first.is_none() && !must {
            offers.retain(|o| subtitles::likely(o, target, spoken.as_deref()));
        }
        let mut offers = subtitles::ranked(offers, target, spoken.as_deref());
        if let Some(pick) = first {
            match offers.iter().position(|o| o.pick == *pick) {
                Some(i) => offers[..=i].rotate_right(1),
                None if must => return Err(Hopeless(format!("{pick:?} is not among the film's subtitles")).into()),
                None => {}
            }
            if must {
                offers.truncate(1);
            }
        }
        let mut why = Vec::new();
        let mut refused: Vec<&Offer> = Vec::new();
        for offer in offers.iter().take(3) {
            match self.fit(offer, folder).await {
                Ok(mut written) => {
                    let mut offer = offer;
                    // Subtitles a site gives for one video share its clock. Those that rank
                    // higher but were too coarse to be held against the speech by themselves go
                    // by the clock of these.
                    if self.media.site
                        && let Some(better) = refused.first()
                        && let Ok(subs) = subtitles::read(self.media, better, folder)
                    {
                        tracing::info!("{} go by the clock of {}", better.name(), offer.name());
                        (written, offer) = ((subs, written.1), better);
                    }
                    if offer.language.as_deref().is_some_and(|l| crate::lang::same(l, target)) {
                        self.not_spoken_already(target).await?;
                    }
                    tracing::info!("reading {} instead of listening", offer.name());
                    self.written = Some(written);
                    return Ok(());
                }
                Err(e) if e.is::<Unfit>() => {
                    if !e.to_string().contains("another cut") {
                        refused.push(offer);
                    }
                    why.push(format!("{}: {e}", offer.name()));
                }
                Err(e) if e.is::<Unreadable>() => why.push(format!("{}: {e}", offer.name())),
                Err(e) => return Err(e),
            }
        }
        match why.as_slice() {
            [] if must => Err(Hopeless("the film has no subtitles with text".into()).into()),
            [one] if must => Err(Hopeless(format!("its subtitles cannot be used ({one})")).into()),
            [first, ..] if must => Err(Hopeless(format!("none of its subtitles can be used ({first})")).into()),
            _ => {
                if !why.is_empty() {
                    tracing::info!("listening instead of reading the subtitles. {}", why.join("; "));
                }
                Ok(())
            }
        }
    }

    /// Subtitles in the language of the dub are spoken as written, unless the film speaks it
    /// already. The spoken language is asked for once, as when listening.
    async fn not_spoken_already(&self, target: &str) -> Result<()> {
        // A site says what its film speaks; a file is listened to.
        let site_says = self.media.audio_languages.first().cloned().flatten().filter(|_| self.media.site);
        let spoken = match site_says {
            Some(l) => Some(l),
            None => self.spoken().await,
        };
        if spoken.is_some_and(|s| crate::lang::same(&s, target)) {
            let name = crate::lang::name(target).unwrap_or(target);
            return Err(Hopeless(format!("the speech is already in {name}, so there is nothing to dub")).into());
        }
        Ok(())
    }

    /// The spoken language, found by listening once per film, where the film has speech.
    async fn spoken(&self) -> Option<String> {
        if let Some(l) = self.language.borrow().clone() {
            return Some(l);
        }
        let k = self.at(self.media.seconds / 3.0).await.ok()?;
        let _turn = self.after_the_voice().await;
        let sound = self.sound(k).await.ok()?;
        self.find_language(k, &sound).await.ok()
    }

    /// Reads subtitles and finds where they belong, once for each film.
    async fn fit(&self, offer: &Offer, folder: &Path) -> Result<(Subtitles, Sync)> {
        let (media, offer_, folder) = (self.media.clone(), offer.clone(), folder.to_path_buf());
        let subs = tokio::task::spawn_blocking(move || subtitles::read(&media, &offer_, &folder)).await?.map_err(|e| Unreadable(format!("{e:#}")))?;
        let note = format!("fit {}{} {} {} {}", self.media.id, self.other_track(), subs.id, self.asr.id(), subtitles::VERSION);
        if let Some(held) = self.cache.recall::<Held>(&note)? {
            return match held {
                Held::Fits(sync) => Ok((subs, sync)),
                Held::Unfit(why) => Err(Unfit(why).into()),
            };
        }
        let mut heard = Vec::new();
        tracing::debug!("holding {} against the speech", offer.name());
        {
            let _turn = self.after_the_voice().await;
            let dir = tempfile::tempdir()?;
            let wav = dir.path().join("sample.wav");
            for (start, end) in subtitles::samples(&subs.cues, self.media.seconds) {
                self.extract(start, end, &wav).await?;
                let speech = self.asr.detect_speech(&wav).await?.into_iter().map(|r| Region { start: r.start + start, end: r.end + start }).collect();
                heard.push(Sampled { start, end, speech });
            }
        }
        match subtitles::sync(&subs.cues, &heard) {
            Ok(fitted) => {
                self.cache.keep(&note, &Held::Fits(fitted.sync))?;
                Ok((subs, fitted.sync))
            }
            Err(unfit) => {
                self.cache.keep(&note, &Held::Unfit(unfit.0.clone()))?;
                Err(unfit.into())
            }
        }
    }

    /// Nothing for the first track, which most films are dubbed from.
    fn other_track(&self) -> String {
        if self.media.track == 0 { String::new() } else { format!("/{}", self.media.track + 1) }
    }

    fn transcript_key(&self, k: usize) -> String {
        let film = format!("{}{}", self.media.id, self.other_track());
        match &self.written {
            Some((subs, sync)) => key(&[&film, &self.asr.id(), VERSION, "subtitles", &subs.id, subtitles::VERSION, &format!("{} {}", sync.scale, sync.shift), &k.to_string()]),
            None => key(&[&film, &self.asr.id(), VERSION, self.source.as_deref().unwrap_or("auto"), &k.to_string()]),
        }
    }

    async fn extract(&self, start: f64, end: f64, to: &Path) -> Result<()> {
        let (m, to) = (self.media.clone(), to.to_path_buf());
        let began = Instant::now();
        let done = tokio::task::spawn_blocking(move || m.extract_speech(start, end, &to)).await?;
        tracing::debug!("sound {start:.0} to {end:.0} cut out in {:.1} s", began.elapsed().as_secs_f64());
        done
    }

    /// Where a piece begins: in the middle of the longest silence near its full minute.
    pub async fn border(&self, k: usize) -> Result<f64> {
        if k == 0 {
            return Ok(0.0);
        }
        if k >= self.count() {
            return Ok(self.media.seconds);
        }
        if let Some(at) = self.borders.borrow().get(&k) {
            return Ok(*at);
        }
        let from = k as f64 * PIECE - REACH;
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("border.wav");
        self.extract(from, from + 2.0 * REACH, &wav).await?;
        let speech = self.asr.detect_speech(&wav).await?;
        let edges: Vec<f64> = [0.0].into_iter().chain(speech.iter().flat_map(|r| [r.start, r.end])).chain([2.0 * REACH]).collect();
        let silence = edges.as_chunks::<2>().0.iter().max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))).context("no silence")?;
        // Whole milliseconds, so that it is the same number after being stored.
        let at = ((from + (silence[0] + silence[1]) / 2.0) * 1000.0).round() / 1000.0;
        self.borders.borrow_mut().insert(k, at);
        self.cache.keep(&self.note("borders"), &*self.borders.borrow())?;
        Ok(at)
    }

    /// The piece that holds this time.
    pub async fn at(&self, t: f64) -> Result<usize> {
        let near = ((t / PIECE) as usize).min(self.count() - 1);
        if t < self.border(near).await? {
            return Ok(near - 1);
        }
        Ok(if near + 1 < self.count() && t >= self.border(near + 1).await? { near + 1 } else { near })
    }

    async fn after_the_voice(&self) -> tokio::sync::MutexGuard<'_, ()> {
        loop {
            let free = self.chip_free.notified();
            tokio::pin!(free);
            free.as_mut().enable();
            if !self.voice_waits.get() {
                return self.chip.lock().await;
            }
            free.await;
        }
    }

    /// The voice's turn, before anything else that waits.
    async fn voice_turn(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.voice_waits.set(true);
        let turn = self.chip.lock().await;
        self.voice_waits.set(false);
        self.chip_free.notify_waiters();
        turn
    }

    async fn sound(&self, k: usize) -> Result<Sound> {
        let (start, end) = (self.border(k).await?, self.border(k + 1).await?);
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("audio.wav");
        self.extract(start, end, &wav).await?;
        let regions = self.asr.detect_speech(&wav).await?;
        let windows = timing::windows(&regions, end - start);
        Ok(Sound { dir, wav, regions, windows })
    }

    async fn guess(&self, s: &Sound) -> Result<Option<(String, f64)>> {
        let Some(longest) = s.windows.iter().take(8).max_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start))) else { return Ok(None) };
        Ok(Some(self.asr.guess_language(&s.cut("language.wav", longest)?).await?))
    }

    /// Asks once per film. A song or a shout makes for a bad guess, so an unsure answer is
    /// checked against the pieces that follow.
    async fn find_language(&self, k: usize, s: &Sound) -> Result<String> {
        if let Some(l) = self.language() {
            return Ok(l);
        }
        let mut guesses: Vec<(String, f64)> = self.guess(s).await?.into_iter().collect();
        let mut others = (1..self.count()).map(|n| (k + n) % self.count()).take(6);
        while guesses.len() < 3 && guesses.iter().all(|g| g.1 < SURE) {
            let Some(other) = others.next() else { break };
            guesses.extend(self.guess(&self.sound(other).await?).await?);
        }
        let best = guesses.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).context("no speech to tell the language from")?.0;
        self.cache.keep(&self.note("language"), &best)?;
        *self.language.borrow_mut() = Some(best.clone());
        Ok(best)
    }

    /// Recognizes the speech of a piece. Times are those of the film.
    pub async fn hear(&self, k: usize) -> Result<Heard> {
        let (mut heard, sound) = self.words(k).await?;
        if self.prints.is_some() && !heard.lines.is_empty() {
            // Without, one voice speaks everybody: no reason to stop.
            if let Err(e) = self.who_speaks(&mut heard, sound).await {
                tracing::warn!("the speakers of piece {k} could not be told apart: {e:#}");
            }
        }
        Ok(heard)
    }

    /// Tells speakers apart from now on, with what is known of them already.
    pub fn tell_speakers(&mut self, prints: &'a dyn Prints) -> Result<()> {
        self.prints = Some(prints);
        *self.cast.borrow_mut() = self.cache.recall(&self.cast_note(prints))?.unwrap_or_default();
        Ok(())
    }

    fn cast_note(&self, prints: &dyn Prints) -> String {
        format!("cast {}/{} {} {} {}", self.media.id, self.media.track, prints.id(), speakers::SAME, speakers::VERSION)
    }

    /// The spoken language, as the user named it for this film.
    pub fn named(&self) -> Option<&str> {
        self.source.as_deref()
    }

    /// The kind of a speaker and their place among speakers of that kind.
    fn role(&self, speaker: u32) -> Option<(Kind, usize)> {
        self.cast.borrow().role(speaker)
    }

    /// Who says each line of a piece. Kept with the piece and the film, so that a speaker is
    /// the same one wherever the film was first heard.
    async fn who_speaks(&self, heard: &mut Heard, sound: Option<Sound>) -> Result<()> {
        let prints = self.prints.context("nothing tells speakers apart")?;
        let note = format!("who {} {} {} {}", heard.transcript, prints.id(), speakers::SAME, speakers::VERSION);
        let who: BTreeMap<u32, u32> = match self.cache.recall(&note)? {
            Some(who) => who,
            None => {
                let (dir, wav) = match sound {
                    Some(s) => (s.dir, s.wav),
                    None => {
                        let dir = tempfile::tempdir()?;
                        let wav = dir.path().join("audio.wav");
                        self.extract(heard.start, heard.end, &wav).await?;
                        (dir, wav)
                    }
                };
                let (mut files, mut pitches) = (Vec::new(), Vec::new());
                for l in &heard.lines {
                    let part = wav::read_part(&wav, l.start - heard.start, l.end - heard.start)?;
                    pitches.push(speakers::pitch(&part.samples, part.rate));
                    let file = dir.path().join(format!("line{}.wav", l.id));
                    wav::write(&file, &part)?;
                    files.push(file);
                }
                let got = prints.prints(&files.iter().map(PathBuf::as_path).collect::<Vec<_>>()).await?;
                let mut cast = self.cast.borrow_mut();
                let mut who = BTreeMap::new();
                for ((l, print), pitch) in heard.lines.iter().zip(&got).zip(&pitches) {
                    if let Some(s) = cast.assign(print.as_deref(), *pitch) {
                        who.insert(l.id, s);
                    }
                }
                self.cache.keep(&self.cast_note(prints), &*cast)?;
                self.cache.keep(&note, &who)?;
                who
            }
        };
        for l in &mut heard.lines {
            l.speaker = who.get(&l.id).copied();
        }
        Ok(())
    }

    /// The lines of a piece, by listening or from the subtitles, and its sound if it was cut out.
    async fn words(&self, k: usize) -> Result<(Heard, Option<Sound>)> {
        let (start, end) = (self.border(k).await?, self.border(k + 1).await?);
        let transcript = self.transcript_key(k);
        if let Some((language, lines)) = self.cache.transcript(&transcript)? {
            if self.language().is_none() && !lines.is_empty() {
                *self.language.borrow_mut() = Some(language);
            }
            return Ok((Heard { start, end, transcript, lines }, None));
        }
        let turn = self.after_the_voice().await;
        let sound = self.sound(k).await?;
        let mut lines = Vec::new();
        let mut language = self.language().unwrap_or_default();
        if let Some((subs, sync)) = &self.written {
            drop(turn);
            // Times of the piece, as recognition gives them.
            let speech: Vec<Region> = sound.regions.iter().map(|r| Region { start: r.start + start, end: r.end + start }).collect();
            lines = subtitles::lines(&subs.cues, *sync, start, end, &speech);
            for l in &mut lines {
                (l.start, l.end) = (l.start - start, l.end - start);
            }
        } else if !sound.windows.is_empty() {
            language = self.find_language(k, &sound).await?;
            drop(turn);
            let mut segments = Vec::with_capacity(sound.windows.len());
            for group in sound.windows.chunks(WINDOWS_PER_RUN) {
                let _turn = self.after_the_voice().await;
                let files = group.iter().enumerate().map(|(i, w)| sound.cut(&format!("w{i:03}.wav"), w)).collect::<Result<Vec<_>>>()?;
                let got = self.asr.transcribe(&files.iter().map(PathBuf::as_path).collect::<Vec<_>>(), &language).await?;
                if got.len() != group.len() {
                    bail!("speech recognition returned {} results for {} windows", got.len(), group.len());
                }
                segments.extend(got);
            }
            lines = timing::lines(&sound.windows, &segments, &sound.regions);
        }
        let levels = lines.iter().map(|l| Ok(mix::level(&wav::read_part(&sound.wav, l.start, l.end)?.samples))).collect::<Result<Vec<_>>>()?;
        for (i, l) in lines.iter_mut().enumerate() {
            (l.id, l.start, l.end) = (k as u32 * NUMBERS + i as u32 + 1, l.start + start, l.end + start);
        }
        self.cache.save_transcript(&transcript, &self.media.id, &language, &lines)?;
        if let Some(level) = mix::median(levels) {
            self.cache.save_speech_level(&transcript, level)?;
        }
        Ok((Heard { start, end, transcript, lines }, Some(sound)))
    }
}

/// A voice that speaks lines: the one of the settings, or one made up for a speaker.
enum Voice<'a> {
    Chosen(&'a dyn Tts),
    Made(Rc<dyn Tts>),
}

impl Voice<'_> {
    fn get(&self) -> &dyn Tts {
        match self {
            Voice::Chosen(v) => *v,
            Voice::Made(v) => v.as_ref(),
        }
    }
    fn id(&self) -> String {
        self.get().id()
    }
}

/// Asks for a translation, a few times if it goes wrong, and keeps the names it has settled on.
pub(crate) async fn ask(translator: &mut dyn Translator, cache: &Cache, media: &str, target: &str, batch: &[TranslateItem], patient: bool) -> Result<Vec<(u32, String)>> {
    let mut wait = Duration::from_millis(500);
    for left in (0..if patient { 3 } else { 1 }).rev() {
        match translator.translate(batch).await {
            Ok(rows) => {
                let terms = translator.terms();
                if !terms.is_empty() {
                    cache.keep(&format!("terms {media} {target}"), &terms)?;
                }
                return Ok(rows);
            }
            // Used up or hopeless: asking again at once changes nothing.
            Err(e) if left == 0 || e.is::<crate::engine::UsedUp>() || e.is::<crate::engine::Hopeless>() => return Err(e),
            Err(e) => tracing::warn!("translation failed, trying again: {e:#}"),
        }
        tokio::time::sleep(wait).await;
        wait *= 6;
    }
    bail!("no answer")
}

/// A dub on its way. Its three stages run side by side, each with a piece of its own.
struct Work<'a> {
    ear: Ear<'a>,
    cache: &'a Cache,
    tts: &'a dyn Tts,
    /// Voices made up for speakers, by their kind and place.
    voices: RefCell<HashMap<(Kind, usize), Rc<dyn Tts>>>,
    translator: Mutex<&'a mut dyn Translator>,
    engine: String,
    target: Lang,
    max_rate: f64,
    heard: RefCell<BTreeMap<usize, Heard>>,
    /// Lines that will not change any more: spoken, or known to stay silent.
    settled: RefCell<HashSet<u32>>,
    /// Pieces that are in one of the stages.
    begun: RefCell<BTreeSet<usize>>,
    finished: Notify,

    dub: RefCell<Dub>,
    /// What was ready before this run.
    before: Vec<(f64, f64)>,
    lines: RefCell<BTreeMap<u32, DubLine>>,
    /// Loudness of film and voice, while it still decides something.
    levels: RefCell<(Vec<f64>, Vec<f64>)>,
    level_fixed: Cell<bool>,
    /// When the dub was last written down.
    noted: Cell<Option<Instant>>,
    tell: RefCell<Tell<'a>>,
}

/// Makes a dub, or of a film that is being watched the parts that are wanted. Ends when the
/// whole film is done, if that is wanted; otherwise only by being dropped, which loses nothing
/// that was finished.
pub async fn make(media: &Media, cache: &Cache, engines: Engines<'_>, opts: &Options, want: watch::Receiver<Want>, tell: Tell<'_>) -> Result<Dub> {
    let Engines { asr, translator, tts, prints } = engines;
    let mut ear = Ear::hearing(media, cache, asr, opts.source.as_deref(), opts.version.is_none())?;
    // A dub that exists is gone on with as it was begun: with or without subtitles, with one
    // voice or one for each speaker.
    // That is the chosen version, if there is one, or else the newest.
    let mut dubs = cache.dubs(&media.id)?.into_iter().map(|d| d.dub).filter(|d| d.target == opts.target.code && d.track == media.track);
    let before = match &opts.version {
        Some(v) => dubs.find(|d| d.made_with == *v),
        None => dubs.next(),
    };
    let missing = || -> Result<Option<&dyn Prints>> {
        let why = "a voice for each speaker needs what tells speakers apart (anuvox-speakers), which is not found now";
        Err(Hopeless(why.into()).into())
    };
    let prints = match (opts.voices, &before) {
        (Some(true), _) | (None, Some(Dub { speakers: true, .. })) if prints.is_none() => missing()?,
        (Some(each), _) => prints.filter(|_| each),
        (None, Some(d)) => prints.filter(|_| d.speakers),
        (None, None) => prints.filter(|_| opts.speakers),
    };
    if let Some(p) = prints {
        ear.tell_speakers(p)?;
    }
    ear.take_subtitles(opts, before.as_ref().map(|d| d.subtitles.as_ref().map(|s| &s.pick)), &cache.folder("subtitles")).await?;
    let mut as_written = AsWritten;
    let reads_target = ear.subtitles().is_some_and(|s| s.offer.language.as_deref().is_some_and(|l| crate::lang::same(l, opts.target.code)));
    let translator: &mut dyn Translator = if reads_target { &mut as_written } else { translator };
    let engine = translator.id();
    let mut made_with = format!("{engine} + {}", tts.id());
    if media.track > 0 {
        made_with += &format!(" + track {}", media.track + 1);
    }
    if let Some(s) = ear.subtitles() {
        made_with += &format!(" + subtitles {}", s.id);
    }
    if let Some(p) = prints {
        made_with += &format!(" + {} {}", p.id(), speakers::VERSION);
    }
    // A language named by the user makes a dub of its own, beside the one that was heard wrong.
    if let Some(named) = ear.named().filter(|_| ear.subtitles().is_none()) {
        made_with += &format!(" + spoken {named}");
    }
    if opts.version.as_ref().is_some_and(|v| *v != made_with) {
        let why = "this version was made with another voice, translator or source than the settings name now, so it cannot be gone on with";
        return Err(Hopeless(why.into()).into());
    }
    let mut known = cache.dubs(&media.id)?.into_iter().map(|d| d.dub).find(|d| {
        let same = d.target == opts.target.code && d.made_with == made_with;
        same && opts.source.as_deref().filter(|s| !s.is_empty()).is_none_or(|s| s == d.source)
    });
    let lost = |l: &DubLine| l.clip.as_ref().is_some_and(|c| !cache.clips().join(c).exists());
    if let Some(d) = &mut known {
        let all_there = !d.lines.iter().any(lost);
        match &mut d.ready {
            None if all_there => return Ok(known.expect("just seen")),
            None => known = None,
            Some(ready) if !all_there => {
                // Somebody cleaned up. The stretches with a missing clip are made again.
                let gone: Vec<f64> = d.lines.iter().filter(|l| lost(l)).map(|l| l.line.start).collect();
                ready.retain(|(a, b)| !gone.iter().any(|t| (*a..*b).contains(t)));
                d.lines.retain(|l| covers(ready, l.line.start, l.line.start));
            }
            Some(_) => {}
        }
    }
    let subtitles = ear.subtitles().map(|s| s.offer.source());
    let dub = known.unwrap_or_else(|| Dub {
        source: String::new(),
        target: opts.target.code.into(),
        made_with,
        gain: 1.0,
        lines: vec![],
        ready: Some(vec![]),
        track: media.track,
        subtitles,
        speakers: prints.is_some(),
    });
    translator.learn(cache.recall(&format!("terms {} {}", media.id, opts.target.code))?.unwrap_or_default());
    translator.warm_up();
    let work = Work {
        ear,
        cache,
        tts,
        voices: RefCell::default(),
        translator: Mutex::new(translator),
        engine,
        target: opts.target,
        max_rate: opts.max_rate,
        heard: RefCell::default(),
        settled: RefCell::default(),
        begun: RefCell::default(),
        finished: Notify::new(),
        before: dub.ready.clone().unwrap_or_default(),
        level_fixed: Cell::new(dub.lines.iter().filter(|l| l.clip.is_some()).count() >= LINES_FOR_LEVEL),
        lines: RefCell::new(dub.lines.iter().map(|l| (l.line.id, l.clone())).collect()),
        dub: RefCell::new(dub),
        levels: RefCell::default(),
        noted: Cell::default(),
        tell: RefCell::new(tell),
    };
    work.run(want).await?;
    work.complete()
}

impl Work<'_> {
    async fn run(&self, want: watch::Receiver<Want>) -> Result<()> {
        let (to_words, from_ear) = mpsc::channel(2);
        let (to_voice, from_words) = mpsc::channel(2);
        tokio::try_join!(self.listen(want.clone(), to_words), self.translate(want.clone(), from_ear, to_voice), self.speak(want, from_words))?;
        Ok(())
    }

    /// Returns when the film has jumped, and what it needs first lies in another piece than `k`.
    async fn left_behind(&self, mut want: watch::Receiver<Want>, mut jumps: u64, k: usize) {
        loop {
            if want.changed().await.is_err() {
                return std::future::pending().await; // nobody can jump any more
            }
            if want.borrow().jumps == jumps {
                continue;
            }
            tokio::time::sleep(Duration::from_millis(250)).await; // dragging jumps many times
            let now = *want.borrow_and_update();
            jumps = now.jumps;
            // The first moment after the new place that has no voice yet.
            let gap = self.dub.borrow().ready_until(now.position).unwrap_or(now.position);
            if gap < now.position + NEEDED_SOON && gap < self.ear.media.seconds - 0.5 && self.ear.at(gap).await.is_ok_and(|other| other != k) {
                return;
            }
        }
    }

    /// Whether a piece is still of use where the film is now. Everything is, for the whole film.
    async fn wanted(&self, k: usize, want: Want) -> Result<bool> {
        Ok(want.whole || k >= self.ear.at(want.position).await? && self.ear.border(k).await? <= want.position + AHEAD)
    }

    /// A piece is put back; it comes again when it is wanted.
    fn let_go(&self, k: usize) {
        self.begun.borrow_mut().remove(&k);
        self.finished.notify_one();
    }

    /// The next piece to begin with, if there is something to do.
    async fn next(&self, want: Want) -> Result<Option<usize>> {
        let first = self.ear.at(want.position).await?;
        let rest = if want.whole { 0..first } else { 0..0 };
        for k in (first..self.ear.count()).chain(rest) {
            let (start, end) = (self.ear.border(k).await?, self.ear.border(k + 1).await?);
            if !want.whole && start > want.position + AHEAD {
                break;
            }
            let from = if want.whole { start } else { start.max(want.position) };
            let ready = covers(self.dub.borrow().ready.as_deref().unwrap_or_default(), from, end);
            if !ready && !self.begun.borrow().contains(&k) {
                return Ok(Some(k));
            }
        }
        Ok(None)
    }

    async fn listen(&self, mut want: watch::Receiver<Want>, out: mpsc::Sender<usize>) -> Result<()> {
        loop {
            let now = *want.borrow_and_update();
            if let Some(k) = self.next(now).await? {
                self.begun.borrow_mut().insert(k);
                tracing::debug!("piece {k}: listening");
                // A piece that the film has jumped away from is left half heard.
                let mut place = want.clone();
                let jumps = place.borrow_and_update().jumps;
                let heard = tokio::select! {
                    biased;
                    heard = self.ear.hear(k) => heard?,
                    () = self.left_behind(place, jumps, k) => {
                        self.let_go(k);
                        continue;
                    }
                };
                tracing::debug!("piece {k}: heard {} lines", heard.lines.len());
                self.check_language(&heard)?;
                for line in &heard.lines {
                    let new = DubLine { line: line.clone(), translation: String::new(), clip: None, start: line.start, seconds: 0.0, rate: 1.0 };
                    self.lines.borrow_mut().entry(line.id).or_insert(new);
                }
                self.film_level(&heard)?;
                let empty = heard.lines.is_empty();
                self.heard.borrow_mut().insert(k, heard);
                self.show(Step::Listening);
                if empty {
                    self.done(k)?;
                } else if out.send(k).await.is_err() {
                    return Ok(()); // another stage has failed and says why
                }
                continue;
            }
            let everything = || covers(self.dub.borrow().ready.as_deref().unwrap_or_default(), 0.0, self.ear.media.seconds);
            if self.begun.borrow().is_empty() && (now.whole || everything()) {
                return Ok(());
            }
            if want.has_changed().is_err() {
                if self.begun.borrow().is_empty() {
                    return Ok(());
                }
                self.finished.notified().await;
            } else {
                tokio::select! {
                    _ = want.changed() => {}
                    () = self.finished.notified() => {}
                }
            }
        }
    }

    fn check_language(&self, heard: &Heard) -> Result<()> {
        if heard.lines.is_empty() {
            return Ok(());
        }
        let source = self.ear.language().context("the language is not known")?;
        if source == self.target.code && self.ear.subtitles().is_none() {
            return Err(Hopeless(format!("the speech is already in {}, so there is nothing to dub", self.target.name)).into());
        }
        self.dub.borrow_mut().source = source;
        Ok(())
    }

    /// A question that has been asked is always answered and kept, also when the film has gone
    /// elsewhere meanwhile: the plan has paid for it, and a new start of Claude costs seconds.
    async fn translate(&self, want: watch::Receiver<Want>, mut from: mpsc::Receiver<usize>, to: mpsc::Sender<usize>) -> Result<()> {
        let mut group = Vec::new();
        // What has piled up meanwhile goes into one question: that spares the subscription.
        while from.recv_many(&mut group, 4).await > 0 {
            let now = *want.borrow();
            let mut still = Vec::new();
            for k in group.drain(..) {
                if self.wanted(k, now).await? { still.push(k) } else { self.let_go(k) }
            }
            group = still;
            if group.is_empty() {
                continue;
            }
            tracing::debug!("pieces {group:?}: translating");
            self.find_words(&group).await?;
            tracing::debug!("pieces {group:?}: translated");
            for k in group.drain(..) {
                if to.send(k).await.is_err() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn piece(&self, k: usize) -> Result<Heard> {
        self.heard.borrow().get(&k).cloned().context("a piece is missing")
    }

    /// Seconds to speak each line of a piece in.
    fn slots(heard: &Heard) -> HashMap<u32, f64> {
        (0..heard.lines.len()).map(|i| (heard.lines[i].id, fit::slot(&heard.lines, i, heard.end))).collect()
    }

    fn known_words(&self, heard: &Heard) -> Result<HashMap<u32, Translation>> {
        self.cache.translations(&heard.transcript, &self.engine, self.target.code)
    }

    async fn find_words(&self, group: &[usize]) -> Result<()> {
        let pieces = group.iter().map(|k| self.piece(*k)).collect::<Result<Vec<_>>>()?;
        for round in 0..2 {
            let mut missing = Vec::new();
            for p in &pieces {
                let (have, slots) = (self.known_words(p)?, Self::slots(p));
                missing.extend(p.lines.iter().filter(|l| !have.contains_key(&l.id)).map(|l| TranslateItem {
                    id: l.id,
                    text: l.text.clone(),
                    seconds: slots[&l.id],
                    too_long: None,
                }));
            }
            if missing.is_empty() {
                break;
            }
            if round > 0 {
                tracing::warn!("{} lines came back without a translation, asking again", missing.len());
            }
            for batch in missing.chunks(LINES_PER_BATCH) {
                let rows = self.ask(batch, true).await.context("translation stopped. Finished lines are saved; run the same command to continue")?;
                self.keep_words(&pieces, batch, rows, false)?;
            }
        }
        for p in &pieces {
            for (id, t) in self.known_words(p)? {
                if let Some(l) = self.lines.borrow_mut().get_mut(&id) {
                    l.translation = t.text;
                }
            }
        }
        self.show(Step::Translating);
        Ok(())
    }

    async fn ask(&self, batch: &[TranslateItem], patient: bool) -> Result<Vec<(u32, String)>> {
        ask(&mut **self.translator.lock().await, self.cache, &self.ear.media.id, self.target.code, batch, patient).await
    }

    /// Stores what was asked for, and nothing else that came with it.
    fn keep_words(&self, pieces: &[Heard], batch: &[TranslateItem], rows: Vec<(u32, String)>, shortened: bool) -> Result<()> {
        let wanted: HashSet<u32> = batch.iter().map(|i| i.id).collect();
        let rows: Vec<_> = rows.into_iter().filter(|(id, t)| wanted.contains(id) && !t.trim().is_empty()).collect();
        for p in pieces {
            let own: Vec<_> = rows.iter().filter(|(id, _)| p.lines.iter().any(|l| l.id == *id)).cloned().collect();
            self.cache.save_translations(&p.transcript, &self.engine, self.target.code, &own, shortened)?;
        }
        Ok(())
    }

    async fn speak(&self, want: watch::Receiver<Want>, mut from: mpsc::Receiver<usize>) -> Result<()> {
        let mut translated = BTreeSet::new();
        loop {
            while let Ok(k) = from.try_recv() {
                translated.insert(k);
            }
            if translated.is_empty() {
                match from.recv().await {
                    Some(k) => drop(translated.insert(k)),
                    None => return Ok(()),
                }
                continue;
            }
            // The piece nearest to the film, which may have jumped.
            let now = *want.borrow();
            let first = self.ear.at(now.position).await?;
            let Some(k) = translated.range(first..).next().or(translated.first()).copied() else { continue };
            translated.remove(&k);
            if !self.wanted(k, now).await? {
                self.let_go(k);
                continue;
            }
            let heard = self.piece(k)?;
            // What the film has passed comes last, or not at all.
            let (next, passed): (Vec<&Line>, Vec<&Line>) = heard.lines.iter().partition(|l| l.end > now.position);
            let order: Vec<&Line> = next.into_iter().chain(passed.into_iter().filter(|_| now.whole)).collect();
            tracing::debug!("piece {k}: speaking {} lines, film at {:.0}", order.len(), now.position);
            let (texts, slots) = (self.known_words(&heard)?, Self::slots(&heard));
            let mut place = want.clone();
            let jumps = place.borrow_and_update().jumps;
            tokio::select! {
                biased;
                said = self.say(&heard, &order, &texts, &slots) => said?,
                // The voice stops in the middle; the piece comes again where it is wanted.
                () = self.left_behind(place, jumps, k) => {
                    tracing::debug!("the film went somewhere else");
                    self.let_go(k);
                    self.show(Step::Speaking);
                    continue;
                }
            }
            self.shorten(&heard, &order).await?;
            tracing::debug!("piece {k}: spoken");
            self.done(k)?;
        }
    }

    async fn shorten(&self, heard: &Heard, order: &[&Line]) -> Result<()> {
        let mut texts = self.known_words(heard)?;
        let slots = Self::slots(heard);

        // Lines too long even at the fastest rate get one shorter translation.
        let long: Vec<TranslateItem> = order
            .iter()
            .filter_map(|l| {
                let t = texts.get(&l.id).filter(|t| !t.shortened)?;
                let seconds = self.natural_length(&self.clip_name(&self.voice(l).id(), &t.text))?;
                (fit::fit(seconds, slots[&l.id], self.max_rate) == Fit::TooLong).then(|| TranslateItem {
                    id: l.id,
                    text: l.text.clone(),
                    seconds: slots[&l.id],
                    too_long: Some(t.text.clone()),
                })
            })
            .collect();
        if long.is_empty() {
            return Ok(());
        }
        for batch in long.chunks(LINES_PER_BATCH) {
            // A failure here is not worth losing the run for: the longer text still works.
            match self.ask(batch, false).await {
                Ok(rows) => self.keep_words(std::slice::from_ref(heard), batch, rows, true)?,
                Err(e) => tracing::warn!("shortening failed, keeping the longer lines: {e:#}"),
            }
        }
        texts = self.known_words(heard)?;
        let again: Vec<&Line> = order.iter().copied().filter(|l| long.iter().any(|i| i.id == l.id)).collect();
        self.say(heard, &again, &texts, &slots).await
    }

    /// The voice of a line: one made up for its speaker, or the one of the settings.
    fn voice(&self, line: &Line) -> Voice<'_> {
        let Some(role) = line.speaker.and_then(|s| self.ear.role(s)) else { return Voice::Chosen(self.tts) };
        if let Some(v) = self.voices.borrow().get(&role) {
            return Voice::Made(v.clone());
        }
        match self.tts.for_speaker(role.0, role.1) {
            Some(made) => {
                let made: Rc<dyn Tts> = Rc::from(made);
                self.voices.borrow_mut().insert(role, made.clone());
                Voice::Made(made)
            }
            None => Voice::Chosen(self.tts),
        }
    }

    fn clip_name(&self, voice: &str, text: &str) -> String {
        Cache::clip_name(&key(&[voice, self.target.code, text]))
    }

    fn natural_length(&self, name: &str) -> Option<f64> {
        wav::read(&self.cache.clips().join(name)).ok().map(|a| a.seconds())
    }

    /// Speaks these lines, as far as they have no clip yet, and fits each in as soon as it is there.
    async fn say(&self, heard: &Heard, order: &[&Line], texts: &HashMap<u32, Translation>, slots: &HashMap<u32, f64>) -> Result<()> {
        let mut by_name: HashMap<String, Vec<u32>> = HashMap::new();
        let mut names: HashMap<u32, String> = HashMap::new();
        // What is to be spoken, by the voice that speaks it. The first lines go in the order
        // of the film, a voice for each turn, so that the film need not wait for all lines of
        // one speaker before the next one says something; the rest by voice, since every
        // turn of voices starts the engine anew.
        let mut groups: Vec<(Voice<'_>, Vec<(u32, String)>)> = Vec::new();
        // Groups before this one hold the first lines, turn by turn; those after it, by voice.
        let (mut turns_end, mut queued) = (0, 0);
        let mut there = Vec::new();
        for l in order {
            let Some(t) = texts.get(&l.id) else {
                self.settled.borrow_mut().insert(l.id); // not to be translated; the original is heard
                continue;
            };
            let voice = self.voice(l);
            let name = self.clip_name(&voice.id(), &t.text);
            if let Some(l) = self.lines.borrow_mut().get_mut(&l.id) {
                l.translation.clone_from(&t.text);
            }
            names.insert(l.id, name.clone());
            let same = by_name.entry(name.clone()).or_default();
            same.push(l.id);
            if self.cache.clips().join(&name).exists() {
                there.push(l.id);
            } else if same.len() == 1 {
                let (id, item) = (voice.id(), (l.id, t.text.clone()));
                let early = queued < FIRST_IN_TURN;
                queued += 1;
                let open = if early { groups.last_mut().filter(|(v, _)| v.id() == id) } else { groups[turns_end..].iter_mut().find(|(v, _)| v.id() == id) };
                match open {
                    Some((_, todo)) => todo.push(item),
                    None => groups.push((voice, vec![item])),
                }
                if early {
                    turns_end = groups.len();
                }
            }
        }
        let settle = |id: u32| self.settle(id, &names[&id], slots[&id]);
        there.into_iter().try_for_each(settle)?;
        self.show(Step::Speaking);
        if groups.is_empty() {
            return Ok(());
        }
        let folder = self.cache.clips().to_path_buf();
        let (send, mut spoken) = mpsc::unbounded_channel::<u32>();
        let _turn = self.ear.voice_turn().await;
        let speaking = async {
            let send = send;
            for (voice, todo) in &groups {
                let mut on_clip = |id, audio| {
                    let path = folder.join(names.get(&id).context("the voice engine returned an unknown line")?);
                    // A silent clip is stored too, so the line is not tried forever; it is skipped later.
                    wav::write(&path, &wav::trim(&audio))?;
                    send.send(id).ok();
                    Ok(())
                };
                if let Err(e) = voice.get().speak(todo, self.target, &mut on_clip).await {
                    return Err((e, todo.iter().map(|(id, _)| folder.join(&names[id])).collect::<Vec<_>>()));
                }
            }
            Ok(())
        };
        let fitting = async {
            while let Some(id) = spoken.recv().await {
                by_name[&names[&id]].iter().try_for_each(|id| settle(*id))?;
                self.show(Step::Speaking);
                // Whoever closes the film in its first minute finds these lines again.
                if self.noted.get().is_none_or(|t| t.elapsed() > NOTE_EVERY) {
                    self.note()?;
                }
            }
            anyhow::Ok(())
        };
        let (spoken, fitted) = tokio::join!(speaking, fitting);
        if let Err((e, files)) = spoken {
            if e.is::<Misaligned>() {
                files.iter().filter(|f| f.exists()).try_for_each(std::fs::remove_file)?;
            }
            return Err(e);
        }
        fitted?;
        // Whatever has no clip now never gets one: the original is heard there.
        for l in order {
            if self.settled.borrow_mut().insert(l.id) {
                tracing::warn!("line {} has no voice clip; the original is heard there", l.id);
            }
        }
        debug_assert!(heard.lines.len() >= order.len());
        self.show(Step::Speaking);
        Ok(())
    }

    /// Fits a finished clip into the time of its line.
    fn settle(&self, id: u32, name: &str, slot: f64) -> Result<()> {
        let folder = self.cache.clips();
        let clip = wav::read(&folder.join(name))?;
        let (seconds, level) = (clip.seconds(), mix::level(&clip.samples));
        let audible = seconds > 0.05 && level > SILENT_DB;
        let mut placed = audible.then(|| (name.to_string(), seconds, 1.0));
        let rate = match fit::fit(seconds, slot, self.max_rate) {
            Fit::Natural => 1.0,
            Fit::Faster(r) => r,
            Fit::TooLong => self.max_rate,
        };
        if audible && rate > 1.001 {
            let quick = name.replace(".wav", &format!(".x{:04}.wav", (rate * 1000.0).round() as u32));
            let file = folder.join(&quick);
            if !file.exists() {
                media::faster(&folder.join(name), &file, rate)?;
            }
            placed = Some((quick, wav::read(&file)?.seconds(), rate));
        }
        if let Some(l) = self.lines.borrow_mut().get_mut(&id) {
            (l.clip, l.seconds, l.rate) = placed.map_or((None, 0.0, 1.0), |(c, s, r)| (Some(c), s, r));
        }
        self.settled.borrow_mut().insert(id);
        if audible && !self.level_fixed.get() {
            self.levels.borrow_mut().1.push(level);
            self.choose_level();
        }
        Ok(())
    }

    fn film_level(&self, heard: &Heard) -> Result<()> {
        if let Some(level) = self.cache.speech_level(&heard.transcript)? {
            self.levels.borrow_mut().0.extend(std::iter::repeat_n(level, heard.lines.len()));
        }
        Ok(())
    }

    fn choose_level(&self) {
        let (film, voice) = &*self.levels.borrow();
        if let (Some(film), Some(level)) = (mix::median(film.clone()), mix::median(voice.clone())) {
            self.dub.borrow_mut().gain = mix::match_level(film, level);
        }
        self.level_fixed.set(voice.len() >= LINES_FOR_LEVEL);
    }

    /// Which stretches are ready. In a piece on its way, that is from line to line.
    fn ready(&self) -> Vec<(f64, f64)> {
        let (settled, mut all) = (self.settled.borrow(), self.before.clone());
        for h in self.heard.borrow().values() {
            let mut from = h.start;
            for l in h.lines.iter().filter(|l| !settled.contains(&l.id)) {
                all.push((from, l.start));
                from = l.end;
            }
            all.push((from, h.end));
        }
        all.retain(|(a, b)| b > a);
        join(all)
    }

    /// Lays out all lines anew and says so.
    fn show(&self, step: Step) {
        let mut dub = self.dub.borrow_mut();
        let mut lines = self.lines.borrow_mut();
        let order: Vec<_> = lines.values().filter(|l| l.clip.is_some()).map(|l| (l.line.id, l.line.start, l.seconds)).collect();
        for p in fit::place(&order) {
            if let Some(l) = lines.get_mut(&p.id) {
                l.start = p.start;
            }
        }
        dub.lines = lines.values().cloned().collect();
        dub.ready = Some(self.ready());
        (self.tell.borrow_mut())(&dub, step);
    }

    /// A piece is through.
    fn done(&self, k: usize) -> Result<()> {
        self.show(Step::Speaking);
        self.begun.borrow_mut().remove(&k);
        self.finished.notify_one();
        self.note()
    }

    fn note(&self) -> Result<()> {
        self.noted.set(Some(Instant::now()));
        if !self.dub.borrow().lines.is_empty() {
            self.cache.save_dub(&self.ear.media.id, &self.dub.borrow())?;
        }
        Ok(())
    }

    /// Everything is there: the dub covers the film, and its loudness fits all of it.
    fn complete(&self) -> Result<Dub> {
        let mut dub = self.dub.borrow().clone();
        if dub.lines.is_empty() {
            return Err(Hopeless(format!("no speech found in {}", self.ear.media.path.display())).into());
        }
        if covers(&self.ready(), 0.0, self.ear.media.seconds) {
            dub.ready = None;
            let levels = dub.lines.iter().filter_map(|l| wav::read(&self.cache.clips().join(l.clip.as_ref()?)).ok()).map(|a| mix::level(&a.samples)).collect();
            let film: Vec<f64> = dub.lines.iter().filter_map(|l| self.levels_of(l.line.id / NUMBERS)).collect();
            if let (Some(film), Some(voice)) = (mix::median(film), mix::median(levels)) {
                dub.gain = mix::match_level(film, voice);
            }
        }
        self.cache.save_dub(&self.ear.media.id, &dub)?;
        Ok(dub)
    }

    fn levels_of(&self, piece: u32) -> Option<f64> {
        self.cache.speech_level(&self.ear.transcript_key(piece as usize)).ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{Audio, Segment, Token, UsedUp},
        lang,
    };
    use async_trait::async_trait;
    use std::sync::{
        Mutex as Lock,
        atomic::{AtomicUsize, Ordering::SeqCst},
    };

    /// A film whose speech is beeps. Each has its own loudness, by which it is recognized.
    struct Film {
        dir: tempfile::TempDir,
        media: Media,
        cache: Cache,
        beeps: Vec<f64>,
    }

    fn film(seconds: f64, beeps: &[f64]) -> Film {
        let dir = tempfile::tempdir().unwrap();
        let mut samples = vec![0.0; (seconds * 16_000.0) as usize];
        for (i, at) in beeps.iter().enumerate() {
            let from = (at * 16_000.0) as usize;
            samples[from..from + 16_000].iter_mut().enumerate().for_each(|(n, s)| *s = (n as f32 * 0.3).sin() * (0.1 + i as f32 * 0.005));
        }
        let path = dir.path().join("film.wav");
        wav::write(&path, &Audio { rate: 16_000, samples }).unwrap();
        let cache = Cache::open(&dir.path().join("a.db"), &dir.path().join("clips")).unwrap();
        Film { media: Media::open(&path).unwrap(), cache, beeps: beeps.to_vec(), dir }
    }

    fn beeps(wav: &Path) -> Result<Vec<(Region, usize)>> {
        let a = wav::read(wav)?;
        let (mut out, mut open): (Vec<(Region, f32)>, Option<usize>) = (vec![], None);
        for (n, block) in a.samples.chunks(160).enumerate() {
            let peak = block.iter().fold(0f32, |m, s| m.max(s.abs()));
            if peak < 0.05 {
                open = None;
                continue;
            }
            let end = (n + 1) as f64 / 100.0;
            match open {
                Some(i) => (out[i].0.end, out[i].1) = (end, out[i].1.max(peak)),
                None => {
                    open = Some(out.len());
                    out.push((Region { start: n as f64 / 100.0, end }, peak));
                }
            }
        }
        Ok(out.into_iter().map(|(r, peak)| (r, ((peak - 0.1) / 0.005).round() as usize)).collect())
    }

    #[derive(Default)]
    struct Beeps {
        heard: AtomicUsize,
        /// How sure it is of each language it is asked for, in turn. Empty: quite sure.
        guesses: Lock<Vec<(&'static str, f64)>>,
    }
    #[async_trait]
    impl Asr for Beeps {
        fn id(&self) -> String {
            "beeps".into()
        }
        async fn detect_speech(&self, wav: &Path) -> Result<Vec<Region>> {
            Ok(beeps(wav)?.into_iter().map(|b| b.0).collect())
        }
        async fn detect_language(&self, _: &Path) -> Result<String> {
            Ok("ja".into())
        }
        async fn guess_language(&self, _: &Path) -> Result<(String, f64)> {
            let mut g = self.guesses.lock().unwrap();
            let (l, sure) = if g.is_empty() { ("ja", 0.99) } else { g.remove(0) };
            Ok((l.into(), sure))
        }
        async fn transcribe(&self, windows: &[&Path], _: &str) -> Result<Vec<Vec<Segment>>> {
            self.heard.fetch_add(1, SeqCst);
            let segment = |(r, n): (Region, usize)| {
                let text = format!("beep {n}");
                Segment { start: r.start, end: r.end, text: text.clone(), tokens: vec![Token { start: r.start, end: r.end, text }] }
            };
            windows.iter().map(|w| Ok(beeps(w)?.into_iter().map(segment).collect())).collect()
        }
    }

    #[derive(Default)]
    struct Words {
        asked: Vec<u32>,
        used_up: bool,
        calls: usize,
    }
    #[async_trait]
    impl Translator for Words {
        fn id(&self) -> String {
            "words".into()
        }
        async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
            self.calls += 1;
            if self.used_up {
                return Err(UsedUp("come back at 5".into()).into());
            }
            self.asked.extend(items.iter().map(|i| i.id));
            Ok(items.iter().map(|i| (i.id, i.text.replace("beep", "bn"))).collect())
        }
    }

    #[derive(Default)]
    struct Voice(Lock<Vec<String>>);
    #[async_trait]
    impl Tts for Voice {
        fn id(&self) -> String {
            "voice".into()
        }
        async fn speak(&self, items: &[(u32, String)], _: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()> {
            for (id, text) in items {
                tokio::time::sleep(Duration::from_millis(2)).await;
                self.0.lock().unwrap().push(text.clone());
                on_clip(*id, Audio { rate: 8000, samples: (0..6400).map(|i| (i as f32).sin() * 0.5).collect() })?;
            }
            Ok(())
        }
    }

    impl Film {
        async fn make(&self, words: &mut Words, voice: &Voice, want: watch::Receiver<Want>, tell: Tell<'_>) -> Result<Dub> {
            let opts = Options {
                target: lang::target("bn").unwrap(),
                source: None,
                max_rate: 1.25,
                origin: Origin::Speech,
                subtitles: false,
                version: None,
                speakers: true,
                voices: None,
            };
            make(&self.media, &self.cache, Engines { asr: &Beeps::default(), translator: words, tts: voice, prints: None }, &opts, want, tell).await
        }
        /// The whole film, with the words from where they are asked for.
        async fn from(&self, origin: Origin, target: &str, asr: &Beeps, words: &mut Words) -> Result<Dub> {
            let opts = Options { target: lang::target(target).unwrap(), source: None, max_rate: 1.25, origin, subtitles: true, version: None, speakers: true, voices: None };
            let want = watch::channel(Want { whole: true, ..Want::default() }).1;
            make(&self.media, &self.cache, Engines { asr, translator: words, tts: &Voice::default(), prints: None }, &opts, want, &mut |_, _| ()).await
        }
        /// Subtitles beside the film for its beeps, shown at `wrong.map(time)` instead of when
        /// they are heard, and a little longer than that.
        fn subtitles(&self, name: &str, beeps: &[f64], wrong: Sync) {
            let lines: Vec<Line> = (beeps.iter().enumerate())
                .map(|(i, t)| Line {
                    id: i as u32 + 1,
                    start: (t - 0.15 - wrong.shift) / wrong.scale,
                    end: (t + 1.6 - wrong.shift) / wrong.scale,
                    text: format!("said {i}"),
                    speaker: None,
                })
                .collect();
            std::fs::write(self.dir.path().join(name), crate::srt::write(&lines)).unwrap();
        }
        async fn whole(&self, words: &mut Words, voice: &Voice) -> Result<Dub> {
            self.make(words, voice, watch::channel(Want { whole: true, ..Want::default() }).1, &mut |_, _| ()).await
        }
        /// Watches until `enough`, then drops the work as the player does.
        async fn watch(&self, words: &mut Words, voice: &Voice, want: Want, mut each: impl FnMut(&Dub, &watch::Sender<Want>) -> bool + Send) -> Dub {
            let (send, wish) = watch::channel(want);
            let (stop, mut stopped) = mpsc::unbounded_channel();
            let mut tell = |d: &Dub, _: Step| {
                if each(d, &send) {
                    stop.send(d.clone()).ok();
                }
            };
            tokio::select! {
                r = self.make(words, voice, wish, &mut tell) => panic!("ended by itself: {:?}", r.map(|_| ())),
                d = stopped.recv() => d.unwrap(),
            }
        }
    }

    /// Nineteen beeps in 400 seconds, some across the full minutes.
    const SPEECH: [f64; 19] = [5.0, 20.0, 41.0, 59.5, 75.0, 92.0, 101.0, 118.0, 120.5, 141.0, 170.0, 181.5, 199.0, 222.0, 238.7, 263.0, 290.0, 330.0, 385.0];

    #[tokio::test]
    async fn the_pieces_of_a_film_fit_together() {
        let f = film(400.0, &SPEECH);
        let (mut words, voice) = (Words::default(), Voice::default());
        let dub = f.whole(&mut words, &voice).await.unwrap();
        let starts: Vec<f64> = dub.lines.iter().map(|l| l.line.start).collect();
        assert_eq!(starts.len(), SPEECH.len(), "every beep once: {starts:?}");
        assert!(starts.iter().zip(&f.beeps).all(|(a, b)| (a - b).abs() < 0.02), "{starts:?}");
        assert!(dub.lines.iter().enumerate().all(|(i, l)| l.line.text == format!("beep {i}") && l.translation == format!("bn {i}") && l.clip.is_some()));
        assert!(dub.lines.is_sorted_by_key(|l| l.line.id) && dub.ready.is_none() && dub.source == "ja");
        let asked = words.calls;
        assert_eq!(f.whole(&mut words, &voice).await.unwrap(), dub, "the second time costs nothing");
        assert_eq!((words.calls, voice.0.lock().unwrap().len()), (asked, SPEECH.len()));
    }

    #[tokio::test]
    async fn watching_begins_at_the_film_and_stays_ahead_of_it() {
        let seconds = 900.0;
        let speech: Vec<f64> = (0..44).map(|i| 4.0 + 20.0 * f64::from(i)).collect();
        let f = film(seconds, &speech);
        let (mut words, voice) = (Words::default(), Voice::default());
        let mut first = None;
        let dub = f
            .watch(&mut words, &voice, Want { position: 205.5, ..Want::default() }, |d, _| {
                let until = d.ready_until(205.5);
                first = first.or(until);
                until.is_some_and(|t| t > 480.0)
            })
            .await;
        assert_eq!(first, Some(224.0), "ready until the next line, before that is spoken");
        let noted = f.cache.dub(&f.media.id, Some("bn")).unwrap().unwrap();
        assert!(noted.ready_until(205.5).is_some(), "what is there is found again after closing");
        assert!(dub.lines.iter().filter(|l| l.clip.is_some()).all(|l| l.line.end > 205.5), "nothing is spoken that the film has passed");
        assert!(voice.0.lock().unwrap()[0].ends_with(" 11"), "the next line comes first");
        // It stops by itself when it is far enough ahead.
        let (send, want) = watch::channel(Want { position: 205.5, ..Want::default() });
        let far = Lock::new(0.0);
        let mut tell = |d: &Dub, _: Step| *far.lock().unwrap() = d.ready_until(206.0).unwrap_or(0.0);
        let idle = tokio::time::timeout(Duration::from_secs(5), f.make(&mut words, &voice, want, &mut tell)).await;
        assert!(idle.is_err(), "waits for the film");
        let far = *far.lock().unwrap();
        assert!((505.5..580.0).contains(&far), "made until {far}");
        drop(send);

        // Preparing goes on from there, and asks for nothing twice.
        let dub = f.whole(&mut words, &voice).await.unwrap();
        assert!(dub.ready.is_none() && dub.lines.len() == speech.len() && dub.lines.iter().all(|l| l.clip.is_some()));
        let mut asked = words.asked.clone();
        asked.sort();
        asked.dedup();
        assert_eq!((asked.len(), words.asked.len(), voice.0.lock().unwrap().len()), (44, 44, 44));
    }

    #[tokio::test]
    async fn a_jump_leaves_the_old_place() {
        let speech: Vec<f64> = (0..88).map(|i| 4.0 + 20.0 * f64::from(i)).collect();
        let f = film(1800.0, &speech);
        let (mut words, voice) = (Words::default(), Voice::default());
        let dub = f
            .watch(&mut words, &voice, Want::default(), |d, wish| {
                if d.ready_until(0.0).is_some_and(|t| t > 30.0) {
                    wish.send_if_modified(|w| {
                        let first = w.jumps == 0;
                        (w.position, w.jumps) = (1500.0, 1);
                        first
                    });
                }
                d.ready_until(1500.0).is_some_and(|t| t > 1600.0)
            })
            .await;
        assert!(dub.ready_until(700.0).is_none(), "the old place is not worked on any more: {:?}", dub.ready);
    }

    #[tokio::test]
    async fn a_jump_back_into_the_first_minute_is_heard_first() {
        let speech: Vec<f64> = (0..44).map(|i| 4.0 + 20.0 * f64::from(i)).collect();
        let f = film(900.0, &speech);
        let (mut words, voice) = (Words::default(), Voice::default());
        let dub = f
            .watch(&mut words, &voice, Want { position: 205.5, ..Want::default() }, |d, wish| {
                if d.ready_until(205.5).is_some_and(|t| t > 230.0) {
                    wish.send_if_modified(|w| {
                        let first = w.jumps == 0;
                        (w.position, w.jumps) = (195.0, 1);
                        first
                    });
                }
                d.ready_until(195.0).is_some_and(|t| t > 230.0)
            })
            .await;
        let spoken = voice.0.lock().unwrap().clone();
        let back = spoken.iter().position(|t| t == "bn 10").expect("the line at 204 s is spoken");
        assert!(back <= 4, "it comes before the rest of the minutes ahead: {spoken:?}");
        assert!(dub.ready_until(195.0).is_some_and(|t| t > 230.0));
    }

    #[tokio::test]
    async fn music_counts_as_ready_and_a_film_without_speech_says_so() {
        let f = film(300.0, &[10.0, 290.0]);
        let (mut words, voice) = (Words::default(), Voice::default());
        let dub = f.watch(&mut words, &voice, Want { position: 70.0, ..Want::default() }, |d, _| d.ready_until(70.0).is_some_and(|t| t > 280.0)).await;
        assert!(dub.ready_until(100.0).is_some());
        let e = film(200.0, &[]).whole(&mut words, &voice).await.unwrap_err();
        assert!(e.to_string().contains("no speech found"), "{e}");
    }

    #[tokio::test]
    async fn a_missing_clip_is_made_again_and_nothing_else() {
        let f = film(400.0, &SPEECH);
        let (mut words, voice) = (Words::default(), Voice::default());
        let dub = f.whole(&mut words, &voice).await.unwrap();
        std::fs::remove_file(f.cache.clips().join(dub.lines[7].clip.as_ref().unwrap())).unwrap();
        voice.0.lock().unwrap().clear();
        let calls = words.calls;
        let again = f.whole(&mut words, &voice).await.unwrap();
        assert_eq!((again.lines.len(), voice.0.lock().unwrap().as_slice(), words.calls), (19, ["bn 7".to_string()].as_slice(), calls));
        assert!(f.dir.path().exists());
    }

    #[tokio::test]
    async fn an_unsure_language_is_checked_at_other_places() {
        let f = film(400.0, &SPEECH);
        let asr = Beeps { guesses: Lock::new(vec![("cy", 0.3), ("ja", 0.7), ("ko", 0.4)]), ..Default::default() };
        let ear = Ear::new(&f.media, &f.cache, &asr, None).unwrap();
        ear.hear(0).await.unwrap();
        assert_eq!(ear.language().as_deref(), Some("ja"), "the surest of three");
        // Another time it is known, whatever would be guessed then.
        let other = Beeps { guesses: Lock::new(vec![("fr", 0.99)]), ..Default::default() };
        let ear = Ear::new(&f.media, &f.cache, &other, None).unwrap();
        ear.hear(1).await.unwrap();
        assert_eq!((ear.language().as_deref(), other.guesses.lock().unwrap().len()), (Some("ja"), 1));
    }

    #[tokio::test]
    async fn another_sound_track_makes_another_dub() {
        let mut f = film(100.0, &[10.0, 40.0]);
        let (mut words, voice) = (Words::default(), Voice::default());
        f.whole(&mut words, &voice).await.unwrap();
        let both = f.dir.path().join("two.mkv");
        let second = film(100.0, &[20.0, 30.0, 50.0]);
        let args = ["-nostdin", "-v", "error", "-i"];
        media::run(std::process::Command::new("ffmpeg").args(args).arg(&f.media.path).arg("-i").arg(&second.media.path).args(["-map", "0", "-map", "1", "-c", "copy"]).arg(&both))
            .unwrap();
        let film = Media::open(&both).unwrap();
        assert_eq!((film.audio_tracks, film.clone().with_track(7).track), (2, 0));
        f.media = film.clone();
        assert_eq!(f.whole(&mut words, &voice).await.unwrap().lines.len(), 2);
        f.media = film.with_track(1);
        let dub = f.whole(&mut words, &voice).await.unwrap();
        assert_eq!((dub.lines.len(), dub.track, f.cache.dubs(&f.media.id).unwrap().len()), (3, 1, 2));
    }

    #[tokio::test]
    async fn a_used_up_plan_is_asked_once() {
        let f = film(100.0, &[10.0]);
        let mut words = Words { used_up: true, ..Default::default() };
        let e = f.whole(&mut words, &Voice::default()).await.unwrap_err();
        assert!(e.chain().any(|c| c.is::<UsedUp>()) && words.calls == 1, "{e:#}, {} calls", words.calls);
    }

    /// Beeps at uneven times, as people speak.
    fn talk(seconds: f64) -> Vec<f64> {
        let (mut out, mut t) = (vec![], 3.0);
        for i in 0u32.. {
            if t >= seconds - 3.0 {
                break;
            }
            out.push(t);
            t += 2.2 + f64::from(i * 7 % 5) * 0.7 + f64::from(i * 3 % 4) * 0.45;
        }
        out
    }

    #[tokio::test]
    async fn subtitles_beside_the_film_are_read_instead_of_listening() {
        let beeps = talk(400.0);
        let f = film(400.0, &beeps);
        f.subtitles("film.en.srt", &beeps, Sync { scale: 25.0 / 23.976, shift: -3.0 });
        let (asr, mut words) = (Beeps::default(), Words::default());
        let dub = f.from(Origin::Best, "bn", &asr, &mut words).await.unwrap();
        assert_eq!(asr.heard.load(SeqCst), 0, "nothing was recognized");
        assert_eq!(dub.subtitles, Some(subtitles::Source { pick: Pick::File(f.dir.path().join("film.en.srt")), language: Some("en".into()) }));
        assert_eq!((dub.source.as_str(), dub.lines.len()), ("en", beeps.len()));
        for (i, (l, t)) in dub.lines.iter().zip(&beeps).enumerate() {
            assert!((l.line.start - t).abs() < 0.02 && l.line.text == format!("said {i}") && l.clip.is_some(), "{i}: {:?} for {t}", l.line);
        }
        // Gone on with as it was begun, at no cost; listening makes a dub of its own beside it.
        let calls = words.calls;
        assert_eq!(f.from(Origin::Best, "bn", &asr, &mut words).await.unwrap(), dub);
        assert_eq!((words.calls, asr.heard.load(SeqCst)), (calls, 0));
        let heard = f.from(Origin::Speech, "bn", &asr, &mut words).await.unwrap();
        assert!(heard.subtitles.is_none() && heard.lines[3].line.text == "beep 3" && asr.heard.load(SeqCst) > 0);
        assert_eq!(f.cache.dubs(&f.media.id).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn subtitles_in_the_language_of_the_dub_are_spoken_as_written() {
        let beeps = talk(300.0);
        let f = film(300.0, &beeps);
        f.subtitles("film.en.srt", &beeps, Sync::SAME);
        f.subtitles("film.bengali.srt", &beeps, Sync { scale: 1.0, shift: 1.5 });
        let (asr, mut words) = (Beeps::default(), Words::default());
        let dub = f.from(Origin::Best, "bn", &asr, &mut words).await.unwrap();
        assert_eq!((words.calls, asr.heard.load(SeqCst), dub.source.as_str()), (0, 0, "bn"), "no translation, no listening");
        assert!(dub.made_with.starts_with("as written + ") && dub.lines.iter().all(|l| l.translation == l.line.text && l.clip.is_some()));
        // English subtitles of a film spoken in Japanese: an English dub without translation.
        let english = f.from(Origin::Subtitles(Some(Pick::File(f.dir.path().join("film.en.srt")))), "en", &asr, &mut words).await.unwrap();
        assert_eq!((english.source.as_str(), words.calls), ("en", 0));
        // Bengali subtitles of a film spoken in Bengali: nothing to dub.
        let f = film(300.0, &beeps);
        f.subtitles("film.bn.srt", &beeps, Sync::SAME);
        let bengali = Beeps { guesses: Lock::new(vec![("bn", 0.95)]), ..Default::default() };
        let e = f.from(Origin::Best, "bn", &bengali, &mut words).await.unwrap_err();
        assert!(e.is::<Hopeless>() && e.to_string().contains("already in Bengali"), "{e:#}");
    }

    #[tokio::test]
    async fn subtitles_in_a_third_language_are_read_only_when_asked_for() {
        let beeps = talk(300.0);
        let f = film(300.0, &beeps);
        f.subtitles("film.fr.srt", &beeps, Sync::SAME);
        let (asr, mut words) = (Beeps::default(), Words::default());
        let heard = f.from(Origin::Best, "bn", &asr, &mut words).await.unwrap();
        assert!(heard.subtitles.is_none() && heard.source == "ja", "French for a Bengali dub of a Japanese film: listened to");
        let read = f.from(Origin::Subtitles(None), "bn", &asr, &mut words).await.unwrap();
        assert_eq!(read.subtitles.and_then(|s| s.language).as_deref(), Some("fr"));
    }

    #[tokio::test]
    async fn a_site_that_does_not_say_its_language_gives_subtitles_in_it_once_heard() {
        use std::io::{BufRead, BufReader, Write};
        let beeps = talk(300.0);
        let mut f = film(300.0, &beeps);
        f.subtitles("served.srt", &beeps, Sync::SAME);
        let body = std::fs::read(f.dir.path().join("served.srt")).unwrap();
        std::fs::remove_file(f.dir.path().join("served.srt")).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/ja.srt", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                BufReader::new(&s).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).for_each(drop);
                write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/x-subrip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).ok();
                s.write_all(&body).ok();
            }
        });
        // The site names no language; it offers Japanese (twice: ja and ja-JP) and Korean
        // subtitles made by people.
        f.media.site = true;
        f.media.site_subtitles = vec![("ko".into(), format!("{address}?ko"), "srt".into()), ("ja".into(), address.clone(), "srt".into()), ("ja-JP".into(), address, "srt".into())];
        let (asr, mut words) = (Beeps::default(), Words::default());
        let dub = f.from(Origin::Best, "bn", &asr, &mut words).await.unwrap();
        assert_eq!(dub.subtitles.and_then(|s| s.language).as_deref(), Some("ja"), "read the Japanese, once it was heard to be Japanese");
        assert_eq!((dub.source.as_str(), asr.heard.load(SeqCst)), ("ja", 0));
        assert!(f.dir.path().join("film.ja.srt").is_file() && !f.dir.path().join("film.ko.srt").exists(), "only what is used is fetched");
        assert!(!f.dir.path().join("film.ja-JP.srt").exists(), "one of a language");
    }

    /// A film whose beeps have these pitches: voices of people.
    fn voiced(seconds: f64, beeps: &[f64], hz: impl Fn(usize) -> f64) -> Film {
        let f = film(seconds, &[]);
        let mut samples = vec![0.0f32; (seconds * 16_000.0) as usize];
        for (i, at) in beeps.iter().enumerate() {
            let from = (at * 16_000.0) as usize;
            let step = 2.0 * std::f64::consts::PI * hz(i) / 16_000.0;
            samples[from..from + 16_000].iter_mut().enumerate().for_each(|(n, s)| *s = ((n as f64 * step).sin() * (0.1 + i as f64 * 0.005)) as f32);
        }
        let path = f.dir.path().join("voiced.wav");
        wav::write(&path, &Audio { rate: 16_000, samples }).unwrap();
        Film { media: Media::open(&path).unwrap(), beeps: beeps.to_vec(), ..f }
    }

    /// Voice prints by which beep it is: every second one has another speaker.
    struct Ears;
    #[async_trait]
    impl Prints for Ears {
        fn id(&self) -> String {
            "ears".into()
        }
        async fn prints(&self, wavs: &[&Path]) -> Result<Vec<Option<Vec<f32>>>> {
            wavs.iter().map(|w| Ok(beeps(w)?.first().map(|(_, n)| if n % 2 == 0 { vec![1.0, 0.1] } else { vec![0.1, 1.0] }))).collect()
        }
    }

    /// A voice that can make up others; all note what they say.
    struct Voices {
        name: String,
        said: std::sync::Arc<Lock<Vec<(String, String)>>>,
    }
    #[async_trait]
    impl Tts for Voices {
        fn id(&self) -> String {
            self.name.clone()
        }
        async fn speak(&self, items: &[(u32, String)], _: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()> {
            for (id, text) in items {
                self.said.lock().unwrap().push((self.name.clone(), text.clone()));
                on_clip(*id, Audio { rate: 8000, samples: (0..6400).map(|i| (i as f32).sin() * 0.5).collect() })?;
            }
            Ok(())
        }
        fn for_speaker(&self, kind: Kind, nth: usize) -> Option<Box<dyn Tts>> {
            Some(Box::new(Voices { name: format!("{kind:?} {nth}"), said: self.said.clone() }))
        }
    }

    #[tokio::test]
    async fn each_speaker_has_a_voice_of_their_own_wherever_the_film_was_begun() {
        let beeps = talk(300.0);
        let man_and_woman = |i: usize| if i.is_multiple_of(2) { 120.0 } else { 220.0 };
        let opts =
            Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25, origin: Origin::Speech, subtitles: false, version: None, speakers: true, voices: None };
        let said = std::sync::Arc::new(Lock::new(Vec::new()));
        let chosen = Voices { name: "chosen".into(), said: said.clone() };
        let run = |f: &'static Film, want: watch::Receiver<Want>, tell: Tell<'static>| {
            let (chosen, opts) = (&chosen, &opts);
            async move {
                let mut words = Words::default();
                make(&f.media, &f.cache, Engines { asr: &Beeps::default(), translator: &mut words, tts: chosen, prints: Some(&Ears) }, opts, want, tell).await
            }
        };
        let whole = || watch::channel(Want { whole: true, ..Want::default() }).1;
        // Prepared from the start.
        let a: &'static Film = Box::leak(Box::new(voiced(300.0, &beeps, man_and_woman)));
        let dub = run(a, whole(), Box::leak(Box::new(|_: &Dub, _: Step| ()))).await.unwrap();
        assert!(dub.made_with.ends_with(" + ears voices-1") && dub.lines.len() == beeps.len(), "{}", dub.made_with);
        let voices: HashSet<String> = said.lock().unwrap().iter().map(|(v, _)| v.clone()).collect();
        assert_eq!(voices, HashSet::from(["Man 0".to_string(), "Woman 0".to_string()]));
        for (i, l) in dub.lines.iter().enumerate() {
            assert_eq!(l.line.speaker, Some(if i % 2 == 0 { 1 } else { 2 }), "line {i}");
        }
        // Another copy, watched from the middle first, then prepared: the same people say the same lines.
        let b: &'static Film = Box::leak(Box::new(voiced(300.0, &beeps, man_and_woman)));
        let (send, want) = watch::channel(Want { position: 150.0, ..Want::default() });
        let watched = tokio::time::timeout(Duration::from_secs(3), run(b, want, Box::leak(Box::new(|_: &Dub, _: Step| ())))).await;
        assert!(watched.is_err(), "it waits for the film");
        drop(send);
        let later = run(b, whole(), Box::leak(Box::new(|_: &Dub, _: Step| ()))).await.unwrap();
        let together = |d: &Dub| d.lines.iter().map(|x| d.lines.iter().map(|y| x.line.speaker == y.line.speaker).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(together(&later), together(&dub));
        assert!(later.lines.iter().all(|l| l.clip.is_some()));
    }

    #[tokio::test]
    async fn a_dub_begun_with_one_voice_goes_on_with_one_voice() {
        let beeps = talk(300.0);
        let f = voiced(300.0, &beeps, |i| if i.is_multiple_of(2) { 120.0 } else { 220.0 });
        let said = std::sync::Arc::new(Lock::new(Vec::new()));
        let chosen = Voices { name: "chosen".into(), said: said.clone() };
        let opts =
            Options { target: lang::target("bn").unwrap(), source: None, max_rate: 1.25, origin: Origin::Speech, subtitles: false, version: None, speakers: true, voices: None };
        // Begun before speakers could be told apart, and left half done.
        let (send, want) = watch::channel(Want { position: 100.0, ..Want::default() });
        let mut words = Words::default();
        let mut tell = |_: &Dub, _: Step| ();
        let ear = Beeps::default();
        let begun = make(&f.media, &f.cache, Engines { asr: &ear, translator: &mut words, tts: &chosen, prints: None }, &opts, want, &mut tell);
        assert!(tokio::time::timeout(Duration::from_secs(3), begun).await.is_err());
        drop(send);
        let whole = watch::channel(Want { whole: true, ..Want::default() }).1;
        let dub = make(&f.media, &f.cache, Engines { asr: &Beeps::default(), translator: &mut words, tts: &chosen, prints: Some(&Ears) }, &opts, whole, &mut tell).await.unwrap();
        assert!(!dub.speakers && dub.lines.iter().all(|l| l.line.speaker.is_none()));
        assert!(said.lock().unwrap().iter().all(|(v, _)| v == "chosen"));
        assert_eq!(f.cache.dubs(&f.media.id).unwrap().len(), 1, "the same dub, gone on with");
        // Asked for by name: a version with a voice for each speaker, beside it.
        let asked = Options { voices: Some(true), ..opts.clone() };
        let whole = watch::channel(Want { whole: true, ..Want::default() }).1;
        let each = make(&f.media, &f.cache, Engines { asr: &Beeps::default(), translator: &mut words, tts: &chosen, prints: Some(&Ears) }, &asked, whole, &mut tell).await.unwrap();
        assert!(each.speakers && each.lines.iter().all(|l| l.line.speaker.is_some()));
        assert_eq!(f.cache.dubs(&f.media.id).unwrap().len(), 2);
        // One with voices for speakers is not gone on with one voice.
        let other = voiced(300.0, &beeps, |_| 150.0);
        let whole = watch::channel(Want { whole: true, ..Want::default() }).1;
        make(&other.media, &other.cache, Engines { asr: &Beeps::default(), translator: &mut words, tts: &chosen, prints: Some(&Ears) }, &opts, whole, &mut tell).await.unwrap();
        let whole = watch::channel(Want { whole: true, ..Want::default() }).1;
        let e =
            make(&other.media, &other.cache, Engines { asr: &Beeps::default(), translator: &mut words, tts: &chosen, prints: None }, &opts, whole, &mut tell).await.unwrap_err();
        assert!(e.is::<Hopeless>() && e.to_string().contains("anuvox-speakers"), "{e:#}");
    }

    #[tokio::test]
    async fn a_named_language_makes_a_version_of_its_own_and_going_back_finds_the_first() {
        let f = film(200.0, &[10.0, 70.0, 130.0]);
        let (mut words, voice) = (Words::default(), Voice::default());
        let run = |source: Option<&str>| Options {
            target: lang::target("bn").unwrap(),
            source: source.map(String::from),
            max_rate: 1.25,
            origin: Origin::Speech,
            subtitles: false,
            version: None,
            speakers: false,
            voices: None,
        };
        let whole = || watch::channel(Want { whole: true, ..Want::default() }).1;
        let asr = Beeps::default();
        let first = make(&f.media, &f.cache, Engines { asr: &asr, translator: &mut words, tts: &voice, prints: None }, &run(None), whole(), &mut |_, _| ()).await.unwrap();
        let named = make(&f.media, &f.cache, Engines { asr: &asr, translator: &mut words, tts: &voice, prints: None }, &run(Some("ko")), whole(), &mut |_, _| ()).await.unwrap();
        assert!(named.made_with.ends_with(" + spoken ko") && named.source == "ko", "{}", named.made_with);
        assert_eq!(f.cache.dubs(&f.media.id).unwrap().len(), 2, "beside the first, not over it");
        let calls = words.calls;
        let back = make(&f.media, &f.cache, Engines { asr: &asr, translator: &mut words, tts: &voice, prints: None }, &run(Some("")), whole(), &mut |_, _| ()).await.unwrap();
        assert_eq!((&back, words.calls), (&first, calls), "the first again, as it was, at no cost");
        // Naming the language it was found to speak is the same: nothing new.
        let same = make(&f.media, &f.cache, Engines { asr: &asr, translator: &mut words, tts: &voice, prints: None }, &run(Some("ja")), whole(), &mut |_, _| ()).await.unwrap();
        assert_eq!((same.made_with.contains("spoken"), words.calls, f.cache.dubs(&f.media.id).unwrap().len()), (false, calls, 2));
        // Said to speak Korean; then the first version chosen and gone on with, in the language
        // it was made in. The film still speaks Korean for what is made next.
        make(&f.media, &f.cache, Engines { asr: &asr, translator: &mut words, tts: &voice, prints: None }, &run(Some("ko")), whole(), &mut |_, _| ()).await.unwrap();
        let chosen = Options { version: Some(first.made_with.clone()), ..run(Some("")) };
        let again = make(&f.media, &f.cache, Engines { asr: &asr, translator: &mut words, tts: &voice, prints: None }, &chosen, whole(), &mut |_, _| ()).await.unwrap();
        assert_eq!(again, first);
        let next = make(&f.media, &f.cache, Engines { asr: &asr, translator: &mut words, tts: &voice, prints: None }, &run(None), whole(), &mut |_, _| ()).await.unwrap();
        assert!(next.made_with.ends_with(" + spoken ko"), "{}", next.made_with);
    }

    #[tokio::test]
    async fn a_named_language_counts_for_the_film_from_then_on() {
        let f = film(100.0, &[10.0, 40.0]);
        let asr = Beeps::default();
        let named = Ear::new(&f.media, &f.cache, &asr, Some("ko")).unwrap();
        named.hear(0).await.unwrap();
        let later = Ear::new(&f.media, &f.cache, &asr, None).unwrap();
        assert_eq!((later.language().as_deref(), later.transcript_key(0)), (Some("ko"), named.transcript_key(0)));
        later.hear(0).await.unwrap();
        assert_eq!(asr.heard.load(SeqCst), 1, "found again, not heard again");
        // Back to listening for it: what was heard so before is found again.
        let auto = Ear::new(&f.media, &f.cache, &asr, None).unwrap().transcript_key(0);
        let again = Ear::new(&f.media, &f.cache, &asr, Some("")).unwrap();
        assert_ne!(again.transcript_key(0), named.transcript_key(0));
        assert_eq!(Ear::new(&f.media, &f.cache, &asr, None).unwrap().transcript_key(0), again.transcript_key(0));
        let _ = auto;
    }

    #[tokio::test]
    async fn a_chosen_version_is_gone_on_with_only_as_it_was_made() {
        let f = film(100.0, &[10.0]);
        let opts = Options {
            target: lang::target("bn").unwrap(),
            source: None,
            max_rate: 1.25,
            origin: Origin::Speech,
            subtitles: false,
            version: Some("words + other voice".into()),
            speakers: false,
            voices: None,
        };
        let want = watch::channel(Want { whole: true, ..Want::default() }).1;
        let mut words = Words::default();
        let e = make(&f.media, &f.cache, Engines { asr: &Beeps::default(), translator: &mut words, tts: &Voice::default(), prints: None }, &opts, want, &mut |_, _| ())
            .await
            .unwrap_err();
        assert!(e.is::<Hopeless>() && words.calls == 0, "{e:#}");
    }

    #[tokio::test]
    async fn subtitles_inside_the_film_are_read_once() {
        let beeps = talk(300.0);
        let mut f = film(300.0, &beeps);
        f.subtitles("own.srt", &beeps, Sync { scale: 1.001, shift: 0.8 });
        let with = f.dir.path().join("with.mkv");
        let args = ["-nostdin", "-v", "error", "-i"];
        let both = ["-map", "0", "-map", "1", "-c:a", "copy", "-c:s", "srt", "-metadata:s:s:0", "language=eng"];
        media::run(std::process::Command::new("ffmpeg").args(args).arg(&f.media.path).arg("-i").arg(f.dir.path().join("own.srt")).args(both).arg(&with)).unwrap();
        std::fs::remove_file(f.dir.path().join("own.srt")).unwrap();
        f.media = Media::open(&with).unwrap();
        assert_eq!((f.media.subtitles.len(), f.media.subtitles[0].language.as_deref()), (1, Some("eng")));
        let (asr, mut words) = (Beeps::default(), Words::default());
        let dub = f.from(Origin::Best, "bn", &asr, &mut words).await.unwrap();
        assert_eq!(dub.subtitles, Some(subtitles::Source { pick: Pick::Track(0), language: Some("en".into()) }));
        assert_eq!((asr.heard.load(SeqCst), dub.lines.len()), (0, beeps.len()));
        // Kept, so that the film is read only once; another dub reads what was kept.
        let kept = f.cache.folder("subtitles").join(format!("{}.0.{}.srt", f.media.id, subtitles::VERSION));
        assert!(std::fs::read_to_string(&kept).unwrap().contains("said 7"));
        std::fs::write(&kept, std::fs::read_to_string(&kept).unwrap().replace("said 7", "told 7")).unwrap();
        let again = f.from(Origin::Subtitles(Some(Pick::Track(0))), "hi", &asr, &mut words).await.unwrap();
        assert_eq!((again.lines.len(), again.lines[7].line.text.as_str(), asr.heard.load(SeqCst)), (beeps.len(), "told 7", 0));
    }

    #[tokio::test]
    async fn subtitles_of_another_film_are_not_used() {
        let beeps = talk(400.0);
        let f = film(400.0, &beeps);
        let other: Vec<f64> = talk(500.0).into_iter().skip(9).map(|t| t * 0.93 - 20.0).filter(|t| *t > 1.0).collect();
        f.subtitles("film.srt", &other, Sync::SAME);
        let (asr, mut words) = (Beeps::default(), Words::default());
        let e = f.from(Origin::Subtitles(None), "bn", &asr, &mut words).await.unwrap_err();
        assert!(e.is::<Hopeless>() && e.to_string().contains("cannot be used (the subtitles: they do not match its speech)"), "{e:#}");
        let dub = f.from(Origin::Best, "bn", &asr, &mut words).await.unwrap();
        assert!(dub.subtitles.is_none() && asr.heard.load(SeqCst) > 0, "listened instead");
    }

    #[tokio::test]
    async fn a_dub_from_before_covers_its_whole_film_and_costs_nothing() {
        let f = film(100.0, &[10.0]);
        // As written by M1: no word about what is ready.
        let old = r#"{"source":"ja","target":"bn","made_with":"words + voice","gain":1.2,"lines":[{"line":{"id":1,"start":10.0,"end":11.0,"text":"はい"},"translation":"হ্যাঁ","clip":null,"start":10.0,"seconds":0.0,"rate":1.0}]}"#;
        let old: Dub = serde_json::from_str(old).unwrap();
        assert_eq!((old.ready_until(99.0), old.covered(100.0)), (Some(f64::INFINITY), 100.0));
        f.cache.save_dub(&f.media.id, &old).unwrap();
        let mut words = Words::default();
        assert_eq!(f.whole(&mut words, &Voice::default()).await.unwrap(), old);
        assert_eq!(words.calls, 0);
    }

    /// Subtitles for the film, and how often and how far they were told.
    async fn captions(f: &Film, target: &str, asr: &Beeps, words: Result<&mut dyn Translator>, position: f64) -> Result<Vec<crate::captions::Captions>> {
        let want = watch::channel(Want { position, whole: true, ..Want::default() }).1;
        let mut told = Vec::new();
        let mut tell = |c: &crate::captions::Captions| {
            told.push(c.clone());
            Ok(())
        };
        crate::captions::make(&f.media, &f.cache, (asr, words), lang::target(target).unwrap(), None, want, &mut tell).await?;
        Ok(told)
    }

    #[tokio::test]
    async fn subtitles_are_made_from_where_the_film_is_and_share_their_words_with_dubs() {
        let f = film(400.0, &SPEECH);
        let (mut words, asr) = (Words::default(), Beeps::default());
        let told = captions(&f, "bn", &asr, Ok(&mut words), 200.0).await.unwrap();
        assert!(told[0].lines[0].start > 100.0 && !told[0].whole, "it begins where the film is: {:?}", told[0].lines[0]);
        let all = told.last().unwrap();
        assert!(all.whole && all.done == 1.0);
        assert_eq!(all.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>(), (0..SPEECH.len()).map(|i| format!("bn {i}")).collect::<Vec<_>>());
        assert!(all.lines.iter().zip(&f.beeps).all(|(l, b)| (l.start - b).abs() < 0.02 && l.end >= l.start + 0.99));
        // Again, and a dub of the same film: nothing is heard or asked twice.
        let (calls, heard) = (words.calls, asr.heard.load(SeqCst));
        captions(&f, "bn", &asr, Ok(&mut words), 0.0).await.unwrap();
        assert_eq!((words.calls, asr.heard.load(SeqCst)), (calls, heard));
        f.whole(&mut words, &Voice::default()).await.unwrap();
        assert_eq!(words.calls, calls);
        // Kept as a file, and found again.
        let file = crate::captions::file(&f.cache, &f.media.id, 0, "bn");
        crate::captions::save(&f.cache, &file, &told[0]).unwrap();
        assert_eq!(crate::captions::made(&f.cache, &f.media.id, 0).iter().map(|m| (m.language.as_str(), m.whole)).collect::<Vec<_>>(), [("bn", false)]);
        crate::captions::save(&f.cache, &file, all).unwrap();
        assert!(crate::captions::made(&f.cache, &f.media.id, 0)[0].whole && crate::captions::made(&f.cache, &f.media.id, 1).is_empty());
        assert_eq!(crate::srt::read(&std::fs::read_to_string(file).unwrap()).len(), SPEECH.len());
    }

    #[tokio::test]
    async fn subtitles_in_the_spoken_language_need_no_translator() {
        let f = film(100.0, &[5.0, 70.0]);
        f.cache.keep(&format!("spoken {}/0", f.media.id), &"en").unwrap();
        let told = captions(&f, "en", &Beeps::default(), Err(anyhow::anyhow!("no account")), 0.0).await.unwrap();
        assert_eq!(told.last().unwrap().lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["beep 0", "beep 1"]);
        let e = captions(&f, "hi", &Beeps::default(), Err(anyhow::anyhow!("no account")), 0.0).await.unwrap_err();
        assert!(e.to_string().contains("no account"), "{e:#}");
        let silent = film(70.0, &[]);
        assert!(captions(&silent, "en", &Beeps::default(), Err(anyhow::anyhow!("no account")), 0.0).await.unwrap_err().is::<Hopeless>());
    }

    #[tokio::test]
    async fn subtitles_go_by_the_words_a_dub_has_read() {
        let f = film(400.0, &SPEECH);
        f.subtitles("film.en.srt", &SPEECH, Sync::SAME);
        let (mut words, asr) = (Words::default(), Beeps::default());
        f.from(Origin::Subtitles(None), "bn", &asr, &mut words).await.unwrap();
        let (calls, heard) = (words.calls, asr.heard.load(SeqCst));
        let told = captions(&f, "bn", &asr, Ok(&mut words), 0.0).await.unwrap();
        assert_eq!((words.calls, asr.heard.load(SeqCst)), (calls, heard), "a dub made from subtitles gives its words");
        assert_eq!(told.last().unwrap().lines[0].text, "said 0");
    }
}
