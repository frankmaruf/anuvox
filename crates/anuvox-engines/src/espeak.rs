//! espeak-ng: robotic, but small, instant and available everywhere. A fallback voice.

use crate::output;
use anuvox_core::{
    engine::{Audio, Tts},
    lang::Lang,
    wav,
};
use anyhow::Result;
use async_trait::async_trait;
use std::path::PathBuf;
use tokio::process::Command;

pub struct Espeak {
    pub program: PathBuf,
}

#[async_trait]
impl Tts for Espeak {
    fn id(&self) -> String {
        "espeak-ng".into()
    }

    async fn speak(&self, items: &[(u32, String)], lang: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (text, clip) = (dir.path().join("text"), dir.path().join("clip.wav"));
        for (id, t) in items {
            std::fs::write(&text, t)?;
            output(Command::from(anuvox_core::start::program(&self.program)).args(["-v", lang.code, "-w"]).arg(&clip).arg("-f").arg(&text), "espeak-ng").await?;
            on_clip(*id, wav::read(&clip)?)?;
        }
        Ok(())
    }
}
