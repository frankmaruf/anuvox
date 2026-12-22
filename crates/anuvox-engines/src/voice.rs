//! A voice engine as any program that stays loaded, reads one line of text at a time and
//! writes one WAV file per line to its output. omnivoice.cpp works this way; other engines can
//! be added in the settings without a new version of Anuvox.

use crate::failure;
use anuvox_core::{
    engine::{Audio, Misaligned, Tts},
    lang::Lang,
    speakers::Kind,
    wav,
};
use anyhow::{Context, Result};
use async_trait::async_trait;
use std::{path::PathBuf, process::Stdio};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub struct VoiceProgram {
    pub program: PathBuf,
    /// Arguments. `{lang}` becomes the language code, `{language}` its English name.
    pub args: Vec<String>,
    /// Everything that changes the sound; part of the cache key.
    pub id: String,
    /// For omnivoice.cpp, which makes up voices from a description: the settings, so that
    /// each speaker can have another one.
    pub omnivoice: Option<OmniVoice>,
}

/// The settings of omnivoice.cpp.
#[derive(Clone, Debug)]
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

/// Voices OmniVoice makes up for speakers of each kind, in the order they are given out.
/// Men's voices are asked for low: "moderate" came out higher than some women's (M3-progress.md).
const MEN: [&str; 4] = ["male, middle-aged, low pitch", "male, young adult, low pitch", "male, elderly, very low pitch", "male, middle-aged, very low pitch"];
const WOMEN: [&str; 4] = ["female, young adult, moderate pitch", "female, middle-aged, moderate pitch", "female, elderly, moderate pitch", "female, young adult, high pitch"];
const CHILDREN: [&str; 2] = ["female, child, high pitch", "male, child, high pitch"];

/// The description for the `nth` speaker of a kind. The voice of the settings goes to the
/// first speaker it fits; the others get one of their own, in turn.
pub fn description(chosen: &str, kind: Kind, nth: usize) -> String {
    let gender = |d: &str| {
        if d.starts_with("female") {
            Some(Kind::Woman)
        } else if d.starts_with("male") {
            Some(Kind::Man)
        } else {
            None
        }
    };
    let list: &[&str] = match kind {
        Kind::Man => &MEN,
        Kind::Woman => &WOMEN,
        Kind::Child => &CHILDREN,
    };
    let fits = kind != Kind::Child && gender(chosen) == Some(kind) && !chosen.contains("child");
    if fits && nth == 0 {
        return chosen.into();
    }
    let others: Vec<&str> = list.iter().copied().filter(|d| *d != chosen).collect();
    others[(if fits { nth - 1 } else { nth }) % others.len()].into()
}

impl From<OmniVoice> for VoiceProgram {
    fn from(o: OmniVoice) -> Self {
        let kept = o.clone();
        let name = o.model.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let id = format!("omnivoice:{name}:{}:{}:{}", o.voice, o.seed, o.steps);
        let path = |p: &PathBuf| p.to_string_lossy().into_owned();
        let mut args: Vec<String> = ["--model".into(), path(&o.model), "--codec".into(), path(&o.codec), "--lang".into(), "{language}".into()].into();
        args.extend(["--instruct".into(), o.voice, "--seed".into(), o.seed.to_string(), "--steps".into(), o.steps.to_string()]);
        if !o.device.is_empty() {
            args.extend(["--device".into(), o.device]);
        }
        args.extend(["--stream-by-line", "-o", "-"].map(String::from));
        VoiceProgram { program: o.program, args, id, omnivoice: Some(kept) }
    }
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

impl VoiceProgram {
    fn command(&self, lang: Lang) -> Command {
        let mut c = Command::from(anuvox_core::start::program(&self.program));
        c.args(self.args.iter().map(|a| a.replace("{language}", lang.name).replace("{lang}", lang.code))).kill_on_drop(true);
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
impl Tts for VoiceProgram {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn for_speaker(&self, kind: Kind, nth: usize) -> Option<Box<dyn Tts>> {
        let o = self.omnivoice.clone()?;
        let voice = description(&o.voice, kind, nth);
        Some(Box::new(VoiceProgram::from(OmniVoice { voice, ..o })))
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

    #[test]
    fn every_speaker_of_a_kind_gets_a_voice_of_their_own() {
        let chosen = "female, young adult, moderate pitch";
        let women: Vec<String> = (0..3).map(|n| description(chosen, Kind::Woman, n)).collect();
        assert_eq!(women[0], chosen, "the voice of the settings goes to the first woman");
        assert!(women[1] != women[0] && women[2] != women[1] && women.iter().all(|w| w.starts_with("female")));
        assert_eq!(description(chosen, Kind::Man, 0), "male, middle-aged, low pitch");
        assert!(description("male, middle-aged, low pitch", Kind::Man, 1).starts_with("male") && description(chosen, Kind::Child, 0).contains("child"));
    }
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
    fn omnivoice_is_one_configuration_of_the_general_engine() {
        let o = OmniVoice { program: "p".into(), model: "/m/a.gguf".into(), codec: "/m/c.gguf".into(), device: "Vulkan0".into(), steps: 16, voice: "female".into(), seed: 42 };
        let v = VoiceProgram::from(o);
        assert_eq!(v.id, "omnivoice:a.gguf:female:42:16");
        let c = v.command(lang::target("bn").unwrap());
        let args: Vec<_> = c.as_std().get_args().map(|a| a.to_str().unwrap()).collect();
        assert!(args.windows(2).any(|w| w == ["--lang", "Bengali"]) && args.ends_with(&["--stream-by-line", "-o", "-"]), "{args:?}");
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
    fn fake_engine(dir: &std::path::Path) -> VoiceProgram {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(dir.join("clip.wav"), file(2400)).unwrap();
        let program = dir.join("engine.sh");
        let script =
            format!("#!/bin/sh\nwhile read -r line; do\n case \"$line\" in *crash*) echo 'bad line' >&2; exit 1;; esac\n cat '{}'\ndone\n", dir.join("clip.wav").display());
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        VoiceProgram { program, args: vec![], id: "fake".into(), omnivoice: None }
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
