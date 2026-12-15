//! Speech synthesis with omnivoice.cpp. One process stays loaded and speaks line after line.

use crate::failure;
use anuvox_core::{
    engine::{Audio, Misaligned, Tts},
    lang::Lang,
    wav,
};
use anyhow::{Context, Result};
use async_trait::async_trait;
use std::{path::PathBuf, process::Stdio};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub struct OmniVoice {
    pub program: PathBuf,
    pub model: PathBuf,
    pub codec: PathBuf,
    pub device: String,
    pub steps: u32,
    /// Description of the voice, for example "female, young adult, moderate pitch".
    pub voice: String,
    pub seed: u32,
}

/// Cuts the engine's output into WAV files. Streamed headers carry no length, so a file is
/// complete when the next one starts or the output ends.
#[derive(Default)]
struct Splitter {
    buf: Vec<u8>,
    scanned: usize,
}

impl Splitter {
    const HEADER: usize = 16;

    fn is_header(b: &[u8]) -> bool {
        &b[..4] == b"RIFF" && &b[8..16] == b"WAVEfmt "
    }

    /// Adds output and returns the files it completes.
    fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(bytes);
        let mut done = Vec::new();
        let mut i = self.scanned.max(1);
        while i + Self::HEADER <= self.buf.len() {
            if Self::is_header(&self.buf[i..]) {
                let rest = self.buf.split_off(i);
                done.push(std::mem::replace(&mut self.buf, rest));
                i = 1;
            } else {
                i += 1;
            }
        }
        self.scanned = i;
        done
    }

    /// The last file, once the output has ended.
    fn finish(self) -> Option<Vec<u8>> {
        (!self.buf.is_empty()).then_some(self.buf)
    }
}

