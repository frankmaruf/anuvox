//! Models Anuvox can download (FR-ENG-006): a catalogue in `presets/models.toml`, each file
//! with its size and checksum, kept in one models folder and removable again. Only models are
//! fetched, never programs. A download that stops goes on where it stopped next time; a file
//! is put in place only once its checksum is right.

use crate::config::Dirs;
use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Room left on the disk after a download, so that the rest of the computer goes on working.
const SPARE: u64 = 500 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Recognition,
    Voice,
    Speakers,
    Translation,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub role: Role,
    pub title: String,
    pub about: String,
    pub license: String,
    /// Further arguments for the server of a model on this computer.
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(rename = "file")]
    pub files: Vec<File>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    /// Inside the models folder.
    pub path: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// A download was stopped on purpose; what came so far is kept to go on with.
#[derive(Debug)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the download was stopped; it goes on from there next time")
    }
}

impl std::error::Error for Stopped {}

/// The models that can be downloaded.
pub fn catalogue() -> Vec<Entry> {
    #[derive(Deserialize)]
    struct Catalogue {
        model: Vec<Entry>,
    }
    parse(include_str!("../presets/models.toml")).map(|c: Catalogue| c.model).unwrap_or_default()
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    Ok(toml::from_str(text)?)
}

/// Where models are kept.
pub fn folder(dirs: &Dirs) -> PathBuf {
    dirs.data.join("models")
}

/// A path of the catalogue inside the models folder; nothing that leads out of it.
fn inside(dirs: &Dirs, path: &str) -> Result<PathBuf> {
    let p = Path::new(path);
    if p.as_os_str().is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("'{path}' is not a place inside the models folder");
    }
    Ok(folder(dirs).join(p))
}

impl Entry {
    /// Its files, each once.
    fn unique_files(&self) -> Vec<&File> {
        let mut seen = Vec::<&File>::new();
        for f in &self.files {
            if !seen.iter().any(|s| s.path == f.path) {
                seen.push(f);
            }
        }
        seen
    }

    /// Bytes on the disk once downloaded.
    pub fn size(&self) -> u64 {
        self.unique_files().iter().map(|f| f.size).sum()
    }

    /// Every file is there, at its size.
    pub fn present(&self, dirs: &Dirs) -> bool {
        self.unique_files().iter().all(|f| has(dirs, f))
    }

    /// Bytes still to download.
    pub fn missing(&self, dirs: &Dirs) -> u64 {
        self.unique_files().iter().filter(|f| !has(dirs, f)).map(|f| f.size).sum()
    }

    /// The file a setting names: the first, which the rest go with.
    pub fn main_file(&self) -> &str {
        self.files.first().map_or("", |f| f.path.as_str())
    }
}

fn has(dirs: &Dirs, f: &File) -> bool {
    inside(dirs, &f.path).ok().and_then(|p| std::fs::metadata(p).ok()).is_some_and(|m| m.is_file() && m.len() == f.size)
}

/// The language models in the models folder (`llm/`), for the model on this computer to use:
/// downloaded or put there by hand. Paths inside the models folder, as the settings take them.
pub fn local_models(dirs: &Dirs) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(folder(dirs).join("llm")) else { return vec![] };
    let mut found: Vec<String> = read
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        // Parts of a model that are not models themselves: pictures and guessing ahead.
        .filter(|n| n.ends_with(".gguf") && !n.starts_with("mmproj") && !n.starts_with("mtp-"))
        .map(|n| format!("llm/{n}"))
        .collect();
    found.sort();
    found
}

/// Further arguments the catalogue gives for the server of this model file.
pub fn server_args(dirs: &Dirs, model: &Path) -> Vec<String> {
    catalogue().into_iter().find(|e| e.role == Role::Translation && e.files.iter().any(|f| inside(dirs, &f.path).is_ok_and(|p| p == model))).map(|e| e.args).unwrap_or_default()
}

/// Free bytes on the disk that holds `path` (or the nearest folder above it that exists).
pub fn free_space(path: &Path) -> Option<u64> {
    let mut at = path;
    while !at.exists() {
        at = at.parent()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(at.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: a valid, NUL-terminated path and a statvfs to fill.
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
            return None;
        }
        Some(s.f_bavail as u64 * s.f_frsize as u64)
    }
    #[cfg(not(unix))]
    None
}

