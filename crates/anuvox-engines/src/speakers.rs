//! Voice prints from `anuvox-speakers` (tools/speakers), a program of its own: the library it
//! needs is large, and nothing else of Anuvox uses it.

use crate::output;
use anuvox_core::engine::Prints;
use anyhow::{Result, bail};
use async_trait::async_trait;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub struct SpeakerPrints {
    pub program: PathBuf,
    pub model: PathBuf,
}

/// One print per line of the program's output, "-" where a file was too short.
fn parse(text: &str, files: usize) -> Result<Vec<Option<Vec<f32>>>> {
    let prints: Vec<Option<Vec<f32>>> = text
        .lines()
        .map(|l| match l.trim() {
            "-" => Ok(None),
            numbers => numbers.split_whitespace().map(str::parse::<f32>).collect::<Result<Vec<_>, _>>().map(Some),
        })
        .collect::<Result<_, _>>()?;
    if prints.len() != files {
        bail!("telling speakers apart gave {} prints for {files} lines", prints.len());
    }
    Ok(prints)
}

#[async_trait]
impl Prints for SpeakerPrints {
    fn id(&self) -> String {
        format!("speakers:{}", self.model.file_name().unwrap_or_default().to_string_lossy())
    }

    async fn prints(&self, wavs: &[&Path]) -> Result<Vec<Option<Vec<f32>>>> {
        if wavs.is_empty() {
            return Ok(vec![]);
        }
        let out = output(Command::from(anuvox_core::start::program(&self.program)).arg(&self.model).args(wavs), "telling speakers apart").await?;
        parse(&String::from_utf8_lossy(&out.stdout), wavs.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_prints_and_short_lines() {
        assert_eq!(parse("0.5 -1.25\n-\n3 4\n", 3).unwrap(), [Some(vec![0.5, -1.25]), None, Some(vec![3.0, 4.0])]);
        assert!(parse("1 2\n", 2).is_err() && parse("1 x\n", 1).is_err());
    }
}
