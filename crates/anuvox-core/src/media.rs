//! Reading and writing media through ffmpeg.

use crate::{
    lang::Lang,
    mix::{Mixer, RATE},
};
use anyhow::{Context, Result, bail};
use std::{
    ffi::OsString,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

/// How long a site may give nothing before reading from it is given up, in microseconds as
/// ffmpeg takes it.
const SITE_SILENT_FOR: &str = "10000000";
/// Where nothing takes over, a site that says nothing is waited for longer, but not for ever.
const SITE_GONE_AFTER: &str = "60000000";

/// Makes every stream start at the media's time zero, also when a stream starts late.
const FROM_ZERO: &str = "aresample=async=1:first_pts=0";

#[derive(Clone, Debug)]
pub struct Media {
    pub path: PathBuf,
    /// Identity of the content, so that renaming or moving a file keeps its cache.
    pub id: String,
    /// Zero when the file does not say.
    pub seconds: f64,
    pub audio_tracks: usize,
    /// The audio track that is listened to, counted from zero.
    pub track: usize,
    /// Language of each audio track, as the file names it.
    pub audio_languages: Vec<Option<String>>,
    pub subtitles: Vec<SubtitleTrack>,
    /// For a film from the internet: the address of its sound, read until `path`, where it is
    /// being fetched to, is complete, and the browser to say to the site.
    pub stream: Option<String>,
    pub agent: Option<String>,
    /// It is from the internet: the site says what it speaks, and gives its subtitles.
    pub site: bool,
    /// Subtitles made by people that the site offers and that may not be fetched yet:
    /// language, address, kind of file. They are fetched beside the sound as `STEM.LANG.EXT`.
    pub site_subtitles: Vec<(String, String, String)>,
}

/// A subtitle track inside the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubtitleTrack {
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    /// Only for what is not spoken in the film's language, such as signs.
    pub forced: bool,
    /// With descriptions of sounds, for the deaf.
    pub hearing_impaired: bool,
    pub default: bool,
}

/// An ffmpeg input argument that cannot be mistaken for an option or a protocol.
pub fn input(path: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(path);
    s
}

