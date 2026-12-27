//! The player: applies commands, follows mpv, and remembers everything worth remembering.

mod enhance;
mod making;
mod online;
mod rest;
mod sound;

pub use making::ScriptReader;

use crate::{
    control::{Chapter, Command, Mode, Output, Repeat, Sleep, Sound, State, Status, Track, TrackKind},
    dub::Voice,
    queue::{self, Queue},
    transport::{End, Event, Transport},
};
use anuvox_core::{
    cache::Cache,
    config::{DubConfig, PlayerConfig, Quality},
    library::{self, Added, Item, Library},
    media,
    prepare::Dub,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

const SAVE_EVERY: Duration = Duration::from_secs(5);
const LOOK_AT_OUTPUT_EVERY: Duration = Duration::from_secs(1);
/// After this many items in a row that cannot be played, something else is wrong.
const MAX_FAILURES: usize = 3;
/// "Previous" returns to the start of the item first when it has run this long.
const RESTART_AFTER: f64 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub player: PlayerConfig,
    pub dub: DubConfig,
    /// Show notices in mpv's own window.
    pub show_notices: bool,
    /// Play no dub sound, for tests.
    pub silent: bool,
    /// How films from the internet are found.
    pub ytdlp: anuvox_core::online::Ytdlp,
}

/// How the player finds out which output the system uses.
pub type OutputProbe = Box<dyn FnMut() -> Option<String> + Send>;

/// Takes a picture for the clipboard, as a PNG file.
pub type Copier = Box<dyn FnMut(Vec<u8>) + Send>;

pub struct Controller {
    mpv: Box<dyn Transport>,
    library: Library,
    cache: Cache,
    settings: Settings,
    new_settings: Option<Receiver<Settings>>,
    probe: OutputProbe,
    copier: Option<Copier>,
    queue: Queue,
    state: State,
    /// The open item as it will be saved.
    item: Option<Item>,
    /// False until the tracks mpv chose by itself are known; later changes are the user's.
    settled: bool,
    voice: Option<Voice>,
    dubbing: making::Dubbing,
    /// The subtitle track that went away for the dub.
    put_away: Option<i64>,
    /// The subtitle track the player itself has just asked mpv for.
    own_subtitle: Option<i64>,
    /// Asked for before opening, for the next item only: a sound, or a dub by its number.
    wanted_sound: Option<Sound>,
    wanted_dub: Option<i64>,
    original_level: f32,
    output: library::Output,
    /// The history was cleared while this item was open: nothing is noted until the next one.
    forgotten: bool,
    /// Files added before the item was open. They are chosen as soon as it is.
    early: Vec<Added>,
    failures: usize,
    /// The site is being asked about the open film, and what it answered last.
    asking: Option<online::Asking>,
    answered: Option<online::Answer>,
    /// Where the next film starts, whatever was saved for it: a new quality goes on from here.
    restart_at: Option<f64>,
    refused: online::Refused,
    /// Where the user wants subtitles, how much below is covered, and the places told to mpv
    /// that it has not confirmed yet, with the newest last.
    subtitle_place: f64,
    covered: f64,
    places_sent: Vec<f64>,
    enhancing: enhance::Enhancing,
    /// Anuvox's own audio filters in mpv now.
    shaped: sound::Shape,
    /// Audio delays told to mpv lately, with the film's own delay in each.
    delays_sent: std::collections::VecDeque<(f64, f64)>,
    saved: Instant,
    looked: Instant,
    /// Until the picture is at the new place, positions mpv reports are old ones.
    seeking: Option<Instant>,
    changed: bool,
    /// When the sleep timer pauses the film.
    sleep_at: Option<Instant>,
    /// Set when the last item has ended by itself.
    finished: bool,
}

/// What is restored after closing.
#[derive(Serialize, Deserialize)]
struct Session {
    queue: Queue,
    mode: Mode,
    output: String,
}

const OBSERVED: &[&str] = &[
    "pause",
    "speed",
    "volume",
    "mute",
    "time-pos",
    "duration",
    "track-list",
    "chapter-list",
    "chapter",
    "ab-loop-a",
    "ab-loop-b",
    "media-title",
    "fullscreen",
    "audio-delay",
    "sub-delay",
    "audio-device",
    "audio-device-list",
    "hwdec-current",
    "paused-for-cache",
    "sub-scale",
    "sub-pos",
    "video-params/w",
    "video-params/h",
    "video-codec",
    "container-fps",
    "frame-drop-count",
    "decoder-frame-drop-count",
    online::YTDL_ANSWER,
];

impl Controller {
    pub fn new(mut mpv: Box<dyn Transport>, library: Library, cache: Cache, settings: Settings, probe: OutputProbe) -> Result<Controller> {
        for p in OBSERVED {
            mpv.observe(p)?;
        }
        mpv.listen("warn")?;
        tell_mpv(&mut *mpv, &settings.player, None)?;
        let now = Instant::now();
        let mut c = Controller {
            mpv,
            library,
            cache,
            settings,
            new_settings: None,
            probe,
            copier: None,
            queue: Queue::default(),
            state: State::default(),
            item: None,
            settled: false,
            voice: None,
            dubbing: making::Dubbing::default(),
            put_away: None,
            own_subtitle: None,
            wanted_sound: None,
            wanted_dub: None,
            original_level: 1.0,
            output: library::Output::default(),
            forgotten: false,
            early: vec![],
            failures: 0,
            asking: None,
            answered: None,
            restart_at: None,
            refused: online::Refused::default(),
            subtitle_place: 100.0,
            covered: 0.0,
            places_sent: vec![],
            enhancing: enhance::Enhancing::default(),
            shaped: sound::Shape::default(),
            delays_sent: std::collections::VecDeque::new(),
            saved: now,
            looked: now,
            seeking: None,
            changed: true,
            sleep_at: None,
            finished: false,
        };
        c.tell_mpv_about_ytdlp()?;
        c.place_subtitles(c.settings.player.subtitle_position, 0.0)?;
        c.enhance_anew();
        c.use_levels();
        c.follow_output()?;
        Ok(c)
    }

    /// Takes changed settings from here while it runs. They are no command on purpose: a remote
    /// control may play films, but not rewrite the settings.
    pub fn follow_settings(&mut self, changes: Receiver<Settings>) {
        self.new_settings = Some(changes);
    }

    /// How pictures get into the clipboard. Without this they cannot be copied.
    pub fn copy_pictures_with(&mut self, copier: Copier) {
        self.copier = Some(copier);
    }

