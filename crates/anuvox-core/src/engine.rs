//! Engine roles. Each has several possible implementations; tests use fakes.

use crate::{Line, lang::Lang};
use anyhow::Result;
use async_trait::async_trait;
use std::path::Path;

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
}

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
}

/// A translation to show next to its source, for progress output and export.
#[derive(Clone, Debug)]
pub struct Translated {
    pub line: Line,
    pub text: String,
}
