//! The control interface (FR-FUT-004): everything the player can do, and everything there is
//! to know about it, as plain data. The window, shortcuts, command line and whatever comes
//! later all use exactly this, so a new way to control Anuvox never needs changes inside it.
//!
//! As JSON a command looks like `{"do": "skip", "by": -10}`.

use anuvox_core::pieces::Step;
use serde::{Deserialize, Serialize};

/// Raised when a command or state field changes meaning. Adding new ones does not count.
pub const VERSION: u32 = 2; // 2: the volume stops at 100 %; louder is Command::Booster

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// Files, folders or addresses. Replaces the queue, or extends it.
    Open {
        items: Vec<String>,
        #[serde(default)]
        add: bool,
    },
    /// With nothing open, goes on with the queue of the last time.
    Play,
    Pause,
    TogglePause,
    /// Closes what is open and empties the queue. `Play` brings it back.
    Close,
    /// Saves everything and ends the player.
    Quit,
    /// Seconds from the start. `rough` goes to the nearest key picture, which is instant also
    /// in 4K: for dragging, followed by an exact one when the mouse is released.
    Seek {
        to: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        rough: bool,
    },
    Skip {
        by: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        rough: bool,
    },
    /// One picture forward, or back.
    Frame {
        #[serde(default)]
        back: bool,
    },
    Speed {
        to: f64,
    },
    SpeedBy {
        by: f64,
    },
    /// Percent, up to 100. Louder is the booster's.
    Volume {
        to: f64,
    },
    VolumeBy {
        by: f64,
    },
    ToggleMute,
    /// Louder than full volume, for a quiet film: percent from 100 (as it is) to 400. Kept for
    /// the sound output, as its volume is.
    Booster {
        to: f64,
    },
    /// Voices lifted over music and effects, bass calmed. Kept for the sound output.
    ToggleClearSpeech,
    /// Track number as in the state; 0 switches off.
    Audio {
        track: i64,
    },
    NextAudio,
    AddAudio {
        file: String,
    },
    Subtitle {
        track: i64,
    },
    NextSubtitle,
    AddSubtitle {
        file: String,
    },
    /// Seconds, for this item only.
    AudioDelay {
        to: f64,
    },
    SubtitleDelay {
        to: f64,
    },
    /// 1.0 is normal.
    SubtitleSize {
        to: f64,
    },
    /// Percent of the height; 100 is the bottom.
    /// Percent of the picture's height, from the bottom, that something covers. Subtitles that
    /// would be there move up until it is 0 again. The window says so itself for its controls.
    SubtitleRoom {
        below: f64,
    },
    SubtitlePosition {
        to: f64,
    },
    /// Which sound: the original, or the dub in a language.
    Sound {
        to: Sound,
    },
    /// Makes a dub of the whole open film, without listening to it now. `Sound` with a
    /// language that has no dub yet makes one too, but only as far as the film is watched.
    PrepareDub {
        to: String,
    },
    /// Makes subtitles for the open film by listening to it, in a language Anuvox dubs into, and
    /// shows them as they come. Those that are there already are only shown (FR-ASR-009).
    MakeSubtitles {
        to: String,
    },
    /// Deletes the subtitles Anuvox has made for the open film.
    DeleteMadeSubtitles,
    /// Stops making a dub or subtitles. What is finished stays.
    StopDub,
    /// A dub that stopped with a problem is tried again at once, for example after a key was
    /// entered, which changes nothing the studio watches. Nothing else is done.
    DubAgain,
    /// Makes the dub of the open film from its own subtitles, or from listening to it, instead
    /// of the way it is made now. Counts for this film.
    DubFrom {
        subtitles: bool,
    },
    /// The open film speaks this language, by its code: the dub is made by listening in it
    /// (FR-ASR-002). It counts for the film from then on. An empty code: found by listening.
    Spoken {
        language: String,
    },
    /// The quality of the open film from the internet (FR-PLAY-024). It plays on from where it
    /// is, and the choice is kept for that film.
    Quality {
        to: anuvox_core::config::Quality,
    },
    /// A new version of the dub that is heard: with a voice for each speaker, or with one
    /// voice for everybody. The version that is heard now stays.
    Voices {
        each: bool,
    },
    /// Plays this version of a dub, by its number in `versions` (FR-DUB-014).
    UseDub {
        id: i64,
    },
    /// Deletes a version of a dub that is neither heard nor being made. Its sound stays where
    /// another version speaks the same words.
    DeleteDub {
        id: i64,
    },
    /// Does not wait for the dub in this film: where it is not ready, the original is heard.
    GoOn,
    /// How the original is heard under the dub.
    Mode {
        to: Mode,
    },
    NextMode,
    /// How much of the original stays audible while a dubbed line speaks, 0.0 to 1.0, in the
    /// present mode.
    UnderDub {
        to: f32,
    },
    Chapter {
        to: usize,
    },
    ChapterBy {
        by: i64,
    },
    /// Marks the start of a part to repeat, then its end, then lets it go (FR-PLAY-027).
    MarkPart,
    /// Pauses by itself later (FR-PLAY-034).
    Sleep {
        to: Sleep,
    },
    Next,
    Previous,
    /// Queue entries are named by their id, which stays the same when they move.
    PlayEntry {
        id: u64,
    },
    RemoveEntry {
        id: u64,
    },
    MoveEntry {
        id: u64,
        to: usize,
    },
    Shuffle {
        on: bool,
    },
    Repeat {
        mode: Repeat,
    },
    /// An output from the state; "auto" follows the system.
    Output {
        name: String,
    },
    /// Sound later or earlier than the picture on this output, in seconds. Remembered for it.
    OutputDelay {
        to: f64,
    },
    ToggleFullscreen,
    Screenshot {
        #[serde(default)]
        subtitles: bool,
    },
    /// Puts the picture into the clipboard, where the program around the player has one.
    CopyPicture {
        #[serde(default)]
        subtitles: bool,
    },
    HardwareDecoding {
        on: bool,
    },
    /// Shows the picture without enhancing for as long as this is on, to compare.
    Compare {
        on: bool,
    },
    ClearHistory,
    /// As if this key had been pressed, for remotes that only know keys.
    Press {
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    Original,
    Dub(String),
}