    fn use_settings(&mut self, new: Settings) -> Result<()> {
        let old = std::mem::replace(&mut self.settings, new);
        tell_mpv(&mut *self.mpv, &self.settings.player, Some(&old.player))?;
        if old.player.subtitle_position != self.settings.player.subtitle_position {
            self.place_subtitles(self.settings.player.subtitle_position, self.covered)?;
        }
        if old.player.enhance != self.settings.player.enhance {
            self.enhance_anew();
        }
        if old.dub.offset_ms != self.settings.dub.offset_ms && matches!(self.state.sound, Sound::Dub(_)) {
            self.use_sound(self.state.sound.clone())?; // the clips are laid out anew
        }
        self.use_levels();
        self.shape_sound()?;
        self.changed = true;
        Ok(())
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// How loud the original is let through at this moment, 0.0 to 1.0.
    pub fn original_level(&self) -> f32 {
        self.original_level
    }

    /// Whether everything in the queue has been played.
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Plays this dub, by its number, for the next item that has it.
    pub fn want_dub(&mut self, id: i64) {
        self.wanted_dub = Some(id);
    }

    /// Starts the next item with this sound, whatever was chosen for it before.
    pub fn want_sound(&mut self, sound: Sound) {
        self.wanted_sound = Some(sound);
    }

    /// Brings back the queue of the last time. Says whether there was one.
    pub fn restore(&mut self) -> Result<bool> {
        let Some(s) = self.library.session::<Session>()? else { return Ok(false) };
        if s.queue.current().is_none() {
            return Ok(false);
        }
        (self.queue, self.state.mode) = (s.queue, s.mode);
        self.use_levels();
        if s.output != "auto" {
            self.mpv.set("audio-device", json!(s.output)).ok(); // it may be unplugged
        }
        self.load()?;
        Ok(true)
    }

    /// Lets a key in mpv's own window send a command, or nothing at all.
    pub fn bind(&mut self, key: &str, command: Option<&Command>) -> Result<()> {
        let Some(command) = command else { return self.mpv.command(&["keybind", key, "ignore"]) };
        let message = serde_json::to_string(&serde_json::to_string(command)?)?;
        self.mpv.command(&["keybind", key, &format!("script-message anuvox {message}")])
    }

    /// Runs until the player is closed, or nothing is left to play if `until_end`.
    pub fn run(&mut self, commands: &Receiver<Command>, until_end: bool, mut changed: impl FnMut(&State)) -> Result<()> {
        loop {
            let alive = self.tick();
            // Also before ending, so that the reason for ending is seen.
            if std::mem::take(&mut self.changed) {
                changed(&self.state);
            }
            if !alive || (until_end && self.finished) {
                return self.quit();
            }
            // The dub needs a close look at the clock; everything else does not.
            let pause = if self.voice.is_some() && self.state.status == Status::Playing { 10 } else { 30 };
            let mut next = match commands.recv_timeout(Duration::from_millis(pause)) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return self.quit(),
            };
            while let Some(c) = next {
                next = commands.try_recv().ok();
                let overtaken = matches!((&c, &next), (Command::Seek { rough: true, .. }, Some(Command::Seek { .. })));
                match c {
                    Command::Quit => return self.quit(),
                    _ if overtaken => {} // while dragging, only the newest place counts
                    c => self.apply(c),
                }
            }
        }
    }

    fn quit(&mut self) -> Result<()> {
        let saved = self.save();
        self.voice = None;
        self.mpv.close();
        saved
    }

    fn notice(&mut self, text: impl Into<String>) {
        let text = text.into();
        tracing::info!("{text}");
        if self.settings.show_notices {
            self.mpv.command(&["show-text", &text, "3000"]).ok();
        }
        let n = self.state.notice.as_ref().map_or(0, |n| n.0);
        self.state.notice = Some((n + 1, text));
        self.changed = true;
    }

    /// Carries out a command. A command that does not work is reported, never fatal.
    pub fn apply(&mut self, command: Command) {
        self.changed = true;
        if let Err(e) = self.carry_out(command) {
            self.notice(format!("{e:#}"));
        }
    }