/// Downloads what is missing of a model. `progress` gets the bytes so far and in all; `stop`
/// ends it, keeping what came to go on with next time.
pub async fn download(dirs: &Dirs, entry: &Entry, progress: &(dyn Fn(u64, u64) + Send + Sync), stop: &AtomicBool) -> Result<()> {
    let missing: Vec<&File> = entry.unique_files().into_iter().filter(|f| !has(dirs, f)).collect();
    let total: u64 = missing.iter().map(|f| f.size).sum();
    let partly: u64 = missing.iter().filter_map(|f| inside(dirs, &format!("{}.part", f.path)).ok()).filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
    if let Some(free) = free_space(&folder(dirs)) {
        let needed = total.saturating_sub(partly) + SPARE;
        if free < needed {
            bail!("{} needs {} on the disk, and {} is free", entry.title, gigabytes(needed), gigabytes(free));
        }
    }
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(30)).read_timeout(Duration::from_secs(60)).build()?;
    let mut done = 0;
    for f in missing {
        fetch(&http, dirs, f, done, total, progress, stop).await.with_context(|| format!("{} could not be downloaded", entry.title))?;
        done += f.size;
    }
    Ok(())
}

/// "4.6 GB", "574 MB".
pub fn gigabytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 { format!("{:.1} GB", bytes as f64 / 1e9) } else { format!("{} MB", (bytes as f64 / 1e6).round().max(1.0)) }
}

async fn fetch(http: &reqwest::Client, dirs: &Dirs, f: &File, before: u64, total: u64, progress: &(dyn Fn(u64, u64) + Send + Sync), stop: &AtomicBool) -> Result<()> {
    use futures_util::StreamExt;
    use sha2::Digest;
    let to = inside(dirs, &f.path)?;
    let part = inside(dirs, &format!("{}.part", f.path))?;
    std::fs::create_dir_all(to.parent().context("no folder")?)?;
    let mut have = std::fs::metadata(&part).map_or(0, |m| m.len());
    if have >= f.size {
        std::fs::remove_file(&part).ok();
        have = 0;
    }
    let mut request = http.get(&f.url);
    if have > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let host = f.url.split('/').nth(2).unwrap_or(&f.url).to_string();
    let response = request.send().await.map_err(|e| anyhow!("cannot reach {host} ({e})"))?;
    let mut hash = sha2::Sha256::new();
    let (mut out, mut got) = match response.status().as_u16() {
        206 if have > 0 => {
            // What came before is part of the checksum too.
            let mut old = std::fs::File::open(&part)?;
            let mut buffer = vec![0u8; 1 << 20];
            loop {
                let n = old.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                hash.update(&buffer[..n]);
            }
            (std::fs::OpenOptions::new().append(true).open(&part)?, have)
        }
        200 => (std::fs::File::create(&part)?, 0),
        status => bail!("{host} answered {status}"),
    };
    let mut body = response.bytes_stream();
    while let Some(chunk) = body.next().await {
        if stop.load(Ordering::Relaxed) {
            return Err(Stopped.into());
        }
        let chunk = chunk.map_err(|e| anyhow!("the connection to {host} broke ({e}); it goes on from there next time"))?;
        if got + chunk.len() as u64 > f.size {
            drop(out);
            std::fs::remove_file(&part).ok();
            bail!("{host} sent more than the file's size; what came was thrown away");
        }
        out.write_all(&chunk)?;
        hash.update(&chunk);
        got += chunk.len() as u64;
        progress(before + got, total);
    }
    out.sync_all()?;
    drop(out);
    if got != f.size {
        bail!("only {} of {} came; it goes on from there next time", gigabytes(got), gigabytes(f.size));
    }
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !sum.eq_ignore_ascii_case(&f.sha256) {
        std::fs::remove_file(&part).ok();
        bail!("{} is not the file that was published (its checksum differs); it was thrown away", f.path);
    }
    std::fs::rename(&part, &to)?;
    Ok(())
}