/// FR-PLAY-003. In every mode the original is at full level between dubbed lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The original almost disappears while a dubbed line speaks.
    #[default]
    Dub,
    /// The actors stay clearly audible under the dub.
    Mixed,
    /// Only the original; the dub stays ready.
    Original,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Off,
    One,
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sleep {
    #[default]
    Off,
    /// In so many seconds. In the state: what is left, in whole minutes.
    In(f64),
    /// When the open film ends; the next one waits.
    End,
}

/// A part of the film that is repeated, in seconds. Without an end yet, it only is marked.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub from: f64,
    pub to: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Nothing is open.
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub kind: TrackKind,
    pub id: i64,
    pub title: Option<String>,
    pub language: Option<String>,
    pub codec: Option<String>,
    /// For example "5.1".
    pub channels: Option<String>,
    pub external: bool,
    /// Where it comes from, when it is no part of the film's own file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub selected: bool,
}

/// What a site says of a film.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Site {
    /// Heights of the pictures it offers, from small to large.
    pub heights: Vec<u32>,
    /// Languages of subtitles people made for it.
    pub subtitles: Vec<String>,
    pub live: bool,
    /// The language it speaks, as the site says.
    pub language: Option<String>,
}

/// One dub of the open film.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: i64,
    pub language: String,
    /// Local date and time.
    pub made: String,
    /// Voice and source of the words, for people.
    pub about: String,
    /// The engines it was made with, as stored.
    pub made_with: String,
    /// It covers the whole film.
    pub whole: bool,
    /// It is the one that is heard.
    pub heard: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub source: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub name: String,
    pub description: String,
}

/// A dub that is being made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Making {
    /// The film, which need not be the open one.
    pub title: String,
    /// It is the open film.
    pub here: bool,
    pub language: String,
    /// Subtitles, not a dub.
    #[serde(default)]
    pub captions: bool,
    /// All of it, not only what is being watched.
    pub whole: bool,
    pub step: Option<Step>,
    /// How much of the film is dubbed, 0.0 to 1.0.
    pub done: f64,
    /// Why it stopped, if it did. It may try again by itself.
    pub problem: Option<String>,
}

/// The picture as it is decoded and shown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// Pixels; zero when there is no picture, as for music.
    pub width: i64,
    pub height: i64,
    pub codec: String,
    pub fps: f64,
    /// Pictures lost since the last seek: not shown in time, and not decoded in time.
    pub lost: i64,
    pub lost_by_decoder: i64,
}