    fn carry_out(&mut self, command: Command) -> Result<()> {
        use Command as C;
        let open = self.item.is_some();
        match command {
            C::Open { items, add } => {
                let found: Vec<String> = items.iter().flat_map(|i| queue::expand(i)).collect();
                if found.is_empty() {
                    bail!("nothing to play in {}", items.join(", "));
                }
                // A wrong name must not end the film that is running.
                let exists = |f: &String| queue::is_address(f) || Path::new(f).exists();
                if open && !found.iter().any(exists) {
                    bail!("there is no file or link '{}'", items.join(", "));
                }
                let idle = self.queue.current().is_none() || self.finished;
                if add && !idle {
                    self.queue.add(found);
                } else {
                    self.queue.replace(found);
                    self.failures = 0;
                    self.load()?;
                }
            }
            C::Play | C::TogglePause if !open && self.queue.current().is_none() => {
                if !self.restore()? {
                    bail!("nothing was open last time");
                }
            }
            C::Play if !open => self.load()?,
            C::Play if self.holds() => {}
            C::Play => self.mpv.set("pause", json!(false))?,
            C::Pause | C::TogglePause if self.pause_while_waiting() => self.save()?,
            C::Pause => self.mpv.set("pause", json!(true))?,
            C::TogglePause if !open => self.load()?,
            C::TogglePause => self.toggle("pause")?,
            C::Close => {
                self.save()?;
                self.queue = Queue::default();
                self.stop()?;
            }
            C::Quit => self.mpv.command(&["quit"])?,
            C::Seek { to, rough } => {
                self.mpv.command(&["seek", &to.max(0.0).to_string(), "absolute", precision(rough)])?;
                self.show_position(to);
            }
            C::Skip { by, rough } => {
                self.mpv.command(&["seek", &by.to_string(), "relative", precision(rough)])?;
                self.show_position(self.state.position + by);
            }
            C::Frame { back } => self.mpv.command(&[if back { "frame-back-step" } else { "frame-step" }])?,
            C::Speed { to } => self.set_speed(to)?,
            C::SpeedBy { by } => {
                let now = self.number("speed")?;
                self.set_speed(now + by)?;
            }
            C::Volume { to } => self.set_volume(to)?,
            C::VolumeBy { by } => {
                let now = self.number("volume")?;
                self.set_volume(now + by)?;
            }
            C::ToggleMute => self.toggle("mute")?,
            C::Booster { to } => self.set_booster(to)?,
            C::ToggleClearSpeech => self.toggle_clear_speech()?,
            C::Audio { track } => {
                self.mpv.set("aid", track_value(track))?;
                self.choose_sound(Sound::Original)?;
            }
            C::NextAudio => self.next_audio()?,
            C::AddAudio { file } => {
                self.add_file(Added { subtitle: false, file }, "select")?;
                self.choose_sound(Sound::Original)?;
            }
            C::Subtitle { track } => {
                self.mpv.set("sid", track_value(track))?;
                // Also when it is on already: from now on it is the user's choice.
                self.item.iter_mut().for_each(|i| i.subtitle = Some(track));
                self.put_away = None;
            }
            C::NextSubtitle => self.mpv.command(&["cycle", "sub"])?,
            C::AddSubtitle { file } => self.add_file(Added { subtitle: true, file }, "select")?,
            C::AudioDelay { to } => self.send_audio_delay(to)?,
            C::SubtitleDelay { to } => self.mpv.set("sub-delay", json!(to))?,
            C::SubtitleSize { to } => self.mpv.set("sub-scale", json!(to.clamp(0.2, 5.0)))?,
            C::SubtitlePosition { to } => self.place_subtitles(to, self.covered)?,
            C::SubtitleRoom { below } => self.place_subtitles(self.subtitle_place, below)?,
            C::Sound { to } => self.choose_sound(to)?,
            C::PrepareDub { to } => self.make_dub(&to, true)?,
            C::MakeSubtitles { to } => self.make_subtitles(&to)?,
            C::DeleteMadeSubtitles => self.delete_made()?,
            C::StopDub => self.stop_dub(),
            C::DubAgain => self.dub_again()?,
            C::DubFrom { subtitles } => self.dub_from(subtitles)?,
            C::UseDub { id } => self.use_version(id)?,
            C::Spoken { language } => self.spoken(&language)?,
            C::Voices { each } => self.voices(each)?,
            C::Quality { to } => self.set_quality(to)?,
            C::DeleteDub { id } => self.delete_version(id)?,
            C::GoOn => self.go_on_without(),
            C::Mode { to } => self.set_mode(to),
            C::NextMode => self.set_mode(match self.state.mode {
                Mode::Dub => Mode::Mixed,
                Mode::Mixed => Mode::Original,
                Mode::Original => Mode::Dub,
            }),
            C::UnderDub { to } => {
                let level = match self.state.mode {
                    Mode::Mixed => &mut self.settings.dub.mixed_level,
                    _ => &mut self.settings.dub.duck_level,
                };
                *level = to.clamp(0.0, 1.0);
                self.use_levels();
            }
            C::Chapter { to } => self.mpv.set("chapter", json!(to))?,
            C::ChapterBy { by } => self.mpv.command(&["add", "chapter", &by.to_string()])?,
            C::MarkPart => self.mark_part()?,
            C::Sleep { to } => self.sleep(to),
            C::Next => {
                if !self.advance(false)? {
                    bail!("this is the last one");
                }
            }
            C::Previous if self.state.position > RESTART_AFTER => self.mpv.command(&["seek", "0", "absolute"])?,
            C::Previous => match self.queue.previous() {
                Some(_) => self.load()?,
                None => self.mpv.command(&["seek", "0", "absolute"])?,
            },
            C::PlayEntry { id } => {
                self.queue.select(id).context("that item is no longer in the queue")?;
                self.load()?;
            }
            C::RemoveEntry { id } => {
                if self.queue.remove(id) {
                    if self.queue.current().is_some() { self.load()? } else { self.stop()? }
                }
            }
            C::MoveEntry { id, to } => self.queue.move_to(id, to),
            C::Shuffle { on } => {
                let seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |t| t.as_nanos() as u64);
                self.queue.shuffle(on, seed);
            }
            C::Repeat { mode } => self.queue.repeat = mode,
            C::Output { name } => self.mpv.set("audio-device", json!(name))?,
            C::OutputDelay { to } => {
                let own = self.state.audio_delay;
                self.output.delay = to;
                self.state.output_delay = to;
                self.send_audio_delay(own)?;
                self.library.save_output(&self.state.heard_on, &self.output)?;
            }
            C::ToggleFullscreen => self.toggle("fullscreen")?,
            C::Screenshot { subtitles } => self.screenshot(subtitles)?,
            C::CopyPicture { subtitles } => self.copy_picture(subtitles)?,
            C::HardwareDecoding { on } => self.mpv.set("hwdec", json!(if on { "auto-safe" } else { "no" }))?,
            C::Compare { on } => self.compare(on),
            C::ClearHistory => {
                if !open {
                    self.queue = Queue::default();
                }
                self.forgotten = true; // or the open film would be written down again at once
                self.library.clear_history()?;
            }
            C::Press { key } => self.mpv.command(&["keypress", &key])?,
        }
        self.show_queue();
        Ok(())
    }

    // Relative changes start from what mpv has right now. The state follows a moment later, and
    // two quick key presses would otherwise count as one.
    fn number(&mut self, property: &str) -> Result<f64> {
        self.mpv.get(property)?.as_f64().with_context(|| format!("mpv has no {property}"))
    }

    fn toggle(&mut self, property: &str) -> Result<()> {
        let on = self.mpv.get(property)?.as_bool().unwrap_or(false);
        self.mpv.set(property, json!(!on))
    }

    fn set_speed(&mut self, to: f64) -> Result<()> {
        // Rounded, so that steps of 0.1 really come back to 1.0.
        self.mpv.set("speed", json!((to.clamp(0.25, 4.0) * 100.0).round() / 100.0))
    }

    fn set_volume(&mut self, to: f64) -> Result<()> {
        if to > 100.5 && self.state.volume >= 99.5 {
            self.notice("Full volume. Louder still: Sound, Sound booster");
        }
        self.mpv.set("volume", json!(to.clamp(0.0, 100.0).round()))
    }

    /// The new place is shown at once, before mpv is there.
    fn show_position(&mut self, to: f64) {
        let end = if self.state.duration > 0.0 { self.state.duration } else { f64::MAX };
        self.state.position = to.clamp(0.0, end);
        self.seeking = Some(Instant::now());
    }

    fn use_levels(&mut self) {
        let levels = (self.settings.dub.duck_level, self.settings.dub.mixed_level);
        if let Some(v) = &mut self.voice {
            v.levels = levels;
        }
        self.state.under_dub = if self.state.mode == Mode::Mixed { levels.1 } else { levels.0 };
    }

    fn set_mode(&mut self, mode: Mode) {
        self.state.mode = mode;
        self.use_levels();
        if self.voice.is_some() {
            self.notice(match mode {
                Mode::Dub => "Dub",
                Mode::Mixed => "Dub with the original",
                Mode::Original => "Original",
            });
        }
    }

    /// Goes through the audio tracks and then the dubs.
    fn next_audio(&mut self) -> Result<()> {
        let tracks: Vec<i64> = self.state.tracks.iter().filter(|t| t.kind == TrackKind::Audio).map(|t| t.id).collect();
        let all = tracks.len() + self.state.dubs.len();
        if all == 0 {
            bail!("this item has no sound");
        }
        let now = match &self.state.sound {
            Sound::Dub(l) => self.state.dubs.iter().position(|d| d == l).map(|i| tracks.len() + i),
            Sound::Original => tracks.iter().position(|id| *id == self.state.selected(TrackKind::Audio)),
        };
        let next = now.map_or(0, |i| (i + 1) % all);
        match tracks.get(next) {
            Some(id) => self.carry_out(Command::Audio { track: *id }),
            None => self.choose_sound(Sound::Dub(self.state.dubs[next - tracks.len()].clone())),
        }
    }

    fn choose_sound(&mut self, to: Sound) -> Result<()> {
        self.use_sound(to.clone())?;
        self.read_or_hear(matches!(to, Sound::Dub(_)))?;
        if let Some(i) = &mut self.item {
            i.sound = Some(match to {
                Sound::Original => "original".into(),
                Sound::Dub(l) => l,
            });
        }
        Ok(())
    }

    /// A dub replaces reading. Subtitles that came by themselves go with it and come back with
    /// the original; those the user has chosen stay.
    fn read_or_hear(&mut self, hear: bool) -> Result<()> {
        let now = self.state.selected(TrackKind::Subtitle);
        let chosen = self.item.as_ref().is_none_or(|i| i.subtitle.is_some());
        let to = if hear && !chosen && now != 0 {
            self.put_away = Some(now);
            0
        } else if let Some(before) = self.put_away.take_if(|_| !hear) {
            before
        } else {
            return Ok(());
        };
        self.own_subtitle = Some(to);
        self.mpv.set("sid", track_value(to))
    }

    /// Adds a file to the open item, and to what is remembered about it.
    fn add_file(&mut self, mut added: Added, flag: &str) -> Result<()> {
        let item = self.item.as_mut().context("nothing is open")?;
        if !queue::is_address(&added.file) {
            added.file = std::path::absolute(&added.file)?.to_string_lossy().into_owned();
        }
        if self.state.status == Status::Loading && flag == "select" {
            self.early.push(added);
            return Ok(());
        }
        let mut command = vec![if added.subtitle { "sub-add" } else { "audio-add" }, &added.file, flag];
        if let Some(l) = anuvox_core::captions::language_of(Path::new(&added.file)).filter(|_| added.subtitle) {
            command.extend(["Made by Anuvox", l.code]);
        }
        self.mpv.command(&command).with_context(|| format!("cannot add {}", added.file))?;
        if !item.added.contains(&added) {
            item.added.push(added);
        }
        Ok(())
    }

    /// Adds the files of last time, then chooses the tracks, which may be among them.
    fn add_files_again(&mut self) -> Result<()> {
        let Some(item) = &self.item else { return Ok(()) };
        let (files, audio, subtitle) = (item.added.clone(), item.audio, item.subtitle);
        for f in &files {
            // Cleared in the settings since: nothing went wrong.
            if anuvox_core::captions::language_of(Path::new(&f.file)).is_some() && !Path::new(&f.file).exists() {
                self.item.iter_mut().for_each(|i| i.added.retain(|a| a != f));
                continue;
            }
            if let Err(e) = self.add_file(f.clone(), "auto") {
                tracing::warn!("{e:#}");
            }
        }
        for (property, id) in [("aid", audio), ("sid", subtitle)] {
            if let Some(id) = id.filter(|_| !files.is_empty()) {
                self.mpv.set(property, track_value(id)).ok(); // not there when its file is lost
            }
        }
        Ok(())
    }

    /// Changes the sound, or nothing at all when the wanted dub is not there.
    fn use_sound(&mut self, to: Sound) -> Result<()> {
        let mut new = None;
        if let Sound::Dub(lang) = &to {
            let key = self.item.as_ref().context("nothing is open")?.key.clone();
            let dubs = self.cache.dubs(&key)?;
            let wanted = self.wanted_dub.take().and_then(|id| dubs.iter().position(|d| d.id == id));
            let chosen = self.chosen_version(&key, lang).and_then(|made_with| dubs.iter().position(|d| d.dub.target == *lang && d.dub.made_with == made_with));
            let at = wanted.or(chosen).or_else(|| dubs.iter().position(|d| d.dub.target == *lang));
            let dub = match at.and_then(|at| dubs.into_iter().nth(at)) {
                Some(d) => {
                    self.cache.touch_dub(d.id).ok();
                    Arc::new(d.dub)
                }
                None if self.can_dub() => Arc::new(Dub {
                    source: String::new(),
                    target: lang.clone(),
                    made_with: String::new(),
                    gain: 1.0,
                    lines: vec![],
                    ready: Some(vec![]),
                    track: 0,
                    subtitles: None,
                    speakers: false,
                }),
                None => bail!("there is no dub in '{lang}' yet"),
            };
            // One with gaps grows while it is heard, if that is possible here.
            let here = self.state.making.as_ref().is_some_and(|m| m.here && !m.captions && m.language == *lang && m.problem.is_none());
            if dub.ready.is_some() && self.can_dub() && !here {
                self.make_dub(lang, false)?;
            }
            self.play_dub(dub.clone());
            self.read_script(Some(dub.clone()));
            let voice = Voice::load(dub, self.state.position, self.cache.clips().into(), &self.settings.dub, self.voice_output(), self.settings.silent);
            {
                let (mut clock, now) = (voice.clock.lock().unwrap_or_else(|e| e.into_inner()), Instant::now());
                clock.set_speed(self.state.speed, now);
                clock.update(self.state.position, now);
                clock.set_paused(self.state.status == Status::Paused, now);
            }
            new = Some(voice);
            if self.state.mode == Mode::Original {
                self.state.mode = Mode::Dub;
                self.use_levels();
            }
        }
        self.voice = new;
        if self.voice.is_none() {
            self.set_original(1.0);
            self.state.dub_ready.clear();
            (self.state.dub_from, self.state.dub_spoken) = (None, None);
            self.nobody_watches();
            // Nobody listens to it any more. One of the whole film goes on.
            if self.state.making.as_ref().is_some_and(|m| m.here && !m.whole) {
                self.stop_dub();
            }
        }
        self.state.sound = to;
        self.mark_heard();
        self.changed = true;
        Ok(())
    }

    /// The output for the dub: the same device mpv uses, without mpv's prefix.
    fn voice_output(&self) -> Option<String> {
        let name = &self.state.output;
        (name != "auto").then(|| name.split_once('/').map_or(name.as_str(), |(_, n)| n).to_string())
    }

    /// Opens the current queue entry, where it was left.
    fn load(&mut self) -> Result<()> {
        self.leave();
        self.settle_booster(true)?;
        (self.finished, self.forgotten) = (false, false);
        let Some(entry) = self.queue.current().cloned() else { return self.stop() };
        let link = queue::is_address(&entry.source);
        let known = if link { Ok(anuvox_core::online::key(&entry.source)) } else { media::identity(Path::new(&entry.source)) };
        let key = match known {
            Ok(k) => k,
            Err(_) => return self.failed("the file is missing or cannot be read"),
        };
        let p = self.settings.player.clone();
        let mut item = if p.remember { self.library.item(&key)? } else { None }.unwrap_or_default();
        (item.key, item.source, item.title) = (key, entry.source.clone(), entry.title.clone());
        let start = self.restart_at.take().or(if p.resume { item.resume_at() } else { None });
        if link {
            let quality = self.quality_of(item.quality.as_deref());
            let formats = self.formats_for(&item.key, quality);
            self.mpv.set("ytdl-format", json!(formats))?;
            self.state.quality = Some(quality);
            self.ask_site(&item.key, &item.source, &item.title);
        } else {
            (self.state.quality, self.state.site) = (None, None);
        }
        item.position = start.unwrap_or(0.0);
        self.mpv.set("start", json!(start.map_or("none".into(), |s| format!("{s:.3}"))))?;
        // With added files the choice is made once they are there: mpv would take the number of a
        // track that is still missing, and then see no change when it is set again.
        let choice = |id: Option<i64>| id.filter(|_| item.added.is_empty()).map_or(json!("auto"), track_value);
        self.mpv.set("aid", choice(item.audio))?;
        self.mpv.set("sid", choice(item.subtitle))?;
        self.send_audio_delay(item.audio_delay)?;
        self.mpv.set("sub-delay", json!(item.subtitle_delay))?;
        if p.remember_speed && item.speed > 0.0 {
            self.mpv.set("speed", json!(item.speed))?;
        }
        self.mpv.set("pause", json!(false))?;
        self.forget_part()?;
        self.enhance_anew();
        let s = &mut self.state;
        (s.status, s.title, s.position, s.duration) = (Status::Loading, entry.title, item.position, 0.0);
        s.key.clone_from(&item.key);
        (s.audio_delay, s.subtitle_delay) = (item.audio_delay, item.subtitle_delay);
        self.item = Some(item);
        self.settled = false;
        self.show_queue();
        self.mpv.command(&["loadfile", &entry.source, "replace"])
    }

    /// Closes the open item, after saving where it was.
    fn leave(&mut self) {
        if let Err(e) = self.save() {
            tracing::warn!("could not save: {e:#}");
        }
        self.item = None;
        self.early.clear();
        self.voice = None;
        self.leave_dub();
        (self.put_away, self.own_subtitle) = (None, None);
        self.set_original(1.0);
        let s = &mut self.state;
        (s.tracks, s.chapters, s.chapter, s.dubs, s.sound) = (vec![], vec![], None, vec![], Sound::Original);
        s.partial_dubs.clear();
        s.part = None;
        (s.speaking, s.picture) = (false, Default::default());
        self.seeking = None;
    }

    fn stop(&mut self) -> Result<()> {
        self.leave();
        (self.state.status, self.state.position, self.state.duration) = (Status::Idle, 0.0, 0.0);
        self.state.title.clear();
        self.state.key.clear();
        self.show_queue();
        self.mpv.command(&["stop"])
    }

    /// Goes to the next item. Returns false when there is none.
    fn advance(&mut self, ended: bool) -> Result<bool> {
        if !self.choose_next(ended) {
            return Ok(false);
        }
        self.load()?;
        Ok(true)
    }

    /// Makes the next item the current one, without opening it: of the queue, or of the folder.
    fn choose_next(&mut self, ended: bool) -> bool {
        if self.queue.next(ended).is_none() {
            let more = self.queue.current().filter(|_| self.settings.player.continue_folder && !self.queue.shuffled()).and_then(|e| queue::next_in_folder(&e.source));
            let Some(next) = more else { return false };
            self.queue.add(vec![next]);
            self.queue.next(false);
        }
        true
    }

    fn failed(&mut self, why: &str) -> Result<()> {
        let at = self.item.as_ref().map_or(0.0, |i| i.position);
        if self.try_other_formats(at, false)? {
            return Ok(());
        }
        let title = self.queue.current().map(|e| e.title.clone()).unwrap_or_default();
        // mpv says little about a film from the internet; the site says why, perhaps later.
        let source = self.queue.current().map(|e| e.source.clone()).unwrap_or_default();
        let site_says = queue::is_address(&source).then(|| self.why_not(&anuvox_core::online::key(&source))).flatten();
        let why = site_says.as_deref().unwrap_or(why);
        self.item = None; // nothing was seen of it, so nothing is saved
        self.failures += 1;
        self.notice(format!("Cannot play {title}: {why}"));
        let more = self.failures < MAX_FAILURES && self.queue.entries().len() > 1 && self.queue.repeat != Repeat::One;
        if !(more && self.queue.next(false).is_some()) {
            self.finished = true;
            return self.stop();
        }
        self.load()
    }

    fn screenshot(&mut self, subtitles: bool) -> Result<()> {
        if self.item.is_none() {
            bail!("nothing is open");
        }
        let folder = self.settings.player.screenshot_folder()?;
        std::fs::create_dir_all(&folder).with_context(|| format!("cannot write to {}", folder.display()))?;
        let t = self.state.position as u64;
        let name: String = self.state.title.chars().map(|c| if c.is_alphanumeric() || " -_.()".contains(c) { c } else { '_' }).take(80).collect();
        let stem = format!("{name} {:02}-{:02}-{:02}", t / 3600, t / 60 % 60, t % 60);
        let kind = self.settings.player.screenshot_format.extension();
        let file = |n: u32| folder.join(if n == 0 { format!("{stem}.{kind}") } else { format!("{stem} ({n}).{kind}") });
        let path: PathBuf = (0..).map(file).find(|p| !p.exists()).context("no free file name")?;
        self.picture_to(&path, subtitles)?;
        self.notice(format!("Saved {}", path.display()));
        Ok(())
    }

    /// A picture of the film, with subtitles where the user has them, not above the controls.
    fn picture_to(&mut self, file: &Path, subtitles: bool) -> Result<()> {
        let covered = self.covered;
        if subtitles {
            self.place_subtitles(self.subtitle_place, 0.0)?;
        }
        let taken = self.mpv.command(&["screenshot-to-file", &file.to_string_lossy(), if subtitles { "subtitles" } else { "video" }]);
        self.place_subtitles(self.subtitle_place, covered)?;
        taken
    }

    /// Puts subtitles where the user wants them, or higher while that is covered.
    fn place_subtitles(&mut self, place: f64, covered: f64) -> Result<()> {
        (self.subtitle_place, self.covered) = (place.clamp(0.0, 150.0), covered.clamp(0.0, 100.0));
        self.state.subtitle_position = self.subtitle_place;
        let shown = self.shown_place();
        if self.places_sent.last() != Some(&shown) {
            self.mpv.set("sub-pos", json!(shown))?;
            self.places_sent.push(shown);
        }
        Ok(())
    }

    fn shown_place(&self) -> f64 {
        // Whole numbers come back from mpv as they were sent.
        let free = if self.covered > 0.0 { 100.0 - self.covered } else { 150.0 };
        self.subtitle_place.min(free).round()
    }

    /// mpv says where subtitles are: what it was told, or moved by one of its own keys.
    fn subtitles_placed(&mut self, at: f64) -> Result<()> {
        let shown = self.shown_place();
        if at == shown {
            self.places_sent = vec![shown];
        } else if !self.places_sent.contains(&at) {
            self.places_sent = vec![at];
            self.place_subtitles(self.subtitle_place + at - shown, self.covered)?;
        }
        Ok(())
    }

    fn copy_picture(&mut self, subtitles: bool) -> Result<()> {
        if self.item.is_none() {
            bail!("nothing is open");
        }
        if self.copier.is_none() {
            bail!("pictures can only be copied in Anuvox's own window");
        }
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("picture.png");
        self.picture_to(&file, subtitles)?;
        let picture = std::fs::read(&file)?;
        self.copier.iter_mut().for_each(|c| c(picture.clone()));
        self.notice("Picture copied");
        Ok(())
    }

    fn show_queue(&mut self) {
        let s = &mut self.state;
        s.queue = self.queue.entries().to_vec();
        s.current = self.queue.current().map(|e| e.id);
        (s.shuffle, s.repeat) = (self.queue.shuffled(), self.queue.repeat);
        self.changed = true;
    }

    /// Writes down where everything is.
    fn save(&mut self) -> Result<()> {
        self.saved = Instant::now();
        if !self.settings.player.remember || self.forgotten {
            return Ok(());
        }
        if let Some(i) = self.item.as_mut().filter(|_| self.settled) {
            (i.position, i.duration, i.speed) = (self.state.position, self.state.duration, self.state.speed);
            // Added subtitles are counted as they will be when the film is opened again: those
            // that grew while they were made have been taken out and in.
            let mut kept = i.clone();
            let of_added = |t: &&Track| t.kind == TrackKind::Subtitle && t.file.as_ref().is_some_and(|f| i.added.iter().any(|a| a.subtitle && a.file == *f));
            if let Some(t) = self.state.tracks.iter().filter(of_added).find(|t| Some(t.id) == i.subtitle) {
                let own = self.state.tracks.iter().filter(|t| t.kind == TrackKind::Subtitle && !of_added(t)).map(|t| t.id).max().unwrap_or(0);
                let place = i.added.iter().filter(|a| a.subtitle).position(|a| Some(&a.file) == t.file.as_ref()).unwrap_or(0);
                kept.subtitle = Some(own + 1 + place as i64);
            }
            self.library.save_item(&kept)?;
        }
        if self.queue.current().is_some() {
            self.library.save_session(&Session { queue: self.queue.clone(), mode: self.state.mode, output: self.state.output.clone() })?;
        }
        Ok(())
    }

    /// Follows the sound to another output, with that output's own volume and delay.
    fn follow_output(&mut self) -> Result<()> {
        self.looked = Instant::now();
        let name = if self.state.output == "auto" { (self.probe)().unwrap_or_else(|| "system".into()) } else { self.state.output.clone() };
        if name == self.state.heard_on {
            return Ok(());
        }
        self.output = self.library.output(&name)?;
        self.state.heard_on = name;
        self.state.output_delay = self.output.delay;
        self.mpv.set("volume", json!(self.output.volume.min(100.0)))?;
        self.state.volume = self.output.volume;
        // Also sets the delay, which the filters change.
        self.shape_sound()?;
        self.changed = true;
        Ok(())
    }

    fn set_original(&mut self, level: f32) {
        let same = (level - self.original_level).abs() < 0.02 && (level < 1.0 || self.original_level >= 1.0);
        if !same && self.mpv.set("volume-gain", json!(20.0 * f64::from(level.max(1e-3)).log10())).is_ok() {
            self.original_level = level;
        }
    }

    /// Takes in what happened since the last time. Returns false when mpv is gone.
    pub fn tick(&mut self) -> bool {
        while let Some(event) = self.mpv.next_event() {
            if event == Event::Closed {
                return false;
            }
            if let Err(e) = self.handle(event) {
                self.notice(format!("{e:#}"));
            }
        }
        if let Some(new) = self.new_settings.as_ref().and_then(|r| r.try_iter().last())
            && let Err(e) = self.use_settings(new)
        {
            self.notice(format!("{e:#}"));
        }
        self.follow_dub();
        self.follow_making();
        self.follow_site();
        self.follow_sleep();
        self.follow_enhancing();
        if let Err(e) = self.settle_booster(false) {
            tracing::warn!("sound booster: {e:#}");
        }
        let speaking = self.voice.as_ref().is_some_and(|v| v.speaking) && self.state.status == Status::Playing;
        if speaking != self.state.speaking {
            (self.state.speaking, self.changed) = (speaking, true);
        }
        let due = if self.looked.elapsed() >= LOOK_AT_OUTPUT_EVERY { self.follow_output() } else { Ok(()) };
        let saved = if self.saved.elapsed() >= SAVE_EVERY { self.save() } else { Ok(()) };
        for e in [due, saved].into_iter().filter_map(Result::err) {
            tracing::warn!("{e:#}");
        }
        true
    }

    fn follow_dub(&mut self) {
        let (mode, volume, muted) = (self.state.mode, self.state.volume, self.state.muted);
        let boost = sound::booster_gain(self.output.booster);
        let Some(voice) = &mut self.voice else { return };
        voice.boost = boost;
        if self.state.status == Status::Playing && voice.needs_clock(mode) {
            // The sound position, not the picture's: the dub must match what is heard.
            if let Some(at) = self.mpv.get("audio-pts").ok().and_then(|v| v.as_f64()) {
                voice.clock.lock().unwrap_or_else(|e| e.into_inner()).update(at, Instant::now());
            }
        }
        match voice.tick(mode, volume, muted) {
            Ok(level) => self.set_original(level),
            Err(e) => {
                self.voice = None;
                self.state.sound = Sound::Original;
                self.set_original(1.0);
                self.notice(format!("The dub cannot be played: {e:#}"));
            }
        }
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Property(name, value) => self.property(&name, &value)?,
            Event::Loaded => {
                self.meet_dub();
                let stored = self.list_dubs()?;
                let Some(item) = &self.item else { return Ok(()) };
                let dubs = self.state.dubs.clone();
                let wanted = self.wanted_dub.and_then(|id| stored.iter().find(|d| d.id == id)).map(|d| d.dub.target.clone());
                let wanted = wanted.map(Sound::Dub).or(self.wanted_sound.take());
                let whole: Vec<String> = stored.iter().filter(|d| d.dub.ready.is_none()).map(|d| d.dub.target.clone()).collect();
                let sound = wanted.unwrap_or_else(|| first_sound(item.sound.as_deref(), &dubs, &whole, &self.settings.player.dub_language));
                self.read_script(stored.into_iter().next().map(|d| Arc::new(d.dub)));
                self.add_files_again()?;
                self.list_made();
                // A dub replaces reading: subtitles appear only when the user asks for them.
                if matches!(sound, Sound::Dub(_)) && self.item.as_ref().is_some_and(|i| i.subtitle.is_none()) {
                    self.mpv.set("sid", json!("no"))?;
                }
                self.use_sound(sound)?;
                for f in std::mem::take(&mut self.early) {
                    let sound = !f.subtitle;
                    self.state.status = Status::Paused; // open now, so this time it is really added
                    let added = self.add_file(f, "select");
                    self.state.status = Status::Loading;
                    added?;
                    if sound {
                        self.choose_sound(Sound::Original)?;
                    }
                }
            }
            Event::Running => {
                self.seeking = None;
                if let Some(at) = self.mpv.get("time-pos")?.as_f64().filter(|_| self.item.is_some()) {
                    self.state.position = at;
                }
                self.failures = 0;
                if !self.settled {
                    // What mpv has chosen so far is no choice of the user, also when the news of
                    // it comes later.
                    let tracks = self.mpv.get("track-list")?;
                    self.property("track-list", &tracks)?;
                    self.settled = true;
                    self.library_note()?;
                }
                if self.state.status == Status::Loading {
                    self.state.status = if self.mpv.get("pause")?.as_bool() == Some(true) { Status::Paused } else { Status::Playing };
                }
            }
            Event::Seeking => {
                self.dubbing.moved = self.settled;
                self.seeking.get_or_insert_with(Instant::now);
                if let Some(v) = &self.voice {
                    v.clock.lock().unwrap_or_else(|e| e.into_inner()).invalidate();
                }
            }
            Event::Ended { reason: End::Finished, .. } => {
                self.state.position = self.state.duration;
                if self.state.sleep == Sleep::End {
                    return self.sleep_at_the_end();
                }
                if !self.advance(true)? {
                    self.finished = true;
                    self.stop()?;
                }
            }
            Event::Ended { reason: End::Failed, error } => self.failed(&error.unwrap_or_else(|| "unknown reason".into()))?,
            Event::Message(args) if args.first().is_some_and(|a| a == "anuvox") => {
                let command = serde_json::from_str(args.get(1).map_or("", String::as_str)).context("a key sends an unknown command")?;
                self.apply(command);
            }
            Event::Log(_, text) => self.heard_from_mpv(&text)?,
            Event::Ended { .. } | Event::Message(_) | Event::Closed => {}
        }
        self.changed = true;
        Ok(())
    }

    /// Tells the user when an item goes on somewhere in the middle.
    fn library_note(&mut self) -> Result<()> {
        let at = self.item.as_ref().map_or(0.0, |i| i.position) as u64;
        if at > 0 {
            self.notice(format!("Continuing at {}:{:02}", at / 60, at % 60));
        }
        Ok(())
    }

    fn property(&mut self, name: &str, v: &Value) -> Result<()> {
        if name == online::YTDL_ANSWER {
            self.saw_ytdl_answer(v);
            return Ok(());
        }
        let own_delay = if name == "audio-delay" { v.as_f64().map(|x| self.own_delay(x)) } else { None };
        let s = &mut self.state;
        let number = v.as_f64();
        let now = Instant::now();
        // Values that arrive while nothing is open describe nothing.
        let open = self.item.is_some();
        match (name, number) {
            // A seek that never arrives, as in some streams, must not freeze the display.
            ("time-pos", Some(_)) if self.seeking.is_some_and(|since| since.elapsed() < Duration::from_secs(3)) => {}
            ("time-pos", Some(t)) if open => {
                s.position = t;
                if let Some(voice) = self.voice.as_ref().filter(|_| s.status == Status::Paused) {
                    voice.clock.lock().unwrap_or_else(|e| e.into_inner()).update(t, now);
                }
            }
            ("duration", Some(d)) if open => s.duration = d,
            ("speed", Some(x)) => {
                s.speed = x;
                if let Some(voice) = &self.voice {
                    voice.clock.lock().unwrap_or_else(|e| e.into_inner()).set_speed(x, now);
                    if (x - 1.0).abs() > 1e-3 {
                        self.notice("The dub is silent until the speed is 1.0x again");
                    }
                }
            }
            ("volume", Some(x)) => {
                s.volume = x;
                if (x - self.output.volume).abs() > 0.01 {
                    self.output.volume = x;
                    self.library.save_output(&self.state.heard_on, &self.output)?;
                }
            }
            ("audio-delay", Some(x)) => {
                s.audio_delay = own_delay.unwrap_or(x);
                if let Some(i) = self.item.as_mut().filter(|_| self.settled) {
                    i.audio_delay = s.audio_delay;
                }
            }
            ("sub-delay", Some(x)) => {
                s.subtitle_delay = x;
                if let Some(i) = self.item.as_mut().filter(|_| self.settled) {
                    i.subtitle_delay = x;
                }
            }
            ("sub-scale", Some(x)) => s.subtitle_size = x,
            ("sub-pos", Some(x)) => self.subtitles_placed(x)?,
            ("video-params/w", n) => s.picture.width = n.unwrap_or(0.0) as i64,
            ("video-params/h", n) => s.picture.height = n.unwrap_or(0.0) as i64,
            ("container-fps", n) => s.picture.fps = n.unwrap_or(0.0),
            ("video-codec", _) => s.picture.codec = v.as_str().unwrap_or_default().into(),
            ("frame-drop-count", Some(n)) => s.picture.lost = n as i64,
            ("decoder-frame-drop-count", Some(n)) => s.picture.lost_by_decoder = n as i64,
            ("ab-loop-a" | "ab-loop-b", _) if open => self.saw_part(),
            ("chapter", n) => s.chapter = n.filter(|n| *n >= 0.0).map(|n| n as usize),
            ("pause", _) => {
                let paused = v.as_bool().unwrap_or(false);
                // Standing still for the dub is no pause of the user. Afterwards the news of it
                // may still be on its way, when the film already runs again.
                let ours = self.holds() || paused && self.mpv.get("pause").is_ok_and(|now| now == false);
                let s = &mut self.state;
                if ours {
                    if let Some(voice) = &self.voice {
                        voice.clock.lock().unwrap_or_else(|e| e.into_inner()).set_paused(paused, now);
                    }
                    return Ok(());
                }
                if matches!(s.status, Status::Playing | Status::Paused) {
                    s.status = if paused { Status::Paused } else { Status::Playing };
                }
                if let Some(voice) = &self.voice {
                    voice.clock.lock().unwrap_or_else(|e| e.into_inner()).set_paused(paused, now);
                }
                if paused {
                    self.save()?;
                }
            }
            ("mute", _) => s.muted = v.as_bool().unwrap_or(false),
            ("fullscreen", _) => s.fullscreen = v.as_bool().unwrap_or(false),
            ("paused-for-cache", _) => s.buffering = v.as_bool().unwrap_or(false),
            ("hwdec-current", _) => s.hardware_decoder = v.as_str().filter(|d| *d != "no").unwrap_or_default().into(),
            ("media-title", _) => {
                // For addresses the title comes from the site. File names are fine as they are.
                if let Some((i, title)) = self.item.as_mut().filter(|i| queue::is_address(&i.source)).zip(v.as_str()) {
                    (i.title, s.title) = (title.into(), title.into());
                }
            }
            ("chapter-list", _) => {
                let chapter = |(n, c): (usize, &Value)| Chapter {
                    title: c["title"].as_str().map_or_else(|| format!("Chapter {}", n + 1), Into::into),
                    start: c["time"].as_f64().unwrap_or(0.0),
                };
                s.chapters = v.as_array().into_iter().flatten().enumerate().map(chapter).collect();
            }
            ("track-list", _) => {
                let before = (s.selected(TrackKind::Audio), s.selected(TrackKind::Subtitle));
                s.tracks = v.as_array().into_iter().flatten().filter_map(track).collect();
                let after = (s.selected(TrackKind::Audio), s.selected(TrackKind::Subtitle));
                if let Some(i) = self.item.as_mut().filter(|_| self.settled && !self.state.tracks.is_empty()) {
                    if before.0 != after.0 {
                        i.audio = Some(after.0);
                    }
                    // What the player does by itself is no choice of the user.
                    if before.1 != after.1 && self.own_subtitle.take() != Some(after.1) {
                        i.subtitle = Some(after.1);
                    }
                }
            }
            ("audio-device", _) => {
                let name = v.as_str().unwrap_or("auto");
                if name != s.output {
                    s.output = name.into();
                    let device = self.voice_output();
                    if let Some(voice) = &mut self.voice {
                        voice.use_device(device);
                    }
                    self.follow_output()?;
                }
            }
            ("audio-device-list", _) => {
                let output = |d: &Value| Some(Output { name: d["name"].as_str()?.into(), description: d["description"].as_str()?.into() });
                s.outputs = v.as_array().into_iter().flatten().filter_map(output).collect();
            }
            _ => {}
        }
        Ok(())
    }
}

