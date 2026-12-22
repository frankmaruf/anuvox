//! The start screen's row of films: what was played last, each with a picture from where it
//! stopped. The pictures lie in the cache folder and go with the history.

use crate::view;
use anuvox_core::{
    cache::{Cache, key},
    config::Dirs,
    library::{Item, Library},
};
use anuvox_player::queue::is_address;
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

const MOST: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub source: String,
    pub title: String,
    pub left: String,
    pub done: f32,
    pub dub: String,
    pub picture: Option<PathBuf>,
}

fn folder(dirs: &Dirs) -> PathBuf {
    dirs.cache.join("stills")
}

/// Calls `show` once with what is there, and once more when missing pictures are made.
pub fn find(dirs: &Dirs, show: impl Fn(Vec<Film>)) -> Result<()> {
    let database = dirs.data.join("anuvox.db");
    let cache = Cache::open(&database, &dirs.data.join("clips"))?;
    // Files that are gone for now, as on a disk that is not plugged in, stay in the history.
    let items = Library::open(&database)?.recent(30)?.into_iter().filter(|i| is_address(&i.source) || Path::new(&i.source).exists());
    let items: Vec<Item> = items.take(MOST).collect();
    let film = |i: &Item| {
        let done = if i.duration > 0.0 && i.resume_at().is_some() { i.position / i.duration } else { 0.0 };
        let left = match i.duration {
            d if d <= 0.0 => String::new(),
            _ if i.finished() => "Watched".into(),
            d => view::left(d - i.position),
        };
        let dub = cache.dubs(&i.key).ok().and_then(|d| d.first().map(|d| view::own_name(&d.dub.target))).unwrap_or_default();
        Film { source: i.source.clone(), title: i.title.clone(), left, done: done as f32, dub, picture: Some(still(dirs, i)).filter(|p| p.exists()) }
    };
    let mut films: Vec<Film> = items.iter().map(film).collect();
    show(films.clone());
    let mut made = false;
    for (f, i) in films.iter_mut().zip(&items).filter(|(f, i)| f.picture.is_none() && !is_address(&i.source)) {
        match make_still(dirs, i) {
            Ok(p) => (f.picture, made) = (Some(p), true),
            Err(e) => tracing::debug!("no picture of {}: {e:#}", i.title),
        }
    }
    if made {
        show(films);
    }
    Ok(())
}

fn moment(i: &Item) -> u64 {
    i.resume_at().unwrap_or(i.duration * 0.1) as u64
}

fn still(dirs: &Dirs, i: &Item) -> PathBuf {
    folder(dirs).join(format!("{}-{}.jpg", key(&[&i.key]), moment(i)))
}

fn make_still(dirs: &Dirs, i: &Item) -> Result<PathBuf> {
    let (folder, file) = (folder(dirs), still(dirs, i));
    std::fs::create_dir_all(&folder)?;
    // The ones from earlier places are of no use any more.
    let own = format!("{}-", key(&[&i.key]));
    for old in std::fs::read_dir(&folder)?.flatten().filter(|f| f.file_name().to_string_lossy().starts_with(&own)) {
        std::fs::remove_file(old.path()).ok();
    }
    let mut c = anuvox_core::start::program("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-y", "-ss", &moment(i).to_string(), "-i", &i.source, "-map", "0:v:0", "-frames:v", "1"]);
    // Twice the size it is shown in, for dense screens.
    c.args(["-vf", "scale=504:284:force_original_aspect_ratio=increase,crop=504:284", "-q:v", "4"]).arg(&file);
    let made = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().context("ffmpeg")?;
    ensure!(made.success() && file.exists(), "ffmpeg made none");
    Ok(file)
}

pub fn forget_pictures(dirs: &Dirs) {
    std::fs::remove_dir_all(folder(dirs)).ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, sync::Mutex};

    #[test]
    fn shows_films_first_and_their_pictures_after() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        let dirs = Dirs { config: at("c"), data: at("d"), cache: at("k") };
        let film = at("film.mkv");
        let args = ["-nostdin", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x240:r=5:d=100", film.to_str().unwrap()];
        assert!(Command::new("ffmpeg").args(args).status().unwrap().success());
        let library = Library::open(&dirs.data.join("anuvox.db")).unwrap();
        let item = Item { key: "a".into(), source: film.to_str().unwrap().into(), title: "film".into(), position: 40.0, duration: 100.0, ..Default::default() };
        library.save_item(&item).unwrap();
        library.save_item(&Item { key: "b".into(), source: "/gone.mkv".into(), ..item.clone() }).unwrap();
        let shown = Mutex::new(Vec::new());
        let look = || find(&dirs, |f| shown.lock().unwrap().push(f)).unwrap();
        look();
        look();
        let shown = shown.into_inner().unwrap();
        assert_eq!((shown.len(), shown[0].len()), (3, 1), "twice with a picture to make, once with it made");
        assert_eq!((shown[0][0].left.as_str(), shown[0][0].done, &shown[0][0].picture), ("1 min left", 0.4, &None));
        assert!(shown[1][0].picture.as_ref().unwrap().exists());
        assert_eq!(shown[2], shown[1]);
        library.save_item(&Item { position: 60.0, ..item }).unwrap();
        find(&dirs, |_| ()).unwrap();
        assert_eq!(std::fs::read_dir(folder(&dirs)).unwrap().count(), 1, "one picture per film");
    }
}