/// A snapshot of the player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    pub status: Status,
    /// What the open item is known by: the library's key, also for its conversation.
    #[serde(default)]
    pub key: String,
    pub title: String,
    pub position: f64,
    /// Zero when unknown, as for live streams.
    pub duration: f64,
    pub buffering: bool,
    pub speed: f64,
    pub volume: f64,
    pub muted: bool,
    /// Percent from 100 to 400; see Command::Booster.
    pub booster: f64,
    pub clear_speech: bool,
    pub fullscreen: bool,
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
    pub chapter: Option<usize>,
    pub audio_delay: f64,
    pub subtitle_delay: f64,
    /// Chosen output, and the one the sound really goes to.
    pub output: String,
    pub heard_on: String,
    pub output_delay: f64,
    pub outputs: Vec<Output>,
    /// Decoder in use, for example "vaapi"; empty means the processor.
    pub hardware_decoder: String,
    /// Languages with a dub of this item, newest first. It may cover only a part.
    pub dubs: Vec<String>,
    /// Those of them that do not cover the whole film.
    pub partial_dubs: Vec<String>,
    pub sound: Sound,
    pub mode: Mode,
    /// Loudness of the original while a dubbed line speaks, in the present mode.
    pub under_dub: f32,
    /// A dubbed line is being spoken right now.
    pub speaking: bool,
    /// The stretches the chosen dub covers, in seconds. Empty without a dub.
    pub dub_ready: Vec<(f64, f64)>,
    /// New dubs can be made here.
    pub can_dub: bool,
    pub making: Option<Making>,
    /// Languages of the open film that are prepared after the one that is being made.
    #[serde(default)]
    pub dubs_in_line: Vec<String>,
    /// Languages of its subtitles that are made later.
    #[serde(default)]
    pub subtitles_in_line: Vec<String>,
    /// The subtitles Anuvox has made for the open film.
    #[serde(default)]
    pub made_subtitles: Vec<anuvox_core::captions::Made>,
    /// The film stands still until the next words are dubbed. It still counts as playing.
    pub waiting_for_dub: bool,
    /// Subtitles the dub that is heard was made from, for people: "the English subtitles".
    /// Nothing when it was made by listening.
    pub dub_from: Option<String>,
    /// The language the dub that is heard was made from by listening, by its code.
    pub dub_spoken: Option<String>,
    /// The dub that is heard gives each speaker a voice of their own.
    pub dub_each_voice: bool,
    /// What the site says of the open film from the internet, once it has answered.
    pub site: Option<Site>,
    /// The quality of the open film from the internet.
    pub quality: Option<anuvox_core::config::Quality>,
    /// Every dub of the open film, newest first. A language can have several.
    pub versions: Vec<Version>,
    pub subtitle_size: f64,
    pub subtitle_position: f64,
    pub picture: Picture,
    /// How the picture is enhanced right now, and whether that is less than chosen because the
    /// film did not run smoothly.
    #[serde(default)]
    pub enhance: anuvox_core::config::Enhance,
    #[serde(default)]
    pub enhance_reduced: bool,
    pub queue: Vec<Entry>,
    pub current: Option<u64>,
    pub shuffle: bool,
    pub repeat: Repeat,
    #[serde(default)]
    pub part: Option<Part>,
    #[serde(default)]
    pub sleep: Sleep,
    /// The last thing worth telling the user, with a number that rises for each new one.
    pub notice: Option<(u64, String)>,
}

impl Default for State {
    fn default() -> Self {
        State {
            version: VERSION,
            status: Status::Idle,
            key: String::new(),
            title: String::new(),
            position: 0.0,
            duration: 0.0,
            buffering: false,
            speed: 1.0,
            volume: 100.0,
            muted: false,
            booster: 100.0,
            clear_speech: false,
            fullscreen: false,
            tracks: vec![],
            chapters: vec![],
            chapter: None,
            audio_delay: 0.0,
            subtitle_delay: 0.0,
            output: "auto".into(),
            heard_on: String::new(),
            output_delay: 0.0,
            outputs: vec![],
            hardware_decoder: String::new(),
            dubs: vec![],
            partial_dubs: vec![],
            sound: Sound::Original,
            mode: Mode::Dub,
            under_dub: 0.0,
            speaking: false,
            dub_ready: vec![],
            can_dub: false,
            making: None,
            dubs_in_line: vec![],
            subtitles_in_line: vec![],
            made_subtitles: vec![],
            waiting_for_dub: false,
            dub_from: None,
            dub_spoken: None,
            dub_each_voice: false,
            site: None,
            quality: None,
            versions: vec![],
            subtitle_size: 1.0,
            subtitle_position: 100.0,
            picture: Picture::default(),
            enhance: Default::default(),
            enhance_reduced: false,
            queue: vec![],
            current: None,
            shuffle: false,
            repeat: Repeat::Off,
            part: None,
            sleep: Sleep::Off,
            notice: None,
        }
    }
}