/// Tells mpv the settings that are its own business: all of them, or those that differ from `old`.
fn tell_mpv(mpv: &mut dyn Transport, new: &PlayerConfig, old: Option<&PlayerConfig>) -> Result<()> {
    let values = |p: &PlayerConfig| {
        [
            ("alang", json!(p.audio_languages.join(","))),
            ("slang", json!(p.subtitle_languages.join(","))),
            ("hwdec", json!(if p.hardware_decoding { "auto-safe" } else { "no" })),
            ("sub-scale", json!(p.subtitle_size.clamp(0.2, 5.0))),
            ("sub-border-style", json!(if p.subtitle_box { "background-box" } else { "outline-and-shadow" })),
            ("sub-back-color", json!(if p.subtitle_box { "#B0000000" } else { "#00000000" })),
        ]
    };
    let known = old.map(values);
    for (i, (property, value)) in values(new).into_iter().enumerate() {
        if known.as_ref().is_none_or(|k| k[i].1 != value) {
            mpv.set(property, value)?;
        }
    }
    // How things look. An mpv that does not know one of these plays the film all the same.
    let looks = |p: &PlayerConfig| {
        let range = |x: f64| json!(x.clamp(-100.0, 100.0));
        [
            ("brightness", range(p.brightness)),
            ("contrast", range(p.contrast)),
            ("saturation", range(p.saturation)),
            ("gamma", range(p.gamma)),
            ("panscan", json!(if p.fill { 1.0 } else { 0.0 })),
            ("deinterlace", json!(if p.deinterlace { "auto" } else { "no" })),
            ("sub-color", json!(p.subtitle_color)),
            ("sub-font", json!(p.subtitle_font)),
            ("sub-outline-size", json!(1.65 * p.subtitle_outline.clamp(0.0, 5.0))),
            ("sub-bold", json!(p.subtitle_bold)),
            ("sub-ass-override", json!(if p.subtitle_own_look { "force" } else { "scale" })),
        ]
    };
    // At first only what the user has changed: the rest is as mpv, or an option for it, has it.
    let known = looks(old.unwrap_or(&PlayerConfig::default()));
    for ((property, value), (_, before)) in looks(new).into_iter().zip(known) {
        if value != before
            && let Err(e) = mpv.set(property, value)
        {
            tracing::warn!("{property}: {e:#}");
        }
    }
    let quality = new.online_quality;
    if old.map_or(quality != Quality::default(), |o| o.online_quality != quality)
        && let Err(e) = mpv.set("ytdl-format", json!(quality.formats()))
    {
        tracing::warn!("online quality: {e:#}"); // mpv can be built without support for sites
    }
    Ok(())
}