/// Runs a command and turns a failure into its own error text.
pub fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd.stdin(Stdio::null()).output().with_context(|| format!("cannot start {name}. Is it installed?"))?;
    if !out.status.success() {
        bail!("{name} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// Identity of a file's content, so that renaming or moving it keeps what is known about it.
pub fn identity(path: &Path) -> Result<String> {
    const PART: u64 = 1 << 20;
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut h = blake3::Hasher::new();
    h.update(&len.to_le_bytes());
    for at in [0, (len / 2).saturating_sub(PART / 2), len.saturating_sub(PART)] {
        f.seek(SeekFrom::Start(at))?;
        let mut buf = Vec::new();
        (&mut f).take(PART).read_to_end(&mut buf)?;
        h.update(&buf);
    }
    Ok(h.finalize().to_hex()[..32].to_string())
}

impl Media {
    pub fn open(path: &Path) -> Result<Media> {
        let path = path.canonicalize().with_context(|| format!("cannot open {}", path.display()))?;
        let entries = "format=duration:stream=codec_type,codec_name:stream_tags=language,title:stream_disposition=default,forced,hearing_impaired";
        let out = run(crate::start::program("ffprobe").args(["-v", "error", "-of", "json", "-show_entries", entries]).arg(input(&path)))?;
        let j: serde_json::Value = serde_json::from_slice(&out)?;
        let streams = j["streams"].as_array().cloned().unwrap_or_default();
        let of = |kind: &str| streams.iter().filter(|s| s["codec_type"] == kind).cloned().collect::<Vec<_>>();
        let tag = |s: &serde_json::Value, name: &str| s["tags"][name].as_str().map(str::trim).filter(|t| !t.is_empty() && *t != "und").map(String::from);
        let subtitles = of("subtitle")
            .iter()
            .map(|s| SubtitleTrack {
                codec: s["codec_name"].as_str().unwrap_or_default().into(),
                language: tag(s, "language"),
                title: tag(s, "title"),
                forced: s["disposition"]["forced"] == 1,
                hearing_impaired: s["disposition"]["hearing_impaired"] == 1,
                default: s["disposition"]["default"] == 1,
            })
            .collect();
        let audio_languages: Vec<_> = of("audio").iter().map(|s| tag(s, "language")).collect();
        let seconds = j["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
        Ok(Media {
            id: identity(&path)?,
            seconds,
            audio_tracks: audio_languages.len(),
            track: 0,
            audio_languages,
            subtitles,
            path,
            stream: None,
            agent: None,
            site: false,
            site_subtitles: vec![],
        })
    }

    /// A film from the internet, as yt-dlp described it. Its sound is fetched into `folder`;
    /// until that is complete, it is read from the site.
    pub fn online(o: &crate::online::Online, folder: &Path) -> Media {
        let ext = o.sound.as_ref().map_or("webm", |s| s.1.as_str());
        Media {
            path: folder.join(format!("{}.{ext}", crate::online::file_stem(&o.key))),
            id: o.key.clone(),
            seconds: o.seconds,
            audio_tracks: 1,
            track: 0,
            audio_languages: vec![o.language.clone()],
            subtitles: vec![],
            stream: o.sound.as_ref().filter(|_| o.sound_seekable).map(|s| s.0.clone()),
            agent: o.agent.clone(),
            site: true,
            site_subtitles: o.subtitle_files.clone(),
        }
    }

    /// Where the sound is read from: the file, or the site while the file is not complete.
    fn sound(&self) -> Vec<OsString> {
        match &self.stream {
            Some(address) if !self.path.is_file() => {
                let mut args: Vec<OsString> = self.agent.iter().flat_map(|a| ["-user_agent".into(), a.into()]).collect();
                // A site that stops giving anything is given up on soon where the file being
                // fetched can take over; without one, after a minute.
                let limit = if self.fetching() { SITE_SILENT_FOR } else { SITE_GONE_AFTER };
                args.extend(["-rw_timeout".into(), limit.into(), "-i".into(), address.into()]);
                args
            }
            _ => vec!["-i".into(), input(&self.path)],
        }
    }

    /// The file that says the sound is being fetched, from before the fetch writes anything.
    pub fn fetch_mark(&self) -> PathBuf {
        let mut mark = self.path.clone().into_os_string();
        mark.push(".fetching");
        mark.into()
    }

    /// While the sound is being fetched, the file under its name with `.part` grows.
    fn fetching(&self) -> bool {
        let mut part = self.path.clone().into_os_string();
        part.push(".part");
        Path::new(&part).exists() || self.fetch_mark().exists()
    }

    /// Fetches the site's subtitles in this language beside the sound, if it offers them and
    /// they are not there yet. Says whether there is a new file.
    pub fn fetch_site_subtitles(&self, language: &str) -> bool {
        let (Some(folder), Some(stem)) = (self.path.parent(), self.path.file_stem()) else { return false };
        let stem = stem.to_string_lossy();
        // Variants of a language, such as es and es-419, are one language: one of them is fetched.
        let there = || self.site_subtitles.iter().filter(|(s, _, ext)| crate::lang::same(s, language) && folder.join(format!("{stem}.{s}.{ext}")).is_file()).count();
        if !self.site || there() > 0 || !self.site_subtitles.iter().any(|(s, ..)| crate::lang::same(s, language)) {
            return false;
        }
        let failed = crate::online::fetch_subtitle_files(&self.site_subtitles, &[language], folder, &stem);
        if !failed.is_empty() {
            tracing::warn!("subtitles of the site could not be fetched: {}", failed.join("; "));
        }
        there() > 0
    }

    /// Listens to another audio track, if there is one with this number.
    pub fn with_track(mut self, track: usize) -> Media {
        self.track = if track < self.audio_tracks { track } else { 0 };
        self
    }

    /// A stretch of the audio track as 16 kHz mono, on the media's own clock. Always as
    /// long as asked for, with silence where the track has nothing.
    pub fn extract_speech(&self, start: f64, end: f64, out: &Path) -> Result<()> {
        // A film from the internet whose sound cannot be read from the site waits for it.
        let first = if self.stream.is_none() && !self.path.is_file() && self.fetching() { Err(anyhow::anyhow!("not fetched yet")) } else { self.extract_from(start, end, out) };
        if first.is_err() && (self.stream.is_some() || self.fetching()) {
            // The site may refuse to be read from the middle; then the file being fetched is
            // waited for, as long as it grows.
            let (mut size, mut grew) = (0, std::time::Instant::now());
            while !self.path.is_file() && self.fetching() && grew.elapsed() < std::time::Duration::from_secs(30) {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let now = std::fs::metadata(format!("{}.part", self.path.display())).map_or(0, |m| m.len());
                if now > size {
                    (size, grew) = (now, std::time::Instant::now());
                }
            }
            if self.path.is_file() {
                return self.extract_from(start, end, out);
            }
        }
        first
    }

    fn extract_from(&self, start: f64, end: f64, out: &Path) -> Result<()> {
        let seconds = format!("{:.3}", end - start);
        let from_site = self.stream.is_some() && !self.path.is_file();
        let mut cmd = crate::start::program("ffmpeg");
        cmd.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-t", &seconds, "-i", "anullsrc=r=16000:cl=mono", "-ss", &format!("{start:.3}"), "-t", &seconds])
            .args(self.sound())
            .args(["-filter_complex", &format!("[1:a:{}]{FROM_ZERO},aresample=16000,aformat=channel_layouts=mono[s];[0][s]amix=duration=first:normalize=0[o]", self.track)])
            .args(["-map", "[o]", "-c:a", "pcm_s16le"])
            .arg(out);
        if !(from_site && self.fetching()) {
            run(&mut cmd)?;
            return Ok(());
        }
        // A site can be slow to give a stretch from the middle, or refuse it; the file being
        // fetched meanwhile may be complete first, and is read then.
        let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().context("cannot start ffmpeg. Is it installed?")?;
        // Read all along, so that ffmpeg never waits for room to say more.
        let said = child.stderr.take().map(|mut e| {
            std::thread::spawn(move || {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut e, &mut s).ok();
                s
            })
        });
        loop {
            if let Some(status) = child.try_wait()? {
                let said = said.and_then(|t| t.join().ok()).unwrap_or_default();
                if status.success() {
                    return Ok(());
                }
                bail!("ffmpeg failed: {}", said.trim());
            }
            if self.path.is_file() {
                child.kill().ok();
                child.wait().ok();
                return self.extract_from(start, end, out);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    /// Where the copy with the dub track goes by default: next to the original.
    pub fn dubbed_path(&self) -> PathBuf {
        self.path.with_extension("anuvox.mkv")
    }

    /// Writes a copy with these subtitle files as more tracks. Nothing is encoded again, and the
    /// original file is only ever read. `stop` ends it early; nothing is left behind then.
    pub fn write_subtitled(&self, out: &Path, files: &[(PathBuf, Lang)], stop: &AtomicBool) -> Result<()> {
        if files.is_empty() {
            bail!("there are no whole subtitles to put into it");
        }
        let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let tmp = tempfile::Builder::new().prefix(".anuvox-").suffix(".mkv").tempfile_in(dir).with_context(|| format!("cannot write to {}", dir.display()))?;
        let mut errors = tempfile::tempfile()?;
        let mut c = crate::start::program("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-y", "-i"]).arg(input(&self.path));
        for (file, _) in files {
            c.args(["-f", "srt", "-i"]).arg(input(file));
        }
        c.args(["-map", "0:v?", "-map", "0:a?", "-map", "0:s?"]);
        for n in 1..=files.len() {
            c.args(["-map".to_string(), format!("{n}:s")]);
        }
        c.args(["-map", "0:t?", "-c", "copy"]);
        for (i, _) in self.subtitles.iter().enumerate().filter(|(_, t)| t.codec == "mov_text") {
            c.args([format!("-c:s:{i}"), "srt".into()]); // Matroska has no mov_text
        }
        for (i, (_, lang)) in files.iter().enumerate() {
            let n = self.subtitles.len() + i;
            c.args([format!("-metadata:s:s:{n}"), format!("language={}", lang.iso3)]);
            c.args([format!("-metadata:s:s:{n}"), format!("title={} (made by Anuvox)", lang.name)]);
        }
        let mut child = c
            .args(["-f", "matroska"])
            .arg(tmp.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors.try_clone()?)
            .spawn()
            .context("cannot start ffmpeg. Is it installed?")?;
        let status = loop {
            if stop.load(Relaxed) {
                child.kill().ok();
                child.wait().ok();
                bail!("stopped");
            }
            match child.try_wait()? {
                Some(s) => break s,
                None => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        };
        if !status.success() {
            let mut text = String::new();
            errors.seek(SeekFrom::Start(0))?;
            errors.read_to_string(&mut text).ok();
            bail!("writing the copy failed: {}", text.trim());
        }
        tmp.persist(out)?;
        Ok(())
    }

    /// Writes a copy with the mixed dub as an additional audio track. Every existing track
    /// is copied without re-encoding, and the original file is only ever read.
    ///
    /// `stop` ends it early; nothing is left behind then.
    pub fn write_dubbed(&self, out: &Path, lang: Lang, mut mixer: Mixer, stop: &AtomicBool) -> Result<()> {
        if out.exists() && out.canonicalize()? == self.path {
            bail!("refusing to overwrite the original file");
        }
        let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let tmp = tempfile::Builder::new().prefix(".anuvox-").suffix(".mkv").tempfile_in(dir).with_context(|| format!("cannot write to {}", dir.display()))?;
        let errors = tempfile::tempfile()?;

        let mut decoder = crate::start::program("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(input(&self.path))
            .args(["-map", &format!("0:a:{}", self.track), "-af", FROM_ZERO, "-ac", "2", "-ar", &RATE.to_string(), "-f", "f32le", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(errors.try_clone()?)
            .spawn()
            .context("cannot start ffmpeg. Is it installed?")?;
        let n = self.audio_tracks;
        let mut enc = crate::start::program("ffmpeg");
        enc.args(["-v", "error", "-y", "-i"]).arg(input(&self.path));
        enc.args(["-f", "f32le", "-ar", &RATE.to_string(), "-ac", "2", "-i", "pipe:0"]);
        enc.args(["-map", "0:v?", "-map", "0:a", "-map", "0:s?", "-map", "0:t?", "-map", "1:a", "-c", "copy"]);
        for (i, _) in self.subtitles.iter().enumerate().filter(|(_, t)| t.codec == "mov_text") {
            enc.args([format!("-c:s:{i}"), "srt".into()]); // Matroska has no mov_text
        }
        enc.args([format!("-c:a:{n}"), "libopus".into(), format!("-b:a:{n}"), "160k".into()]);
        enc.args([format!("-metadata:s:a:{n}"), format!("language={}", lang.iso3)]);
        enc.args([format!("-metadata:s:a:{n}"), format!("title={} (Anuvox dub)", lang.name)]);
        enc.args([format!("-disposition:a:{n}"), "0".into()]);
        let mut encoder = enc.args(["-f", "matroska"]).arg(tmp.path()).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(errors.try_clone()?).spawn()?;

        let piped = pump(decoder.stdout.take().context("no decoder output")?, encoder.stdin.take().context("no encoder input")?, &mut mixer, stop);
        if stop.load(Relaxed) {
            decoder.kill().ok();
            encoder.kill().ok();
        }
        let (d, e) = (decoder.wait()?, encoder.wait()?);
        if piped.is_err() || !d.success() || !e.success() {
            let (mut f, mut text) = (errors, String::new());
            f.seek(SeekFrom::Start(0))?;
            f.read_to_string(&mut text).ok();
            bail!("writing the dubbed copy failed: {}", if text.trim().is_empty() { format!("{piped:?}") } else { text.trim().to_string() });
        }
        tmp.persist(out)?;
        Ok(())
    }
}

/// Streams the original through the mixer, then pads with silence until the last clip ends.
fn pump(mut from: impl Read, mut to: impl Write, mixer: &mut Mixer, stop: &AtomicBool) -> std::io::Result<()> {
    const FRAMES: usize = 4096;
    let mut bytes = vec![0u8; FRAMES * 8];
    let mut block = vec![0f32; FRAMES * 2];
    loop {
        if stop.load(Relaxed) {
            return Err(std::io::Error::other("stopped"));
        }
        let mut got = 0;
        while got < bytes.len() {
            match from.read(&mut bytes[got..])? {
                0 => break,
                k => got += k,
            }
        }
        if got < bytes.len() {
            if got == 0 && mixer.pos() >= mixer.end() {
                return to.flush();
            }
            bytes[got..].fill(0);
            let tail = (mixer.end().saturating_sub(mixer.pos()) as usize).min(FRAMES);
            got = got.max(tail * 8);
        }
        let frames = got / 8;
        for (s, b) in block.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *s = f32::from_le_bytes(*b);
        }
        mixer.process(&mut block[..frames * 2]);
        for (s, b) in block[..frames * 2].iter().zip(bytes.as_chunks_mut::<4>().0) {
            *b = s.to_le_bytes();
        }
        to.write_all(&bytes[..frames * 8])?;
    }
}

/// Plays a clip `rate` times faster without changing its pitch.
pub fn faster(from: &Path, to: &Path, rate: f64) -> Result<()> {
    let dir = to.parent().context("clip path has no directory")?;
    let tmp = tempfile::Builder::new().suffix(".wav").tempfile_in(dir)?;
    run(crate::start::program("ffmpeg")
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(input(from))
        .args(["-af", &format!("atempo={rate:.4}"), "-c:a", "pcm_s16le"])
        .arg(tmp.path()))?;
    tmp.persist(to)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Audio, mix::Clip};

    /// First sound in a track, in seconds from the media's time zero.
    fn first_sound(file: &Path, track: usize) -> f64 {
        let args = ["-map", &format!("0:a:{track}"), "-af", FROM_ZERO, "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1"].map(String::from);
        let pcm = run(Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(input(file)).args(args)).unwrap();
        pcm.as_chunks::<2>().0.iter().position(|b| i16::from_le_bytes(*b).unsigned_abs() > 1500).unwrap() as f64 / 8000.0
    }

    #[test]
    fn audio_that_starts_late_stays_in_time_for_recognition_and_in_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("late.mkv");
        run(Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=64x64:r=10:d=6", "-itsoffset", "1.5", "-f", "lavfi", "-i", "sine=f=400:d=3"])
            .args(["-map", "0", "-map", "1", "-c:a", "flac"])
            .arg(input(&file)))
        .unwrap();
        let media = Media::open(&file).unwrap();
        let wav = dir.path().join("a.wav");
        media.extract_speech(0.0, media.seconds, &wav).unwrap();
        assert!((first_sound(&wav, 0) - 1.5).abs() < 0.02, "recognition hears it at {}", first_sound(&wav, 0));

        // A stretch out of the middle is on the same clock, and as long as asked for in any case.
        let stretch = |from: f64, to: f64| {
            media.extract_speech(from, to, &wav).unwrap();
            let audio = crate::wav::read(&wav).unwrap();
            assert!((audio.seconds() - (to - from)).abs() < 0.002, "{from} to {to} is {} s", audio.seconds());
            audio.samples.iter().position(|s| s.abs() > 0.05).map(|n| from + n as f64 / 16_000.0)
        };
        assert!((stretch(1.0, 4.0).unwrap() - 1.5).abs() < 0.02);
        assert!((stretch(2.5, 6.0).unwrap() - 2.5).abs() < 0.02);
        assert_eq!((stretch(5.0, 6.0), stretch(0.0, 1.0)), (None, None), "silence where the track has nothing");

        let out = media.dubbed_path();
        media.write_dubbed(&out, crate::lang::target("en").unwrap(), Mixer::new(vec![], 0.15), &AtomicBool::new(false)).unwrap();
        let (original, added) = (first_sound(&out, 0), first_sound(&out, 1));
        assert!((original - added).abs() < 0.02 && (original - 1.5).abs() < 0.02, "original {original}, added {added}");
    }

    #[test]
    fn a_copy_holds_made_subtitles_and_the_film_stays_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let film = dir.path().join("film.mp4");
        run(Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=64x64:r=10:d=4", "-f", "lavfi", "-i", "sine=f=400:d=4", "-c:v", "mpeg4", "-c:a", "aac"])
            .arg(input(&film)))
        .unwrap();
        let before = std::fs::read(&film).unwrap();
        let media = Media::open(&film).unwrap();
        let line = crate::Line { id: 1, start: 1.0, end: 2.0, text: "হ্যাঁ".into(), speaker: None };
        let files: Vec<_> = ["bn", "en"].map(|l| (dir.path().join(format!("a.{l}.srt")), crate::lang::target(l).unwrap())).into();
        files.iter().for_each(|(f, _)| std::fs::write(f, crate::srt::write(std::slice::from_ref(&line))).unwrap());
        let out = media.dubbed_path();
        media.write_subtitled(&out, &files, &AtomicBool::new(false)).unwrap();
        let copy = Media::open(&out).unwrap();
        assert_eq!(copy.subtitles.iter().map(|s| s.language.clone().unwrap_or_default()).collect::<Vec<_>>(), ["ben", "eng"]);
        assert_eq!((copy.audio_tracks, std::fs::read(&film).unwrap() == before), (1, true));
        assert!(media.write_subtitled(&dir.path().join("b.mkv"), &files, &AtomicBool::new(true)).is_err());
        assert!(media.write_subtitled(&dir.path().join("b.mkv"), &[], &AtomicBool::new(false)).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 4, "nothing half written is left");
    }

    #[test]
    fn a_site_that_says_nothing_gives_way_to_the_fetched_file() {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("sound.flac");
        run(Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "sine=f=400:d=4"]).arg(input(&sound))).unwrap();
        // A site that takes the question and never answers.
        let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/sound", site.local_addr().unwrap());
        let o = crate::online::Online { key: "url:x".into(), seconds: 4.0, sound: Some((address, "flac".into())), sound_seekable: true, ..Default::default() };
        let media = Media::online(&o, dir.path());
        std::fs::write(media.fetch_mark(), b"").unwrap();
        let (to, mark) = (media.path.clone(), media.fetch_mark());
        let fetch = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(1));
            std::fs::copy(&sound, &to).unwrap();
            std::fs::remove_file(mark).unwrap();
        });
        let (wav, began) = (dir.path().join("a.wav"), std::time::Instant::now());
        media.extract_speech(1.0, 3.0, &wav).unwrap();
        assert!(began.elapsed().as_secs_f64() < 3.0, "read after {:?}", began.elapsed());
        assert!((crate::wav::read(&wav).unwrap().seconds() - 2.0).abs() < 0.002);
        fetch.join().unwrap();
        drop(site);
    }

    #[test]
    fn pump_keeps_the_original_length_and_extends_for_a_late_clip() {
        let original = vec![0u8; 10_000 * 8];
        let run = |clip_at: f64| {
            let mut m = Mixer::new(vec![Clip::new(clip_at, &Audio { rate: RATE, samples: vec![0.5; 480] })], 0.2);
            let mut out = Vec::new();
            pump(&original[..], &mut out, &mut m, &AtomicBool::new(false)).unwrap();
            out.len() / 8
        };
        assert_eq!(run(0.1), 10_000);
        assert_eq!(run(0.5), 24_480, "the last line is never cut off");
    }
}
