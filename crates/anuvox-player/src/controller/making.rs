//! Dubs that are still being made: asking for them, taking them into the running film, and
//! waiting when the film is faster.

use super::Controller;
use crate::{
    control::{Making, Mode, Sound, Status, TrackKind},
    queue,
};
use anuvox_core::{
    dubber::{Dubber, News, Wish},
    pieces::Want,
    prepare::{Dub, Origin},
};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::{
    path::PathBuf,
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
    /// A whole film that stepped aside for one that is being watched, with its title.
    later: Option<(Wish, String)>,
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
}

impl Default for Dubbing {
    fn default() -> Self {
        Dubbing {
            maker: None,
            wish: None,
            title: String::new(),
            later: None,
            playing: None,
            reader: None,
            held: false,
            impatient: false,
            moved: false,
            told: Instant::now(),
            again: 0,
            origin: None,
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
        let maker = self.dubbing.maker.as_mut().context("dubs cannot be made here")?;
        if queue::is_address(&item.source) {
            bail!("films from the internet cannot be dubbed yet. Save this one first");
        }
        anuvox_core::lang::target(language)?;
        self.dubbing.again += u32::from(self.state.making.as_ref().is_some_and(|m| m.problem.is_some()));
        let want = Want { position: self.state.position, jumps: 0, whole };
        // mpv counts the tracks of the file itself from one, and those from other files after them.
        let heard = self.state.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.selected && !t.external).map_or(0, |t| t.id as usize - 1);
        let origin = self.dubbing.origin.as_ref().filter(|(key, _)| *key == item.key).map_or(Origin::Best, |o| o.1.clone());
        let wish = Wish { film: PathBuf::from(&item.source), key: item.key.clone(), track: heard, target: language.into(), again: self.dubbing.again, origin, want };
        maker.wish(Some(wish.clone()));
        if let Some(other) = self.dubbing.wish.take_if(|w| w.want.whole && w.key != wish.key) {
            self.dubbing.later = Some((other, std::mem::take(&mut self.dubbing.title)));
        }
        self.dubbing.title.clone_from(&self.state.title);
        self.dubbing.moved = false;
        let done = self.state.making.take().filter(|m| m.language == language && self.dubbing.wish.as_ref().is_some_and(|w| w.same(&wish))).map_or(0.0, |m| m.done);
        self.state.making = Some(Making { title: self.state.title.clone(), here: true, language: language.into(), whole, step: None, done, problem: None });
        self.dubbing.wish = Some(wish);
        Ok(())
    }

    /// Nothing is made any more, except what had to step aside for this.
    fn next_in_line(&mut self) {
        self.state.making = None;
        self.dubbing.wish = None;
        let Some(maker) = &mut self.dubbing.maker else { return };
        let later = self.dubbing.later.take();
        maker.wish(later.as_ref().map(|l| l.0.clone()));
        if let Some((wish, title)) = later {
            let here = self.item.as_ref().is_some_and(|i| i.key == wish.key);
            self.state.making = Some(Making { title: title.clone(), here, language: wish.target.clone(), whole: true, step: None, done: 0.0, problem: None });
            (self.dubbing.wish, self.dubbing.title) = (Some(wish), title);
        }
    }

    /// A film was opened. It may be the one that is being dubbed.
    pub(super) fn meet_dub(&mut self) {
        if let (Some(m), Some(w), Some(i)) = (&mut self.state.making, &self.dubbing.wish, &self.item) {
            m.here = w.key == i.key;
        }
    }

    /// Makes the dub that is heard or made anew, from subtitles or from listening.
    pub(super) fn dub_from(&mut self, subtitles: bool) -> Result<()> {
        let key = self.item.as_ref().context("nothing is open")?.key.clone();
        self.dubbing.origin = Some((key.clone(), if subtitles { Origin::Subtitles(None) } else { Origin::Speech }));
        let making = self.state.making.as_ref().filter(|m| m.here).map(|m| (m.language.clone(), m.whole));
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

    /// The open film is left. A dub for watching it is of no more use; one of the whole film
    /// is made to its end.
    pub(super) fn leave_dub(&mut self) {
        if self.dubbing.wish.as_ref().is_some_and(|w| !w.want.whole) {
            self.next_in_line();
        } else if let Some(m) = &mut self.state.making {
            m.here = false;
        }
        (self.dubbing.playing, self.dubbing.held, self.dubbing.impatient, self.dubbing.moved) = (None, false, false, false);
        (self.state.waiting_for_dub, self.state.dub_from) = (false, None);
        self.state.dub_ready.clear();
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
        let wanted = |key: &str, target: &str| self.dubbing.wish.as_ref().is_some_and(|w| w.key == key && w.target == target);
        match news {
            News::Grown { key, dub, step, done } if wanted(&key, &dub.target) => {
                if let Some(m) = &mut self.state.making {
                    (m.step, m.problem, m.done) = (Some(step), None, done);
                }
                self.take_dub(&key, dub);
                self.changed = true;
            }
            News::Finished { key, dub } if wanted(&key, &dub.target) => {
                let name = anuvox_core::lang::name(&dub.target).unwrap_or(&dub.target);
                let ready = format!("The {name} dub of {} is ready", self.dubbing.title);
                if self.dubbing.wish.as_ref().is_some_and(|w| w.want.whole) {
                    self.notice(ready);
                }
                self.next_in_line();
                self.take_dub(&key, dub);
                self.changed = true;
            }
            News::Failed { key, target, reason, again_in } if wanted(&key, &target) && again_in.is_none() && self.read_in_vain(&key) => {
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
            News::Failed { key, target, reason, again_in } if wanted(&key, &target) => {
                let when = match again_in.map(|t| t.as_secs().div_ceil(60)) {
                    None => String::new(),
                    Some(1) => ". Trying again in a minute".into(),
                    Some(m) => format!(". Trying again in {m} minutes"),
                };
                if let Some(m) = &mut self.state.making {
                    m.problem = Some(reason.clone());
                }
                self.notice(format!("The dub stopped: {reason}{when}"));
            }
            _ => {}
        }
    }

    /// The user asked for this film's subtitles.
    fn read_in_vain(&self, key: &str) -> bool {
        self.dubbing.origin.as_ref().is_some_and(|(k, o)| k == key && matches!(o, Origin::Subtitles(_)))
    }

    /// Takes a grown dub into the film, if it is the film's.
    fn take_dub(&mut self, key: &str, dub: Arc<Dub>) {
        if self.item.as_ref().is_none_or(|i| i.key != key) {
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
        self.dubbing.playing = Some(dub);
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
        let coming = s.making.as_ref().is_some_and(|m| m.here && m.problem.is_none() && s.sound == Sound::Dub(m.language.clone()));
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