fn precision(rough: bool) -> &'static str {
    if rough { "keyframes" } else { "exact" }
}

/// mpv names "no track" with a word.
fn track_value(id: i64) -> Value {
    if id == 0 { json!("no") } else { json!(id) }
}

fn track(t: &Value) -> Option<Track> {
    let kind = match t["type"].as_str()? {
        "video" => TrackKind::Video,
        "audio" => TrackKind::Audio,
        "sub" => TrackKind::Subtitle,
        _ => return None,
    };
    let text = |k: &str| t[k].as_str().map(Into::into);
    Some(Track {
        kind,
        id: t["id"].as_i64()?,
        title: text("title"),
        language: text("lang"),
        codec: text("codec"),
        channels: text("demux-channels"),
        external: t["external"].as_bool().unwrap_or(false),
        file: text("external-filename"),
        selected: t["selected"].as_bool().unwrap_or(false),
    })
}

/// Which sound an item starts with. Making a dub counts as wanting to hear it, unless the
/// user has since switched back to the original. One with gaps only starts when it was heard
/// before.
fn first_sound(remembered: Option<&str>, dubs: &[String], whole: &[String], preferred: &str) -> Sound {
    let has = |all: &[String], l: &str| all.iter().any(|d| d == l);
    match remembered {
        Some("original") => Sound::Original,
        Some(l) if has(dubs, l) => Sound::Dub(l.into()),
        _ if has(whole, preferred) => Sound::Dub(preferred.into()),
        _ => whole.first().cloned().map_or(Sound::Original, Sound::Dub),
    }
}

