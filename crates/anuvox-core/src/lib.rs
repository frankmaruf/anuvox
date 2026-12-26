//! Anuvox core: the dubbing pipeline, its data types, engine traits, cache and configuration.
//! No user interface code and no concrete engines live here.

pub mod backup;
pub mod cache;
pub mod captions;
pub mod chat;
pub mod config;
pub mod dubber;
pub mod engine;
pub mod fit;
pub mod lang;
pub mod library;
pub mod media;
pub mod mix;
pub mod models;
pub mod online;
pub mod pieces;
pub mod prepare;
pub mod script;
pub mod secrets;
pub mod speakers;
pub mod srt;
pub mod start;
pub mod storage;
pub mod subtitles;
pub mod timing;
pub mod wav;

use serde::{Deserialize, Serialize};

/// One spoken line. Times are seconds on the media's own timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub id: u32,
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// Who speaks, numbered per media item. Unknown until speakers are told apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<u32>,
}

impl Line {
    pub fn duration(&self) -> f64 {
        self.end - self.start
    }
}