/// Removes a model's files, except those another downloaded model needs too, and what was
/// begun of them. Returns the bytes freed.
pub fn remove(dirs: &Dirs, entry: &Entry) -> Result<u64> {
    let others: Vec<Entry> = catalogue().into_iter().filter(|e| e.id != entry.id && e.present(dirs)).collect();
    let mut freed = 0;
    for f in entry.unique_files() {
        if others.iter().any(|o| o.files.iter().any(|g| g.path == f.path)) {
            continue;
        }
        for p in [inside(dirs, &f.path)?, inside(dirs, &format!("{}.part", f.path))?] {
            if let Ok(m) = std::fs::symlink_metadata(&p) {
                std::fs::remove_file(&p).with_context(|| format!("cannot remove {}", p.display()))?;
                freed += m.len();
            }
        }
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (tempfile::TempDir, Dirs) {
        let t = tempfile::tempdir().unwrap();
        let d = Dirs { config: t.path().join("c"), data: t.path().join("d"), cache: t.path().join("k") };
        (t, d)
    }

    #[test]
    fn the_catalogue_reads_and_every_file_stays_in_the_models_folder() {
        let (_t, d) = dirs();
        let all = catalogue();
        assert!(all.len() >= 6, "{all:?}");
        for e in &all {
            assert!(!e.files.is_empty() && e.size() > 0, "{e:?}");
            for f in &e.files {
                assert!(inside(&d, &f.path).is_ok(), "{}", f.path);
                assert!(f.url.starts_with("https://"), "{}", f.url);
                assert_eq!(f.sha256.len(), 64, "{}", f.path);
            }
        }
        for role in [Role::Recognition, Role::Voice, Role::Speakers, Role::Translation] {
            assert!(all.iter().any(|e| e.role == role), "{role:?}");
        }
        // The settings' usual files are among them.
        let usual = crate::config::Config::default();
        for path in [&usual.asr.model, &usual.asr.vad_model, &usual.omnivoice.model, &usual.omnivoice.codec, &usual.speakers.model] {
            assert!(all.iter().any(|e| e.files.iter().any(|f| Path::new(&f.path) == path)), "{}", path.display());
        }
    }

    #[test]
    fn nothing_leads_out_of_the_models_folder() {
        let (_t, d) = dirs();
        for bad in ["../x", "/etc/passwd", "a/../../b", ""] {
            assert!(inside(&d, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_shared_file_stays_while_another_model_needs_it() {
        let (_t, d) = dirs();
        let all = catalogue();
        let large = all.iter().find(|e| e.id == "whisper-large-v3-turbo").unwrap();
        let small = all.iter().find(|e| e.id == "whisper-small").unwrap();
        // Files of the right size stand in for downloaded ones.
        for f in large.files.iter().chain(&small.files) {
            let p = inside(&d, &f.path).unwrap();
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(&p).unwrap().set_len(f.size).unwrap();
        }
        assert!(large.present(&d) && small.present(&d));
        remove(&d, small).unwrap();
        assert!(!small.present(&d) && large.present(&d), "the voice detection is kept for the large one");
        remove(&d, large).unwrap();
        assert!(!inside(&d, "whisper/ggml-silero-v6.2.0.bin").unwrap().exists());
    }

    #[test]
    fn local_models_are_the_language_models_in_their_folder() {
        let (_t, d) = dirs();
        let llm = folder(&d).join("llm");
        std::fs::create_dir_all(&llm).unwrap();
        for n in ["b.gguf", "a.gguf", "mmproj-a.gguf", "mtp-a.gguf", "notes.txt", "c.gguf.part"] {
            std::fs::write(llm.join(n), "x").unwrap();
        }
        assert_eq!(local_models(&d), ["llm/a.gguf", "llm/b.gguf"]);
        let qwen = catalogue().into_iter().find(|e| !e.args.is_empty()).unwrap();
        assert_eq!(server_args(&d, &folder(&d).join(qwen.main_file())), qwen.args);
        assert!(server_args(&d, &llm.join("a.gguf")).is_empty());
    }
}