#[cfg(all(test, feature = "libmpv"))]
mod looks {
    use super::*;
    use crate::control::Command as C;
    use anuvox_core::config::Enhance;

    #[test]
    fn mpv_takes_every_look_and_gives_it_back() {
        let _alone = crate::output::CONNECTIONS.lock().unwrap_or_else(|e| e.into_inner());
        let (mut mpv, _) = crate::inside::MpvInside::start_with(&[("vo", "null"), ("ao", "null")], &[]).unwrap();
        let usual = PlayerConfig::default();
        let changed = PlayerConfig {
            brightness: 30.0,
            contrast: -10.0,
            saturation: -100.0,
            gamma: 5.0,
            fill: true,
            deinterlace: true,
            subtitle_color: "#FFE45C".into(),
            subtitle_font: "serif".into(),
            subtitle_outline: 2.0,
            subtitle_bold: true,
            subtitle_own_look: true,
            ..usual.clone()
        };
        let names = ["brightness", "contrast", "saturation", "gamma", "panscan", "deinterlace", "sub-color", "sub-font", "sub-outline-size", "sub-bold", "sub-ass-override"];
        let mut now = || names.map(|n| mpv.get(n).unwrap());
        let before = now();
        tell_mpv(&mut mpv, &usual, None).unwrap();
        assert_eq!(names.map(|n| mpv.get(n).unwrap()), before, "nothing chosen, nothing changed");
        tell_mpv(&mut mpv, &changed, Some(&usual)).unwrap();
        let after = names.map(|n| mpv.get(n).unwrap());
        for ((name, a), b) in names.iter().zip(&before).zip(&after) {
            assert_ne!(a, b, "{name} did not change");
        }
        assert_eq!((after[0].as_f64(), after[5].as_str(), after[10].as_str()), (Some(30.0), Some("auto"), Some("force")));
        tell_mpv(&mut mpv, &usual, Some(&changed)).unwrap();
        assert_eq!(names.map(|n| mpv.get(n).unwrap()), before, "and all the way back");
    }

