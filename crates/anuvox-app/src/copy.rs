//! Writes a copy of the film with the dub as one more sound track, or with the subtitles
//! Anuvox made, for other players (FR-DUB-010). The film itself is only read.

use anuvox_core::{
    cache::Cache,
    captions,
    config::{Config, Dirs},
    lang,
    media::Media,
    mix::{Clip, Mixer},
    models,
};
use anyhow::{Context, Result, bail};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

/// What the copy has more than the film.
pub enum With {
    /// The whole dub in this language.
    Dub(String),
    /// These files, as [`captions`] names them.
    Subtitles(Vec<PathBuf>),
}

struct Running {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

thread_local! {
    static RUNNING: RefCell<Option<Running>> = RefCell::default();
}

/// Starts in the background; `say` gets the result. One at a time.
pub fn start(dirs: &Dirs, film: PathBuf, with: With, say: impl Fn(String) + Send + 'static) {
    if RUNNING.with_borrow(|r| r.as_ref().is_some_and(|r| !r.thread.is_finished())) {
        return say("A copy is being written already".into());
    }
    say(match &with {
        With::Dub(_) => "Writing a copy of the film with the dub. That can take some minutes".into(),
        With::Subtitles(_) => "Writing a copy of the film with the subtitles".to_string(),
    });
    let (stop, dirs) = (Arc::new(AtomicBool::new(false)), dirs.clone());
    let stopped = stop.clone();
    let thread = std::thread::spawn(move || {
        let result = write(&dirs, &film, &with, &stopped);
        if !stopped.load(Ordering::Relaxed) {
            say(match result {
                Ok(p) => format!("Saved {}", p.display()),
                Err(e) => format!("No copy was written: {e:#}"),
            });
        }
    });
    RUNNING.set(Some(Running { stop, thread }));
}

/// Before the program ends: an unfinished copy is taken away again.
pub fn end() {
    if let Some(r) = RUNNING.take() {
        r.stop.store(true, Ordering::Relaxed);
        r.thread.join().ok();
    }
}

fn write(dirs: &Dirs, film: &Path, with: &With, stop: &AtomicBool) -> Result<PathBuf> {
    let mut media = Media::open(film)?;
    let (needed, there) = (film.metadata()?.len(), models::free_space(film));
    if there.is_some_and(|t| t < needed + needed / 20 + 50_000_000) {
        bail!("the copy needs {} beside the film, and {} are free", models::gigabytes(needed), models::gigabytes(there.unwrap_or(0)));
    }
    let language = match with {
        With::Dub(l) => l.as_str(),
        With::Subtitles(files) => {
            let files: Vec<_> = files.iter().filter_map(|f| Some((f.clone(), captions::language_of(f)?))).collect();
            let out = free(&media.dubbed_path()).context("no free name")?;
            media.write_subtitled(&out, &files, stop)?;
            return Ok(out);
        }
    };
    let cache = Cache::open(&dirs.data.join("anuvox.db"), &dirs.data.join("clips"))?;
    let dub = cache.dubs(&media.id)?.into_iter().map(|d| d.dub).find(|d| d.target == language && d.ready.is_none()).context("this film has no whole dub")?;
    let clips = dub.clips(cache.clips())?.iter().map(|(at, a)| Clip::new(*at, a)).collect();
    media = media.with_track(dub.track);
    let first = media.dubbed_path();
    let out = free(&first).context("no free name")?;
    let level = Config::load(dirs).unwrap_or_default().dub.duck_level;
    media.write_dubbed(&out, lang::target(language)?, Mixer::new(clips, level), stop)?;
    Ok(out)
}

/// A name that is not taken: nothing is ever overwritten.
fn free(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    (1..1000).map(|n| if n == 1 { path.to_path_buf() } else { path.with_file_name(format!("{stem} {n}.mkv")) }).find(|p| !p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_takes_a_name_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.anuvox.mkv");
        assert_eq!(free(&path).unwrap(), path);
        std::fs::write(&path, "x").unwrap();
        assert_eq!(free(&path).unwrap(), dir.path().join("film.anuvox 2.mkv"));
    }
}