impl OmniVoice {
    fn command(&self, lang: Lang) -> Command {
        let mut c = Command::new(&self.program);
        c.arg("--model").arg(&self.model).arg("--codec").arg(&self.codec);
        c.args(["--lang", lang.name, "--instruct", &self.voice, "--seed", &self.seed.to_string(), "--steps", &self.steps.to_string()]);
        if !self.device.is_empty() {
            c.args(["--device", &self.device]);
        }
        c.args(["--stream-by-line", "-o", "-"]).kill_on_drop(true);
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    /// Speaks texts in one process. Returns how many were finished, and the error that stopped it.
    async fn run(&self, items: &[(u32, String)], lang: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<(usize, Option<anyhow::Error>)> {
        let mut child = self.command(lang).spawn().with_context(|| format!("cannot start {}", self.program.display()))?;
        let (mut stdin, mut stdout, mut stderr) = (child.stdin.take().context("stdin")?, child.stdout.take().context("stdout")?, child.stderr.take().context("stderr")?);
        let input: String = items.iter().map(|(_, t)| one_line(t) + "\n").collect();
        let writer = tokio::spawn(async move { stdin.write_all(input.as_bytes()).await });
        let errors = tokio::spawn(async move {
            let mut text = Vec::new();
            stderr.read_to_end(&mut text).await.ok();
            text
        });
        let (mut split, mut done, mut buf) = (Splitter::default(), 0, vec![0; 1 << 16]);
        loop {
            let n = stdout.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            for file in split.push(&buf[..n]) {
                let (id, _) = items.get(done).ok_or_else(|| Misaligned("the voice engine returned more clips than lines".into()))?;
                on_clip(*id, wav::decode(&file)?)?;
                done += 1;
            }
        }
        let status = child.wait().await?;
        writer.await?.ok();
        if !status.success() {
            return Ok((done, Some(failure("the voice engine", &errors.await?))));
        }
        if let Some(file) = split.finish() {
            let (id, _) = items.get(done).ok_or_else(|| Misaligned("the voice engine returned more clips than lines".into()))?;
            on_clip(*id, wav::decode(&file)?)?;
            done += 1;
        }
        if done != items.len() {
            return Err(Misaligned(format!("the voice engine returned {done} clips for {} lines", items.len())).into());
        }
        Ok((done, None))
    }
}

/// The engine speaks one clip per input line, so a text must not contain line breaks.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[async_trait]
impl Tts for OmniVoice {
    fn id(&self) -> String {
        let model = self.model.file_name().unwrap_or_default().to_string_lossy();
        format!("omnivoice:{model}:{}:{}:{}", self.voice, self.seed, self.steps)
    }

    async fn speak(&self, items: &[(u32, String)], lang: Lang, on_clip: &mut (dyn FnMut(u32, Audio) -> Result<()> + Send)) -> Result<()> {
        // A text without words produces no clip and would shift all following clips by one.
        let (words, silent): (Vec<_>, Vec<_>) = items.iter().cloned().partition(|(_, t)| t.chars().any(char::is_alphanumeric));
        for (id, _) in silent {
            on_clip(id, Audio { rate: 24_000, samples: vec![] })?;
        }
        let mut rest = &words[..];
        let mut failures = 0;
        while !rest.is_empty() {
            let (done, error) = self.run(rest, lang, on_clip).await?;
            if error.is_none() {
                break;
            }
            // Either the last buffered clip was cut short or the line after it failed. Speaking
            // both on their own shows which, and keeps every clip with its own line.
            rest = &rest[done..];
            let (suspects, others) = rest.split_at(rest.len().min(2));
            for line in suspects {
                match self.run(std::slice::from_ref(line), lang, on_clip).await? {
                    (_, None) => failures = 0,
                    (_, Some(e)) if failures >= 2 => return Err(e),
                    (_, Some(e)) => {
                        failures += 1;
                        tracing::warn!("line {} could not be spoken and is skipped: {e:#}", line.0);
                    }
                }
            }
            rest = others;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anuvox_core::lang;

    fn file(n: usize) -> Vec<u8> {
        wav::encode(&Audio { rate: 24_000, samples: vec![0.25; n] })
    }

    #[test]
    fn splits_files_wherever_the_chunks_break() {
        let all: Vec<u8> = [file(10), file(300), file(7)].concat();
        for size in [1, 3, 17, 64, 5000] {
            let mut s = Splitter::default();
            let mut got: Vec<_> = all.chunks(size).flat_map(|c| s.push(c)).collect();
            got.extend(s.finish());
            assert_eq!(got.iter().map(|f| wav::decode(f).unwrap().samples.len()).collect::<Vec<_>>(), [10, 300, 7], "chunk size {size}");
        }
        assert!(Splitter::default().finish().is_none());
    }

    #[test]
    fn line_breaks_never_reach_the_engine() {
        assert_eq!(one_line(" মা,\n তুমি\r\n ভালো "), "মা, তুমি ভালো");
    }

    /// Linux refuses to start a program while any process still has it open for writing, and a
    /// process forked by another test can. Tests that write a program therefore take turns.
    static PROGRAMS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// A stand-in engine: one clip per line, and it dies on the word "crash".
    #[cfg(unix)]
    fn fake_engine(dir: &std::path::Path) -> OmniVoice {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(dir.join("clip.wav"), file(2400)).unwrap();
        let program = dir.join("engine.sh");
        let script =
            format!("#!/bin/sh\nwhile read -r line; do\n case \"$line\" in *crash*) echo 'bad line' >&2; exit 1;; esac\n cat '{}'\ndone\n", dir.join("clip.wav").display());
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        OmniVoice { program, model: "m".into(), codec: "c".into(), device: String::new(), steps: 16, voice: "v".into(), seed: 1 }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failing_line_is_skipped_and_clips_stay_with_their_lines() {
        let _turn = PROGRAMS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let tts = fake_engine(dir.path());
        let items: Vec<_> = ["one", "…", "two", "crash", "three"].iter().enumerate().map(|(i, t)| (i as u32 + 1, t.to_string())).collect();
        let mut got = Vec::new();
        tts.speak(&items, lang::target("en").unwrap(), &mut |id, a| {
            got.push((id, a.samples.len()));
            Ok(())
        })
        .await
        .unwrap();
        got.sort();
        assert_eq!(got, [(1, 2400), (2, 0), (3, 2400), (5, 2400)]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_engine_that_never_works_is_an_error() {
        let _turn = PROGRAMS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let items: Vec<_> = (1..9).map(|i| (i, "crash".to_string())).collect();
        let e = fake_engine(dir.path()).speak(&items, lang::target("en").unwrap(), &mut |_, _| Ok(())).await.unwrap_err();
        assert!(e.to_string().contains("bad line"), "{e}");
    }
}