    /// Enhancing leaves mpv exactly as the user has set it, also their own shaders.
    #[test]
    fn enhancing_goes_and_leaves_the_users_own_options() {
        let _alone = crate::output::CONNECTIONS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        let own = [("deband-grain", "7"), ("scale", "spline36"), ("glsl-shaders", "/own.glsl")].map(|(k, v)| (k.to_string(), v.to_string()));
        let (mpv, refused) = crate::inside::MpvInside::start_with(&[("vo", "null"), ("ao", "null")], &own).unwrap();
        assert!(refused.is_empty(), "{refused:?}");
        let settings = Settings { player: Default::default(), dub: Default::default(), show_notices: false, silent: true, ytdlp: Default::default() };
        let (library, cache) = (Library::open(&at("a.db")).unwrap(), Cache::open(&at("a.db"), &at("clips")).unwrap());
        let mut c = Controller::new(Box::new(mpv), library, cache, settings.clone(), Box::new(|| None)).unwrap();
        let now = |c: &mut Controller| ["scale", "scale-antiring", "deband", "deband-iterations", "deband-grain", "glsl-shaders"].map(|n| c.mpv.get(n).unwrap());
        let shaders = |c: &mut Controller| c.mpv.get("glsl-shaders").unwrap().as_array().unwrap().len();
        let choose = |c: &mut Controller, enhance| {
            let mut s = settings.clone();
            s.player.enhance = enhance;
            c.use_settings(s).unwrap();
        };
        let before = now(&mut c);
        assert_eq!((before[0].as_str(), shaders(&mut c)), (Some("spline36"), 1));
        choose(&mut c, Enhance::Light);
        assert_eq!((now(&mut c)[0].as_str(), now(&mut c)[2].as_bool(), shaders(&mut c)), (Some("ewa_lanczossharp"), Some(true), 1));
        choose(&mut c, Enhance::Strong);
        let strong = now(&mut c);
        assert_eq!((shaders(&mut c), c.state.enhance), (3, Enhance::Strong));
        for (on, there, level) in [(true, &before, Enhance::Off), (true, &before, Enhance::Off), (false, &strong, Enhance::Strong)] {
            c.apply(C::Compare { on });
            assert_eq!((&now(&mut c), c.state.enhance), (there, level));
        }
        choose(&mut c, Enhance::Light);
        assert_eq!(shaders(&mut c), 1);
        choose(&mut c, Enhance::Off);
        assert_eq!(now(&mut c), before);
    }

