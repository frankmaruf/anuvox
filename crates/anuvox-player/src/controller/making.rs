//! Dubs that are still being made: asking for them, taking them into the running film, and
//! waiting when the film is faster.

use super::Controller;
use crate::control::{Making, Mode, Sound, Status, TrackKind, Version};
use anuvox_core::{
    cache::StoredDub,
    dubber::{Dubber, News, Wish},
    library::Added,
    pieces::Want,
    prepare::{Dub, Origin},
};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// The film waits when less than this is ready, and goes on when there is enough again.
const TOO_LITTLE: f64 = 0.25;
const ENOUGH: f64 = 5.0;
/// A stretch without words that is worth watching while the next line is being made.
const LONG_SILENCE: f64 = 30.0;
const TELL_PLACE_EVERY: Duration = Duration::from_millis(500);

/// Gets the lines of the open film whenever they change.
pub type ScriptReader = Box<dyn FnMut(Option<Arc<Dub>>) + Send>;

pub(super) struct Dubbing {
    maker: Option<Box<dyn Dubber>>,
    wish: Option<Wish>,
    /// The title of the film that is being dubbed; it need not be the open one.
    title: String,
    /// Whole films that wait, each with its title: one that stepped aside for what is being
    /// watched, or another language asked for while the first is being made.
    later: VecDeque<(Wish, String)>,
    /// The dub that is heard, as far as it goes.
    pub playing: Option<Arc<Dub>>,
    reader: Option<ScriptReader>,
    /// The film stands still because the next words are not ready.
    held: bool,
    /// The user would rather go on without them, in this film.
    impatient: bool,
    /// The film was moved, and has not yet arrived.
    pub moved: bool,
    told: Instant,
    again: u32,
    /// Where the words come from, for a film whose user said so.
    origin: Option<(String, Origin)>,
    /// A version the user chose to hear, rather than the newest.
    chosen: Option<Chosen>,
    /// The spoken language, for a film whose user named it.
    spoken: Option<(String, String)>,
    /// A voice for each speaker or one for everybody, for a film whose user said so.
    voices: Option<(String, bool)>,
    /// When the versions were last read, while one that is not among them grows.
    listed: Option<Instant>,
}

/// A version of a film's dub in one language, as chosen by the user.
struct Chosen {
    key: String,
    target: String,
    made_with: String,
    origin: Origin,
    /// The language it was heard in, as named ("": found by listening), and whether each speaker
    /// has a voice: it goes on as it was made, whatever was asked for since.
    source: Option<String>,
    voices: bool,
}

/// A wish for people: "the Hindi dub", "the English subtitles".
fn what(w: &Wish) -> String {
    let name = anuvox_core::lang::name(&w.target).unwrap_or(&w.target);
    format!("the {name} {}", if w.captions { "subtitles" } else { "dub" })
}