/// Keys that differ from mpv's own, because they need Anuvox's queue, dubs or memory.
pub fn default_shortcuts() -> Vec<(String, Command)> {
    let keys = [
        (">", Command::Next),
        ("<", Command::Previous),
        ("#", Command::NextAudio),
        ("D", Command::NextMode),
        ("s", Command::Screenshot { subtitles: true }),
        ("S", Command::Screenshot { subtitles: false }),
        ("BS", Command::Speed { to: 1.0 }),
    ];
    keys.into_iter().map(|(k, c)| (k.into(), c)).collect()
}

/// Reads the `[shortcuts]` of the settings. `None` is a key that does nothing ("none"). Keys
/// that only the window knows (`{ window = "queue" }`) are left out. A mistake in one of them
/// does not cost the others.
pub fn read_shortcuts<'a, T, E>(
    given: impl IntoIterator<Item = (&'a String, T)>,
    read: impl Fn(T) -> Result<serde_json::Value, E>,
) -> (Vec<(String, Option<Command>)>, Vec<String>) {
    let (mut keys, mut mistakes) = (vec![], vec![]);
    for (key, value) in given {
        match read(value).ok() {
            Some(v) if v == "none" => keys.push((key.clone(), None)),
            Some(v) if v.get("window").is_some() => {}
            Some(v) => match serde_json::from_value(v) {
                Ok(c) => keys.push((key.clone(), Some(c))),
                Err(e) => mistakes.push(format!("the shortcut '{key}' in the settings means nothing: {e}")),
            },
            None => mistakes.push(format!("the shortcut '{key}' in the settings cannot be read")),
        }
    }
    (keys, mistakes)
}

impl State {
    pub fn selected(&self, kind: TrackKind) -> i64 {
        self.tracks.iter().find(|t| t.kind == kind && t.selected).map_or(0, |t| t.id)
    }

    /// The film has subtitles in letters, which a dub can be made from.
    pub fn readable_subtitles(&self) -> bool {
        self.site.as_ref().is_some_and(|s| !s.subtitles.is_empty())
            || self.tracks.iter().any(|t| t.kind == TrackKind::Subtitle && t.codec.as_deref().is_some_and(anuvox_core::subtitles::is_text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_wrong_shortcut_does_not_cost_the_others() {
        let given = [("a", json!({"do": "next"})), ("b", json!("none")), ("c", json!({"do": "fly"})), ("d", json!({"window": "queue"}))].map(|(k, v)| (k.to_string(), v));
        let (keys, mistakes) = read_shortcuts(given.iter().map(|(k, v)| (k, v)), |v| Ok::<_, ()>(v.clone()));
        assert_eq!(keys, [("a".to_string(), Some(Command::Next)), ("b".to_string(), None)]);
        assert!(mistakes.len() == 1 && mistakes[0].contains("'c'"), "{mistakes:?}");
    }

    #[test]
    fn commands_are_readable_json_and_stay_compatible() {
        let same = |c: Command, json: &str| {
            assert_eq!(serde_json::to_string(&c).unwrap(), json);
            assert_eq!(serde_json::from_str::<Command>(json).unwrap(), c);
        };
        same(Command::TogglePause, r#"{"do":"toggle_pause"}"#);
        same(Command::Skip { by: -10.0, rough: false }, r#"{"do":"skip","by":-10.0}"#);
        same(Command::Seek { to: 5.0, rough: true }, r#"{"do":"seek","to":5.0,"rough":true}"#);
        same(Command::Sound { to: Sound::Dub("bn".into()) }, r#"{"do":"sound","to":{"dub":"bn"}}"#);
        same(Command::Mode { to: Mode::Mixed }, r#"{"do":"mode","to":"mixed"}"#);
        same(Command::Repeat { mode: Repeat::All }, r#"{"do":"repeat","mode":"all"}"#);
        same(Command::MarkPart, r#"{"do":"mark_part"}"#);
        same(Command::Sleep { to: Sleep::In(1800.0) }, r#"{"do":"sleep","to":{"in":1800.0}}"#);
        same(Command::Sleep { to: Sleep::End }, r#"{"do":"sleep","to":"end"}"#);
        assert_eq!(serde_json::from_str::<Command>(r#"{"do":"frame"}"#).unwrap(), Command::Frame { back: false });
        assert!(serde_json::from_str::<Command>(r#"{"do":"explode"}"#).is_err());
        assert!(serde_json::from_str::<Command>(r#"{"do":"seek","too":3}"#).is_err(), "typing errors are not ignored");
    }
}
