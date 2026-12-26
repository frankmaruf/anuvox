//! What the player asks of whoever makes dubs, and what it hears back. The player knows no
//! engines, and tests put a stand-in here.

use crate::{
    pieces::{Step, Want},
    prepare::{Dub, Origin},
};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// A dub that is wanted. One at a time: a new wish replaces the last.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub film: PathBuf,
    /// Identity of the film's content.
    pub key: String,
    /// Its audio track to listen to, counted from zero.
    pub track: usize,
    /// Language code.
    pub target: String,
    /// Raised to try again at once, instead of when the time has come.
    pub again: u32,
    /// Where its words come from.
    pub origin: Origin,
    /// Only this version, as its `made_with` names it, may be gone on with.
    pub version: Option<String>,
    /// The spoken language, as the user named it.
    pub source: Option<String>,
    /// A voice for each speaker, or one for everybody, as the user asked for this film.
    pub voices: Option<bool>,
    /// Subtitles are wanted, not a dub.
    pub captions: bool,
    pub want: Want,
}

impl Wish {
    /// Whether this is the same work, if perhaps at another place of the film.
    pub fn same(&self, other: &Wish) -> bool {
        (&self.key, self.track, &self.target, self.again, &self.origin, &self.version, &self.source, self.voices, self.captions)
            == (&other.key, other.track, &other.target, other.again, &other.origin, &other.version, &other.source, other.voices, other.captions)
    }
}

#[derive(Clone, Debug)]
pub enum News {
    /// The dub as it is now.
    Grown {
        key: String,
        dub: Arc<Dub>,
        step: Step,
        /// How much of the film it covers, 0.0 to 1.0.
        done: f64,
    },
    /// The whole film is dubbed.
    Finished { key: String, dub: Arc<Dub> },
    /// Subtitles, as far as they go, are in this file; and `whole` says that nothing is missing.
    Captions { key: String, target: String, file: PathBuf, step: Step, done: f64, whole: bool },
    /// It stopped. It tries again by itself after this time, or never if that cannot help.
    Failed { key: String, target: String, captions: bool, reason: String, again_in: Option<Duration> },
}

pub trait Dubber: Send {
    /// `None` stops the work. What is finished stays.
    fn wish(&mut self, wish: Option<Wish>);
    /// The next thing to know, if there is one. Never waits.
    fn news(&mut self) -> Option<News>;
}