/// Voice and source of a dub, for people.
fn about(dub: &Dub) -> String {
    let voice = dub.made_with.split(" + ").nth(1).map(|tts| {
        let parts: Vec<&str> = tts.split(':').collect();
        match parts.as_slice() {
            ["omnivoice", _, description, ..] => format!("{description} voice"),
            [engine, ..] => format!("voice by {engine}"),
            [] => String::new(),
        }
    });
    let from = dub.subtitles.as_ref().map_or("by listening".to_string(), |s| format!("from {}", s.name()));
    let voice = if dub.speakers { Some("a voice for each speaker".to_string()) } else { voice };
    // Claude Code is the usual translator; another is named.
    let by = anuvox_core::engine::translated_by(&dub.made_with)
        .map(|p| if p == anuvox_core::config::THIS_COMPUTER { "translated on this computer".into() } else { format!("translated by {p}") });
    [voice.unwrap_or_default(), from, by.unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

impl Default for Dubbing {
    fn default() -> Self {
        Dubbing {
            maker: None,
            wish: None,
            title: String::new(),
            later: VecDeque::new(),
            playing: None,
            reader: None,
            held: false,
            impatient: false,
            moved: false,
            told: Instant::now(),
            again: 0,
            origin: None,
            chosen: None,
            spoken: None,
            voices: None,
            listed: None,
        }
    }
}

impl Controller {
    /// Who makes dubs. Without this only finished ones can be played.
    pub fn use_dubber(&mut self, maker: Box<dyn Dubber>) {
        self.dubbing.maker = Some(maker);
        self.state.can_dub = true;
    }

    /// The lines of the open film go here. They are not part of the state, which is copied many
    /// times a second.
    pub fn show_script_with(&mut self, reader: ScriptReader) {
        self.dubbing.reader = Some(reader);
    }

    pub(super) fn read_script(&mut self, dub: Option<Arc<Dub>>) {
        if let Some(r) = &mut self.dubbing.reader {
            r(dub);
        }
    }

    pub(super) fn can_dub(&self) -> bool {
        self.dubbing.maker.is_some()
    }

    /// Begins to make a dub of the open film, or goes on with it.
    pub(super) fn make_dub(&mut self, language: &str, whole: bool) -> Result<()> {
        let item = self.item.as_ref().context("nothing is open")?;
        if !self.can_dub() {
            bail!("dubs cannot be made here");
        }
        if self.state.site.as_ref().is_some_and(|s| s.live) {
            bail!("live streams cannot be dubbed yet");
        }
        anuvox_core::lang::target(language)?;
        self.dubbing.again += u32::from(self.state.making.as_ref().is_some_and(|m| m.problem.is_some()));
        let want = Want { position: self.state.position, jumps: 0, whole };
        let heard = self.heard_track();
        // A chosen version is gone on with as it was made, or not at all.
        let chosen = self.dubbing.chosen.as_ref().filter(|c| c.key == item.key && c.target == language);
        let origin = match chosen {
            Some(c) => c.origin.clone(),
            None => self.dubbing.origin.as_ref().filter(|(key, _)| *key == item.key).map_or(Origin::Best, |o| o.1.clone()),
        };
        let version = chosen.map(|c| c.made_with.clone());
        let (source, voices) = match chosen {
            Some(c) => (c.source.clone(), Some(c.voices)),
            None => (
                self.dubbing.spoken.as_ref().filter(|(key, _)| *key == item.key).map(|s| s.1.clone()),
                self.dubbing.voices.as_ref().filter(|(key, _)| *key == item.key).map(|v| v.1),
            ),
        };
        let wish = Wish {
            film: PathBuf::from(&item.source),
            key: item.key.clone(),
            track: heard,
            target: language.into(),
            again: self.dubbing.again,
            origin,
            version,
            source,
            voices,
            captions: false,
            want,
        };
        self.begin(wish)
    }

    /// The track of the film's own file that is listened to, counted from zero.
    fn heard_track(&self) -> usize {
        // mpv counts the tracks of the file itself from one, and those from other files after them.
        self.state.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.selected && !t.external).map_or(0, |t| t.id as usize - 1)
    }

    /// Gives this to the maker, or puts it in line.
    fn begin(&mut self, wish: Wish) -> Result<()> {
        let whole = wish.want.whole;
        let same = |w: &Wish| w.key == wish.key && w.target == wish.target && w.captions == wish.captions;
        self.dubbing.later.retain(|(w, _)| !same(w));
        // Another language of the same film waits its turn: nothing half made is thrown aside.
        let busy = self.state.making.as_ref().is_some_and(|m| m.problem.is_none());
        if let Some(now) = self.dubbing.wish.as_ref().filter(|w| whole && busy && w.want.whole && w.key == wish.key && !same(w)) {
            let said = if now.captions || wish.captions {
                format!("{} {} after {}", what(&wish), if wish.captions { "come" } else { "comes" }, what(now))
            } else {
                let name = |code: &str| anuvox_core::lang::name(code).unwrap_or("the dub").to_string();
                format!("{} is prepared after {}", name(&wish.target), name(&now.target))
            };
            self.dubbing.later.push_back((wish, self.state.title.clone()));
            self.show_line();
            self.notice(said);
            return Ok(());
        }
        let maker = self.dubbing.maker.as_mut().context("dubs cannot be made here")?;
        maker.wish(Some(wish.clone()));
        // What is made for watching comes back only after subtitles: of two dubs one is heard.
        if let Some(other) = self.dubbing.wish.take_if(|w| (w.want.whole || wish.captions && w.key == wish.key) && !same(w)) {
            self.dubbing.later.push_front((other, std::mem::take(&mut self.dubbing.title)));
        }
        self.dubbing.title.clone_from(&self.state.title);
        self.dubbing.moved = false;
        let done = self.state.making.take().filter(|_| self.dubbing.wish.as_ref().is_some_and(|w| w.same(&wish))).map_or(0.0, |m| m.done);
        self.state.making =
            Some(Making { title: self.state.title.clone(), here: true, language: wish.target.clone(), captions: wish.captions, whole, step: None, done, problem: None });
        self.dubbing.wish = Some(wish);
        self.show_line();
        Ok(())
    }

    /// Makes subtitles for the open film and shows them, or shows those that are there.
    pub(super) fn make_subtitles(&mut self, language: &str) -> Result<()> {
        let item = self.item.as_ref().context("nothing is open")?;
        let (key, film) = (item.key.clone(), PathBuf::from(&item.source));
        anuvox_core::lang::target(language)?;
        if let Some(m) = self.state.made_subtitles.iter().find(|m| m.language == language).cloned() {
            self.show_made(&m.file, true)?;
            if m.whole {
                return Ok(());
            }
        }
        if !self.can_dub() {
            bail!("subtitles cannot be made here");
        }
        if self.state.site.as_ref().is_some_and(|s| s.live) {
            bail!("live streams cannot have subtitles made yet");
        }
        self.dubbing.again += u32::from(self.state.making.as_ref().is_some_and(|m| m.problem.is_some()));
        self.begin(Wish {
            film,
            track: self.heard_track(),
            target: language.into(),
            again: self.dubbing.again,
            origin: Origin::Best,
            version: None,
            source: self.dubbing.spoken.as_ref().filter(|(k, _)| *k == key).map(|s| s.1.clone()),
            voices: None,
            captions: true,
            want: Want { position: self.state.position, jumps: 0, whole: true },
            key,
        })
    }

    /// Reads again which subtitles were made for the open film.
    pub(super) fn list_made(&mut self) {
        let track = self.heard_track();
        self.state.made_subtitles = self.item.as_ref().map_or(vec![], |i| anuvox_core::captions::made(&self.cache, &i.key, track));
    }

    /// Takes the subtitles in this file into the film, or what is new in them. `choose` shows
    /// them; otherwise that stays as it is.
    fn show_made(&mut self, file: &Path, choose: bool) -> Result<()> {
        let name = file.to_string_lossy().into_owned();
        let tracks = self.mpv.get("track-list")?;
        let known = tracks.as_array().into_iter().flatten().find(|t| t["type"] == "sub" && t["external-filename"] == name.as_str());
        let shown = known.is_some_and(|t| t["selected"] == true);
        let first = known.is_none();
        if let Some(id) = known.and_then(|t| t["id"].as_i64()) {
            // mpv reads a file once. Out and in again it keeps its place among the tracks.
            self.mpv.command(&["sub-remove", &id.to_string()])?;
        }
        self.add_file(Added { subtitle: true, file: name }, if choose || shown || first { "select" } else { "auto" })
    }

    /// Deletes the subtitles made for the open film; those being made are stopped.
    pub(super) fn delete_made(&mut self) -> Result<()> {
        let key = self.item.as_ref().context("nothing is open")?.key.clone();
        self.dubbing.later.retain(|(w, _)| !(w.captions && w.key == key));
        if self.dubbing.wish.as_ref().is_some_and(|w| w.captions && w.key == key) {
            self.next_in_line();
        }
        let tracks = self.mpv.get("track-list")?;
        for m in std::mem::take(&mut self.state.made_subtitles) {
            let name = m.file.to_string_lossy().into_owned();
            for t in tracks.as_array().into_iter().flatten().filter(|t| t["type"] == "sub" && t["external-filename"] == name.as_str()) {
                self.mpv.command(&["sub-remove", &t["id"].to_string()])?;
            }
            self.item.iter_mut().for_each(|i| i.added.retain(|a| a.file != name));
            std::fs::remove_file(&m.file).with_context(|| format!("cannot delete {name}"))?;
        }
        self.show_line();
        self.list_made();
        self.changed = true;
        Ok(())
    }

    /// Which languages of the open film wait to be prepared.
    fn show_line(&mut self) {
        let here = self.item.as_ref().map(|i| i.key.as_str());
        let waiting = |captions| self.dubbing.later.iter().map(|l| &l.0).filter(|w| Some(w.key.as_str()) == here && w.captions == captions).map(|w| w.target.clone()).collect();
        (self.state.dubs_in_line, self.state.subtitles_in_line) = (waiting(false), waiting(true));
    }

    /// Nothing is made any more, except what had to step aside for this.
    fn next_in_line(&mut self) {
        self.state.making = None;
        self.dubbing.wish = None;
        let Some(maker) = &mut self.dubbing.maker else { return };
        let later = self.dubbing.later.pop_front();
        maker.wish(later.as_ref().map(|l| l.0.clone()));
        if let Some((wish, title)) = later {
            let here = self.item.as_ref().is_some_and(|i| i.key == wish.key);
            self.state.making =
                Some(Making { title: title.clone(), here, language: wish.target.clone(), captions: wish.captions, whole: wish.want.whole, step: None, done: 0.0, problem: None });
            (self.dubbing.wish, self.dubbing.title) = (Some(wish), title);
        }
        self.show_line();
    }

    /// A film was opened. It may be the one that is being dubbed.
    pub(super) fn meet_dub(&mut self) {
        if let (Some(m), Some(w), Some(i)) = (&mut self.state.making, &self.dubbing.wish, &self.item) {
            m.here = w.key == i.key;
        }
        self.show_line();
    }

    /// The film speaks another language than was heard: listening begins anew in it.
    pub(super) fn spoken(&mut self, code: &str) -> Result<()> {
        let key = self.item.as_ref().context("nothing is open")?.key.clone();
        // What it was heard as already: nothing to do, and nothing to pay for.
        if self.state.dub_spoken.as_deref().is_some_and(|heard| anuvox_core::lang::same(heard, code)) {
            return Ok(());
        }
        // Nothing named: found by listening again.
        if !code.is_empty() {
            anuvox_core::lang::name(code).with_context(|| format!("'{code}' is no language Anuvox knows"))?;
        }
        self.dubbing.spoken = Some((key, code.into()));
        // By listening, as the newest version was made.
        self.dubbing.chosen = None;
        let making = self.state.making.as_ref().filter(|m| m.here && !m.captions).map(|m| (m.language.clone(), m.whole));
        let heard = if let Sound::Dub(l) = &self.state.sound { Some((l.clone(), false)) } else { None };
        match making.or(heard) {
            Some((language, whole)) => self.make_dub(&language, whole),
            None => Ok(()),
        }
    }

    /// The dub being made, if it stopped with a problem, asked for again: that counts as new.
    pub(super) fn dub_again(&mut self) -> Result<()> {
        match self.state.making.as_ref().filter(|m| m.here && m.problem.is_some()).map(|m| (m.language.clone(), m.whole, m.captions)) {
            Some((language, _, true)) => self.make_subtitles(&language),
            Some((language, whole, false)) => self.make_dub(&language, whole),
            None => Ok(()),
        }
    }

    /// Another version of the dub that is heard, with a voice for each speaker or one for all.
    pub(super) fn voices(&mut self, each: bool) -> Result<()> {
        let key = self.item.as_ref().context("nothing is open")?.key.clone();
        self.dubbing.voices = Some((key, each));
        self.dubbing.chosen = None;
        let making = self.state.making.as_ref().filter(|m| m.here && !m.captions).map(|m| (m.language.clone(), m.whole));
        let heard = if let Sound::Dub(l) = &self.state.sound { Some((l.clone(), false)) } else { None };
        match making.or(heard) {
            Some((language, whole)) => self.make_dub(&language, whole),
            None => Ok(()),
        }
    }

    /// Makes the dub that is heard or made anew, from subtitles or from listening.
    pub(super) fn dub_from(&mut self, subtitles: bool) -> Result<()> {
        let key = self.item.as_ref().context("nothing is open")?.key.clone();
        self.dubbing.origin = Some((key.clone(), if subtitles { Origin::Subtitles(None) } else { Origin::Speech }));
        self.dubbing.chosen = None; // a new version is made
        let making = self.state.making.as_ref().filter(|m| m.here && !m.captions).map(|m| (m.language.clone(), m.whole));
        let heard = if let Sound::Dub(l) = &self.state.sound { Some((l.clone(), false)) } else { None };
        match making.or(heard) {
            Some((language, whole)) => self.make_dub(&language, whole),
            None => Ok(()),
        }
    }

    pub(super) fn stop_dub(&mut self) {
        if self.dubbing.wish.is_some() {
            self.next_in_line();
        }
        // A dub with gaps that nobody fills is none to listen to by itself.
        if self.dubbing.playing.as_ref().is_some_and(|d| d.lines.iter().all(|l| l.clip.is_none())) {
            self.use_sound(Sound::Original).ok();
        }
    }

    pub(super) fn go_on_without(&mut self) {
        self.dubbing.impatient = true;
    }

    /// A dub for watching that waits is of no more use.
    pub(super) fn nobody_watches(&mut self) {
        self.dubbing.later.retain(|(w, _)| w.want.whole);
    }

    /// The open film is left. A dub for watching it is of no more use; one of the whole film
    /// is made to its end.
    pub(super) fn leave_dub(&mut self) {
        self.nobody_watches();
        if self.dubbing.wish.as_ref().is_some_and(|w| !w.want.whole) {
            self.next_in_line();
        } else if let Some(m) = &mut self.state.making {
            m.here = false;
        }
        (self.dubbing.playing, self.dubbing.held, self.dubbing.impatient, self.dubbing.moved) = (None, false, false, false);
        (self.state.waiting_for_dub, self.state.dub_from, self.state.dub_spoken) = (false, None, None);
        self.state.dub_ready.clear();
        self.state.dubs_in_line.clear();
        self.state.subtitles_in_line.clear();
        self.state.made_subtitles.clear();
        self.read_script(None);
    }

    /// The user pauses or goes on by hand. Says whether that is already done.
    pub(super) fn pause_while_waiting(&mut self) -> bool {
        if !std::mem::take(&mut self.dubbing.held) {
            return false;
        }
        // It stands still already; from now on because the user wants it.
        (self.state.waiting_for_dub, self.state.status) = (false, Status::Paused);
        true
    }

    pub(super) fn holds(&self) -> bool {
        self.dubbing.held
    }

    /// Whether this dub belongs to the open film and is the one that is heard.
    fn heard(&self, key: &str, language: &str) -> bool {
        self.item.as_ref().is_some_and(|i| i.key == key) && self.state.sound == Sound::Dub(language.into())
    }

    pub(super) fn follow_making(&mut self) {
        while let Some(news) = self.dubbing.maker.as_mut().and_then(|m| m.news()) {
            self.take_news(news);
        }
        self.tell_place();
        self.wait_for_dub();
    }

    fn take_news(&mut self, news: News) {
        // News about work that was called off may still be on its way.
        let wanted = |key: &str, target: &str, captions: bool| self.dubbing.wish.as_ref().is_some_and(|w| w.key == key && w.target == target && w.captions == captions);
        match news {
            News::Grown { key, dub, step, done } if wanted(&key, &dub.target, false) => {
                if let Some(m) = &mut self.state.making {
                    (m.step, m.problem, m.done) = (Some(step), None, done);
                }
                self.take_dub(&key, dub);
                self.changed = true;
            }
            News::Finished { key, dub } if wanted(&key, &dub.target, false) => {
                let name = anuvox_core::lang::name(&dub.target).unwrap_or(&dub.target);
                let ready = format!("The {name} dub of {} is ready", self.dubbing.title);
                if self.dubbing.wish.as_ref().is_some_and(|w| w.want.whole) {
                    self.notice(ready);
                }
                self.next_in_line();
                self.take_dub(&key, dub);
                if self.item.as_ref().is_some_and(|i| i.key == key) {
                    self.list_dubs().ok();
                }
                self.changed = true;
            }
            News::Failed { key, target, captions: false, reason, again_in } if wanted(&key, &target, false) && again_in.is_none() && self.read_in_vain(&key) => {
                // The subtitles that were asked for cannot be used: the dub goes on as it was made.
                self.dubbing.origin = None;
                let mut why = reason.chars();
                let first = why.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
                self.notice(format!("{first}{}. The film is listened to instead", why.as_str()));
                if let Some((language, whole)) = self.state.making.as_ref().map(|m| (m.language.clone(), m.whole)) {
                    self.make_dub(&language, whole).ok();
                }
                self.changed = true;
            }
            News::Captions { key, target, file, step, done, whole } if wanted(&key, &target, true) => {
                if let Some(m) = &mut self.state.making {
                    (m.step, m.problem, m.done) = (Some(step), None, done);
                }
                if self.item.as_ref().is_some_and(|i| i.key == key) {
                    if let Err(e) = self.show_made(&file, false) {
                        tracing::warn!("the subtitles cannot be shown: {e:#}");
                    }
                    self.list_made();
                }
                if whole {
                    let name = anuvox_core::lang::name(&target).unwrap_or(&target);
                    let ready = format!("The {name} subtitles of {} are ready", self.dubbing.title);
                    self.next_in_line();
                    self.notice(ready);
                }
                self.changed = true;
            }
            News::Failed { key, target, captions, reason, again_in } if wanted(&key, &target, captions) => {
                let when = match again_in.map(|t| t.as_secs().div_ceil(60)) {
                    None => String::new(),
                    Some(1) => ". Trying again in a minute".into(),
                    Some(m) => format!(". Trying again in {m} minutes"),
                };
                if let Some(m) = &mut self.state.making {
                    m.problem = Some(reason.clone());
                }
                self.notice(format!("The {} stopped: {reason}{when}", if captions { "subtitles" } else { "dub" }));
            }
            _ => {}
        }
    }

    /// The user asked for this film's subtitles.
    fn read_in_vain(&self, key: &str) -> bool {
        self.dubbing.origin.as_ref().is_some_and(|(k, o)| k == key && matches!(o, Origin::Subtitles(_)))
    }

    /// The dubs of the open film: languages, those in parts, and every version.
    pub(super) fn list_dubs(&mut self) -> Result<Vec<StoredDub>> {
        let Some(item) = &self.item else { return Ok(vec![]) };
        let stored = self.cache.dubs(&item.key)?;
        let mut dubs: Vec<String> = Vec::new();
        for d in &stored {
            if !dubs.contains(&d.dub.target) {
                dubs.push(d.dub.target.clone());
            }
        }
        let whole: Vec<&String> = stored.iter().filter(|d| d.dub.ready.is_none()).map(|d| &d.dub.target).collect();
        self.state.partial_dubs = dubs.iter().filter(|l| !whole.contains(l)).cloned().collect();
        self.state.dubs = dubs;
        let version = |d: &StoredDub| Version {
            id: d.id,
            language: d.dub.target.clone(),
            made: d.made.chars().take(16).collect(),
            about: about(&d.dub),
            made_with: d.dub.made_with.clone(),
            whole: d.dub.ready.is_none(),
            heard: false,
        };
        self.state.versions = stored.iter().map(version).collect();
        self.dubbing.listed = Some(Instant::now());
        self.mark_heard();
        Ok(stored)
    }

    /// Which version is heard.
    pub(super) fn mark_heard(&mut self) {
        let (playing, sound) = (self.dubbing.playing.clone(), self.state.sound.clone());
        for v in &mut self.state.versions {
            v.heard = sound == Sound::Dub(v.language.clone()) && playing.as_ref().is_some_and(|p| p.target == v.language && p.made_with == v.made_with);
        }
    }

    /// The `made_with` of the version chosen for this film and language, if one was.
    pub(super) fn chosen_version(&self, key: &str, language: &str) -> Option<String> {
        self.dubbing.chosen.as_ref().filter(|c| c.key == key && c.target == language).map(|c| c.made_with.clone())
    }

    /// Plays another version of a dub.
    pub(super) fn use_version(&mut self, id: i64) -> Result<()> {
        let key = self.item.as_ref().context("nothing is open")?.key.clone();
        let d = self.cache.dubs(&key)?.into_iter().find(|d| d.id == id).context("this film has no dub with that number")?.dub;
        let origin = d.subtitles.as_ref().map_or(Origin::Speech, |s| Origin::Subtitles(Some(s.pick.clone())));
        // What is being made for watching belongs to another version; a whole film goes on.
        if self.state.making.as_ref().is_some_and(|m| m.here && !m.captions && !m.whole && m.language == d.target) {
            self.next_in_line();
        }
        // Made by listening: in the language named then, or found by listening.
        let source = d.subtitles.is_none().then(|| d.made_with.split(" + ").find_map(|p| p.strip_prefix("spoken ")).unwrap_or_default().to_string());
        self.dubbing.chosen = Some(Chosen { key, target: d.target.clone(), made_with: d.made_with.clone(), origin, source, voices: d.speakers });
        self.wanted_dub = Some(id);
        self.use_sound(Sound::Dub(d.target))
    }

    /// Deletes a version that is neither heard nor perhaps being made.
    pub(super) fn delete_version(&mut self, id: i64) -> Result<()> {
        let key = self.item.as_ref().context("nothing is open")?.key.clone();
        let d = self.cache.dubs(&key)?.into_iter().find(|d| d.id == id).context("this film has no dub with that number")?.dub;
        if self.state.versions.iter().any(|v| v.id == id && v.heard) {
            bail!("the version that is heard cannot be deleted");
        }
        // What is made goes on with a chosen version, or with the one the settings name.
        let made_now = self.dubbing.wish.as_ref().is_some_and(|w| w.key == key && !w.captions && w.version.as_ref().is_none_or(|v| *v == d.made_with));
        if d.ready.is_some() && made_now && self.state.making.as_ref().is_some_and(|m| m.here && m.language == d.target) {
            bail!("this version may be the one that is being made. Stop that first");
        }
        self.cache.delete_dub(id)?;
        if self.chosen_version(&key, &d.target).is_some_and(|m| m == d.made_with) {
            self.dubbing.chosen = None;
        }
        self.list_dubs()?;
        self.changed = true;
        Ok(())
    }

    /// Takes a grown dub into the film, if it is the film's.
    fn take_dub(&mut self, key: &str, dub: Arc<Dub>) {
        if self.item.as_ref().is_none_or(|i| i.key != key) {
            return;
        }
        // A version that is not listed yet is read again now and then, until it is stored.
        let listed = self.state.versions.iter().any(|v| v.language == dub.target && v.made_with == dub.made_with);
        if !listed && self.dubbing.listed.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            self.list_dubs().ok();
        }
        // Another version than the chosen one is not heard.
        if self.chosen_version(key, &dub.target).is_some_and(|m| m != dub.made_with) {
            return;
        }
        if !self.state.dubs.contains(&dub.target) && dub.lines.iter().any(|l| l.clip.is_some()) {
            self.state.dubs.insert(0, dub.target.clone());
        }
        self.state.partial_dubs.retain(|l| *l != dub.target);
        if dub.ready.is_some() {
            self.state.partial_dubs.push(dub.target.clone());
        }
        if self.heard(key, &dub.target) {
            if let Some(v) = &self.voice {
                v.grow(dub.clone());
            }
            self.play_dub(dub.clone());
        }
        self.read_script(Some(dub));
    }

    pub(super) fn play_dub(&mut self, dub: Arc<Dub>) {
        self.state.dub_ready = dub.ready.clone().unwrap_or_else(|| vec![(0.0, self.state.duration.max(dub.lines.last().map_or(0.0, |l| l.line.end)))]);
        self.state.dub_from = dub.subtitles.as_ref().map(|s| s.name());
        self.state.dub_spoken = (dub.subtitles.is_none() && !dub.source.is_empty()).then(|| dub.source.clone());
        self.state.dub_each_voice = dub.speakers;
        self.dubbing.playing = Some(dub);
        self.mark_heard();
    }

    /// The maker must know where the film is, to stay ahead of it.
    fn tell_place(&mut self) {
        let here = self.item.as_ref().map(|i| i.key.as_str());
        let (Some(w), Some(m)) = (&mut self.dubbing.wish, &mut self.dubbing.maker) else { return };
        if here != Some(w.key.as_str()) || self.dubbing.told.elapsed() < TELL_PLACE_EVERY && !self.dubbing.moved {
            return;
        }
        if self.seeking.is_some() || self.state.status == Status::Loading {
            return; // not there yet
        }
        self.dubbing.told = Instant::now();
        w.want.jumps += u64::from(std::mem::take(&mut self.dubbing.moved));
        w.want.position = self.state.position;
        m.wish(Some(w.clone()));
    }

    /// Holds the film when the next words are not ready, and lets it go when enough are.
    fn wait_for_dub(&mut self) {
        let s = &self.state;
        let Some(dub) = &self.dubbing.playing else { return };
        let coming = s.making.as_ref().is_some_and(|m| m.here && !m.captions && m.problem.is_none() && s.sound == Sound::Dub(m.language.clone()));
        let wanted = self.settings.dub.wait && !self.dubbing.impatient && s.mode != Mode::Original && (s.speed - 1.0).abs() < 1e-3;
        let until = dub.ready_until(s.position).unwrap_or(s.position);
        let to_the_end = until >= s.duration - 0.5 || s.position >= s.duration - 0.5;
        // Silence counts as ready. Going on into it is of no use when the next line is not there.
        let spoken = dub.lines.iter().any(|l| l.clip.is_some() && (s.position..until).contains(&l.start));
        let enough = until - s.position >= ENOUGH && (spoken || until - s.position >= LONG_SILENCE);
        if self.dubbing.held {
            if !(coming && wanted) || to_the_end || enough {
                self.dubbing.held = false;
                (self.state.waiting_for_dub, self.changed) = (false, true);
                self.mpv.set("pause", json!(false)).ok();
            }
        } else if coming && wanted && !to_the_end && s.status == Status::Playing && self.seeking.is_none() && until - s.position < TOO_LITTLE {
            self.dubbing.held = true;
            (self.state.waiting_for_dub, self.changed) = (true, true);
            self.mpv.set("pause", json!(true)).ok();
        }
    }
}
