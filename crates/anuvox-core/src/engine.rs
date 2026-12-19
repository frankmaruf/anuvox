//! Engine roles. Each has several possible implementations; tests use fakes.

use crate::{Line, lang::Lang, speakers::Kind};
use anyhow::Result;
use async_trait::async_trait;
use std::{collections::BTreeMap, path::Path};

/// A stretch of speech found by voice activity detection, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub start: f64,
    pub end: f64,
}

/// A recognized piece of text inside one audio window. Times are relative to the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// One recognizer segment: its text and the tokens it is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub tokens: Vec<Token>,
}

#[async_trait]
pub trait Asr: Send + Sync {
    /// Identifies everything that changes the result; part of the cache key.
    fn id(&self) -> String;
    async fn detect_speech(&self, wav: &Path) -> Result<Vec<Region>>;
    async fn detect_language(&self, wav: &Path) -> Result<String>;
    /// The same, and how sure it is of it, 0.0 to 1.0.
    async fn guess_language(&self, wav: &Path) -> Result<(String, f64)> {
        Ok((self.detect_language(wav).await?, 1.0))
    }
    /// Transcribes several windows; returns one segment list per window, in order.
    async fn transcribe(&self, windows: &[&Path], lang: &str) -> Result<Vec<Vec<Segment>>>;
}

/// A line to translate, with the time available to speak it.
#[derive(Clone, Debug)]
pub struct TranslateItem {
    pub id: u32,
    pub text: String,
    pub seconds: f64,
    /// Set when an earlier translation was too long to speak: that text, to be shortened.
    pub too_long: Option<String>,
}

#[async_trait]
pub trait Translator: Send {
    fn id(&self) -> String;
    /// Translates a batch. Implementations keep names consistent across calls.
    async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>>;
    /// Names and terms with their translation so far, to go on with them another time.
    fn terms(&self) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    /// Takes over the names and terms of an earlier time.
    fn learn(&mut self, _terms: BTreeMap<String, String>) {}
    /// There will be something to translate soon.
    fn warm_up(&mut self) {}
}

/// The provider that translated, by the translator's id at the head of a dub's `made_with`, for
/// people: a translator reached with a key has the id `api:PROVIDER:MODEL…`. `None` for Claude
/// Code and for subtitles read as written.
pub fn translated_by(made_with: &str) -> Option<&str> {
    made_with.split(" + ").next()?.strip_prefix("api:")?.split(':').next().filter(|p| !p.is_empty())
}

/// The translator may not be used any more for now. Asking again at once is of no use.
#[derive(Debug)]
pub struct UsedUp(pub String);

impl std::fmt::Display for UsedUp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsedUp {}

/// There is nothing to dub, and trying again cannot change that.
#[derive(Debug)]
pub struct Hopeless(pub String);

impl std::fmt::Display for Hopeless {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Hopeless {}

/// Mono audio samples in the range -1.0 to 1.0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub rate: u32,
    pub samples: Vec<f32>,
}

impl Audio {
    pub fn seconds(&self) -> f64 {
        if self.rate == 0 { 0.0 } else { self.samples.len() as f64 / self.rate as f64 }
    }
}

/// The engine returned a different number of clips than lines, so no clip of this call can be
/// trusted to speak its own line. The caller throws them away.
#[derive(Debug)]
pub struct Misaligned(pub String);

impl std::fmt::Display for Misaligned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Misaligned {}

#[async_trait]
pub trait Tts: Send + Sync {
    /// Engine, voice and every setting that changes the sound; part of the cache key.
    fn id(&self) -> String;
    /// Speaks each text and hands over every clip as soon as it is ready, so that
    /// finished clips survive a crash. Fails with [`Misaligned`] when clips and lines do not match up.
    async fn speak(&self, items: &[(u32, String)], lang: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()>;
    /// The voice for the `nth` speaker of a kind, counted from zero, if the engine can make
    /// voices of its own. Without, this voice speaks everybody.
    fn for_speaker(&self, _kind: Kind, _nth: usize) -> Option<Box<dyn Tts>> {
        None
    }
}

/// Voice prints of short stretches of speech, by which speakers are told apart.
#[async_trait]
pub trait Prints: Send + Sync {
    /// The model and everything that changes the prints.
    fn id(&self) -> String;
    /// One print per file, or nothing where a file is too short to tell.
    async fn prints(&self, wavs: &[&Path]) -> Result<Vec<Option<Vec<f32>>>>;
}

/// A translation to show next to its source, for progress output and export.
#[derive(Clone, Debug)]
pub struct Translated {
    pub line: Line,
    pub text: String,
}