    #[test]
    fn subtitles_make_room_and_come_back() {
        let _alone = crate::output::CONNECTIONS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        let film = at("film.mkv");
        let make = ["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=gray:s=320x180:r=5:d=20", "-c:v", "mpeg4"];
        assert!(std::process::Command::new("ffmpeg").args(make).arg(&film).status().unwrap().success());
        std::fs::write(at("words.srt"), "1\n00:00:00,000 --> 00:00:19,000\nHello there\n").unwrap();
        let (mpv, _) = crate::inside::MpvInside::start_with(&[("vo", "null"), ("ao", "null")], &[]).unwrap();
        let player = PlayerConfig { screenshots: at("shots"), remember: false, ..Default::default() };
        let settings = Settings { player, dub: Default::default(), show_notices: false, silent: true, ytdlp: Default::default() };
        let (library, cache) = (Library::open(&at("a.db")).unwrap(), Cache::open(&at("a.db"), &at("clips")).unwrap());
        let mut c = Controller::new(Box::new(mpv), library, cache, settings, Box::new(|| None)).unwrap();
        let settle = |c: &mut Controller, until: &dyn Fn(&mut Controller) -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !until(c) {
                assert!(Instant::now() < end && c.tick());
                std::thread::sleep(Duration::from_millis(10));
            }
            (0..20).for_each(|_| assert!(c.tick()));
        };
        let shown = |c: &mut Controller| c.mpv.get("sub-pos").unwrap().as_f64().unwrap();
        c.apply(C::Open { items: vec![film.to_str().unwrap().into()], add: false });
        settle(&mut c, &|c| c.state.status == Status::Playing);
        c.apply(C::Pause);
        c.apply(C::AddSubtitle { file: at("words.srt").to_str().unwrap().into() });
        settle(&mut c, &|c| c.state.selected(TrackKind::Subtitle) > 0);

        // Up and back, however quickly; what the user has chosen is told all the while.
        for below in [17.4, 0.0, 17.4, 0.0, 17.4] {
            c.apply(C::SubtitleRoom { below });
        }
        settle(&mut c, &|c| c.places_sent.len() == 1);
        assert_eq!((shown(&mut c), c.state.subtitle_position), (83.0, 100.0));

        // A saved picture has them in their own place.
        let picture = |c: &mut Controller, name: &str, subtitles| {
            c.picture_to(&at(name), subtitles).unwrap();
            std::fs::read(at(name)).unwrap()
        };
        let lifted = picture(&mut c, "1.png", true);
        assert_eq!(shown(&mut c), 83.0, "up again after the picture");
        c.apply(C::SubtitleRoom { below: 0.0 });
        assert_eq!(shown(&mut c), 100.0);
        assert!(lifted == picture(&mut c, "2.png", true) && lifted != picture(&mut c, "3.png", false));

        // mpv's own keys move them for good, also while they are up.
        c.mpv.set("sub-pos", json!(98.0)).unwrap();
        settle(&mut c, &|c| c.state.subtitle_position == 98.0);
        c.apply(C::SubtitleRoom { below: 20.0 });
        settle(&mut c, &|c| c.places_sent == [80.0]);
        c.mpv.set("sub-pos", json!(79.0)).unwrap();
        settle(&mut c, &|c| c.state.subtitle_position == 97.0);
        assert_eq!(shown(&mut c), 80.0);
        c.apply(C::SubtitlePosition { to: 50.0 });
        assert_eq!(shown(&mut c), 50.0, "high enough already");
        c.apply(C::SubtitleRoom { below: 0.0 });
        assert_eq!(shown(&mut c), 50.0);
    }
}
