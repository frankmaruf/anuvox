//! Speech recognition and voice activity detection with whisper.cpp's command line tools.

use crate::output;
use anuvox_core::engine::{Asr, Region, Segment, Token};
use anyhow::{Context, Result};
use async_trait::async_trait;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub struct Whisper {
    pub cli: PathBuf,
    pub vad_tool: PathBuf,
    pub model: PathBuf,
    pub vad_model: PathBuf,
    pub gpu: bool,
}

/// Chosen by measuring against lines at known times (spikes/m1-timing).
const VAD_ARGS: [&str; 8] = ["-vt", "0.35", "-vspd", "100", "-vsd", "100", "-vp", "30"];

#[derive(Deserialize)]
struct Output {
    transcription: Vec<OutSegment>,
}
#[derive(Deserialize)]
struct OutSegment {
    offsets: Offsets,
    text: String,
    #[serde(default)]
    tokens: Vec<OutToken>,
}
#[derive(Deserialize)]
struct OutToken {
    text: String,
    offsets: Offsets,
}
#[derive(Deserialize)]
struct Offsets {
    from: f64,
    to: f64,
}

/// whisper.cpp can cut a character in two in its JSON, so the file is not always valid UTF-8.
fn parse_segments(json: &[u8]) -> Result<Vec<Segment>> {
    let out: Output = serde_json::from_str(&String::from_utf8_lossy(json)).context("unexpected output from whisper-cli")?;
    let s = |ms: f64| ms / 1000.0;
    Ok(out
        .transcription
        .into_iter()
        .map(|g| Segment {
            start: s(g.offsets.from),
            end: s(g.offsets.to),
            text: g.text,
            tokens: g.tokens.into_iter().map(|t| Token { start: s(t.offsets.from), end: s(t.offsets.to), text: t.text }).collect(),
        })
        .collect())
}

/// Lines look like "Speech segment 0: start = 365.00, end = 605.00", in hundredths of a second.
fn parse_regions(text: &str) -> Vec<Region> {
    let field = |line: &str, name: &str| line.split_once(name)?.1.split(',').next()?.trim().parse::<f64>().ok().map(|v| v / 100.0);
    text.lines().filter(|l| l.starts_with("Speech segment")).filter_map(|l| Some(Region { start: field(l, "start = ")?, end: field(l, "end = ")? })).collect()
}

/// The line looks like "auto-detected language: es (p = 0.99)".
fn parse_language(text: &str) -> Option<(String, f64)> {
    let rest = text.split("auto-detected language: ").nth(1)?.lines().next()?;
    let sure = rest.split("p = ").nth(1).and_then(|p| p.trim_end_matches(')').trim().parse().ok());
    Some((rest.split_whitespace().next()?.to_string(), sure.unwrap_or(1.0)))
}

impl Whisper {
    fn command(&self) -> Command {
        let mut c = Command::from(anuvox_core::start::program(&self.cli));
        c.arg("-m").arg(&self.model);
        if !self.gpu {
            c.arg("-ng");
        }
        c
    }
}

#[async_trait]
impl Asr for Whisper {
    fn id(&self) -> String {
        let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        format!("whisper:{}:{}:{}", name(&self.model), name(&self.vad_model), VAD_ARGS.join(" "))
    }

    async fn detect_speech(&self, wav: &Path) -> Result<Vec<Region>> {
        let out =
            output(Command::from(anuvox_core::start::program(&self.vad_tool)).arg("-vm").arg(&self.vad_model).arg("-f").arg(wav).arg("-np").args(VAD_ARGS), "speech detection")
                .await?;
        Ok(parse_regions(&String::from_utf8_lossy(&out.stdout)))
    }

    async fn detect_language(&self, wav: &Path) -> Result<String> {
        Ok(self.guess_language(wav).await?.0)
    }

    async fn guess_language(&self, wav: &Path) -> Result<(String, f64)> {
        let out = output(self.command().args(["-l", "auto", "-dl", "-f"]).arg(wav), "language detection").await?;
        parse_language(&String::from_utf8_lossy(&out.stderr)).context("the spoken language could not be detected. Name it with --from")
    }

    async fn transcribe(&self, windows: &[&Path], lang: &str) -> Result<Vec<Vec<Segment>>> {
        let mut c = self.command();
        c.args(["-l", lang, "-ojf", "-np"]);
        let result = |w: &Path| {
            let mut json = w.as_os_str().to_owned();
            json.push(".json");
            PathBuf::from(json)
        };
        for w in windows {
            // A result left by an earlier run must never be taken for this one's.
            std::fs::remove_file(result(w)).ok();
            c.arg("-f").arg(w);
        }
        output(&mut c, "speech recognition").await?;
        windows.iter().map(|w| parse_segments(&std::fs::read(result(w)).context("speech recognition wrote no result")?)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_regions_in_hundredths() {
        let text = "\nDetected 2 speech segments:\nSpeech segment 0: start = 365.00, end = 605.00\nSpeech segment 1: start = 637.00, end = 733.50\n";
        assert_eq!(parse_regions(text), [Region { start: 3.65, end: 6.05 }, Region { start: 6.37, end: 7.335 }]);
        assert!(parse_regions("Detected 0 speech segments:").is_empty());
    }

    #[test]
    fn reads_segments_even_with_a_character_cut_in_two() {
        let mut json = br#"{"transcription":[{"offsets":{"from":0,"to":1500},"text":" ok"#.to_vec();
        json.extend([0xe0, 0xa6]);
        json.extend(br#"","tokens":[{"text":" ok","offsets":{"from":10,"to":400},"id":1,"p":0.9}]}]}"#);
        let s = parse_segments(&json).unwrap();
        assert_eq!((s[0].end, s[0].tokens[0].start), (1.5, 0.01));
        assert!(s[0].text.ends_with('\u{fffd}'));
        assert!(parse_segments(b"oops").is_err());
    }

    #[test]
    fn reads_the_detected_language() {
        assert_eq!(parse_language("x\nwhisper_full_with_state: auto-detected language: es (p = 0.993427)\nmore\n"), Some(("es".into(), 0.993427)));
        assert_eq!(parse_language("auto-detected language: ja"), Some(("ja".into(), 1.0)), "older versions say no more");
        assert_eq!(parse_language("nothing"), None);
    }
}
