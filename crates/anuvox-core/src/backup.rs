//! Everything of Anuvox in one file, and back (FR-FUT-003): the settings, the database (history,
//! transcripts, translations, dubs, conversations), the subtitles Anuvox made and the sound of
//! the dubs, as a plain tar file that any computer can open. Models can go along; programs and caches never do. Keys stay
//! in the system's keyring and are not in it.

use crate::config::{Config, Dirs, SCHEMA};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
};

/// What goes along besides the settings and the database.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parts {
    /// The sound of the dubs. Without it their words stay, and the sound is made again when
    /// a dub is played.
    pub dub_sound: bool,
    /// The downloaded models, which can be downloaded again.
    pub models: bool,
}

/// What a backup says about itself, as its first file.
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    made_by: String,
    schema: u32,
    made: u64,
    parts: Parts,
}

const MANIFEST: &str = "anuvox-backup.json";

/// Writes the backup. A file that is there already is not overwritten.
pub fn backup(dirs: &Dirs, to: &Path, parts: Parts) -> Result<u64> {
    if to.exists() {
        bail!("{} is there already", to.display());
    }
    let part = to.with_extension("part");
    let result = write(dirs, &part, parts).and_then(|()| Ok(std::fs::rename(&part, to)?));
    if result.is_err() {
        std::fs::remove_file(&part).ok();
    }
    result?;
    Ok(std::fs::metadata(to)?.len())
}

fn write(dirs: &Dirs, to: &Path, parts: Parts) -> Result<()> {
    let file = std::fs::File::create(to).with_context(|| format!("cannot write {}", to.display()))?;
    let mut tar = tar::Builder::new(std::io::BufWriter::new(file));
    let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let manifest = serde_json::to_vec_pretty(&Manifest { made_by: format!("Anuvox {}", env!("CARGO_PKG_VERSION")), schema: SCHEMA, made, parts })?;
    let mut header = tar::Header::new_gnu();
    header.set_size(manifest.len() as u64);
    header.set_mode(0o644);
    header.set_mtime(made);
    tar.append_data(&mut header, MANIFEST, manifest.as_slice())?;
    let settings = Config::path(dirs);
    if settings.is_file() {
        tar.append_path_with_name(&settings, "config/config.toml")?;
    }
    let database = dirs.data.join("anuvox.db");
    if database.is_file() {
        // A copy as it is at one moment, also while Anuvox writes to it.
        let snapshot = tempfile::Builder::new().prefix("anuvox-backup").suffix(".db").tempfile_in(&dirs.data)?.into_temp_path();
        std::fs::remove_file(&snapshot).ok();
        let db = rusqlite::Connection::open_with_flags(&database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute("VACUUM INTO ?1", [snapshot.to_string_lossy()])?;
        tar.append_path_with_name(&snapshot, "data/anuvox.db")?;
    }
    for (wanted, folder) in [(parts.dub_sound, "clips"), (parts.models, "models"), (true, "made-subtitles")] {
        let at = dirs.data.join(folder);
        if wanted && at.is_dir() {
            tar.append_dir_all(format!("data/{folder}"), &at)?;
        }
    }
    tar.into_inner()?.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}

/// What a restore found and did.
#[derive(Debug)]
pub struct Restored {
    pub parts: Parts,
    pub made_by: String,
    /// Where what was here before went, if anything was.
    pub before: Option<PathBuf>,
}

/// Puts a backup in place. Settings or data that are here already are kept: without `replace`
/// nothing happens, with it they are moved into a folder of their own first.
pub fn restore(dirs: &Dirs, from: &Path, replace: bool) -> Result<Restored> {
    if crate::config::window_open(dirs) {
        bail!("Anuvox is open: close it first, so that nothing writes while the backup is put in place");
    }
    let manifest = manifest(from)?;
    if manifest.schema > SCHEMA {
        bail!("this backup was made by a newer Anuvox ({}); this one knows settings up to schema {SCHEMA}", manifest.made_by);
    }
    let mut here: Vec<PathBuf> = vec![Config::path(dirs), dirs.data.join("anuvox.db")];
    if manifest.parts.dub_sound {
        here.push(dirs.data.join("clips"));
    }
    if manifest.parts.models {
        here.push(dirs.data.join("models"));
    }
    here.push(dirs.data.join("made-subtitles"));
    here.retain(|p| p.exists());
    let before = if here.is_empty() {
        None
    } else if !replace {
        let list: Vec<String> = here.iter().map(|p| p.display().to_string()).collect();
        bail!("there are settings or data here already ({}); restore with --replace to move them aside first", list.join(", "));
    } else {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let aside = dirs.data.join(format!("before-restore-{stamp}"));
        std::fs::create_dir_all(&aside)?;
        for p in &here {
            let name = p.file_name().context("no name")?;
            std::fs::rename(p, aside.join(name)).with_context(|| format!("cannot move {} aside", p.display()))?;
        }
        // The database's journal belongs to the old database.
        for extra in ["anuvox.db-wal", "anuvox.db-shm"] {
            let p = dirs.data.join(extra);
            if p.exists() {
                std::fs::rename(&p, aside.join(extra))?;
            }
        }
        Some(aside)
    };
    let mut tar = tar::Archive::new(std::fs::File::open(from)?);
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if path == Path::new(MANIFEST) {
            continue;
        }
        let Some(to) = destination(dirs, &path) else { bail!("the backup holds something that does not belong to Anuvox: {}", path.display()) };
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match entry.header().entry_type() {
            tar::EntryType::Directory => std::fs::create_dir_all(&to)?,
            tar::EntryType::Regular | tar::EntryType::GNUSparse => drop(entry.unpack(&to)?),
            other => bail!("the backup holds a {other:?} at {}, which Anuvox never writes", path.display()),
        }
    }
    // The settings must be readable, and the database open with this Anuvox.
    Config::load(dirs).context("the restored settings cannot be read")?;
    if dirs.data.join("anuvox.db").is_file() {
        crate::library::Library::open(&dirs.data.join("anuvox.db")).context("the restored database cannot be opened")?;
    }
    Ok(Restored { parts: manifest.parts, made_by: manifest.made_by, before })
}

fn manifest(from: &Path) -> Result<Manifest> {
    let mut tar = tar::Archive::new(std::fs::File::open(from).with_context(|| format!("cannot read {}", from.display()))?);
    let mut first = tar.entries()?.next().context("the file is empty")??;
    if first.path()? != Path::new(MANIFEST) {
        bail!("{} is not a backup of Anuvox", from.display());
    }
    let mut text = String::new();
    first.read_to_string(&mut text)?;
    serde_json::from_str(&text).context("the backup's description cannot be read")
}

/// Where a file of the backup goes: `config/…` into the settings folder, `data/…` into the data
/// folder, nothing anywhere else.
fn destination(dirs: &Dirs, path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    let root = match parts.next()? {
        Component::Normal(n) if n == "config" => &dirs.config,
        Component::Normal(n) if n == "data" => &dirs.data,
        _ => return None,
    };
    let rest: PathBuf = parts.collect();
    (rest.components().all(|c| matches!(c, Component::Normal(_))) && rest.components().next().is_some()).then(|| root.join(rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(root: &Path, name: &str) -> Dirs {
        Dirs { config: root.join(name).join("config"), data: root.join(name).join("data"), cache: root.join(name).join("cache") }
    }

    fn fill(d: &Dirs) {
        std::fs::create_dir_all(&d.config).unwrap();
        std::fs::write(Config::path(d), "schema = 1\n[player]\nresume = false\n").unwrap();
        let library = crate::library::Library::open(&d.data.join("anuvox.db")).unwrap();
        drop(library);
        let db = rusqlite::Connection::open(d.data.join("anuvox.db")).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS note (text TEXT); INSERT INTO note VALUES ('kept');").unwrap();
        // Still open, with the row only in the journal: the backup must have it all the same.
        std::mem::forget(db);
        std::fs::create_dir_all(d.data.join("clips/ab")).unwrap();
        std::fs::write(d.data.join("clips/ab/line.opus"), "sound").unwrap();
        std::fs::create_dir_all(d.data.join("made-subtitles")).unwrap();
        std::fs::write(d.data.join("made-subtitles/film.bn.srt"), "words").unwrap();
        std::fs::create_dir_all(d.data.join("models/llm")).unwrap();
        std::fs::write(d.data.join("models/llm/m.gguf"), "model").unwrap();
        std::fs::create_dir_all(d.data.join("bin")).unwrap();
        std::fs::write(d.data.join("bin/yt-dlp"), "program").unwrap();
    }

    #[test]
    fn everything_comes_back_on_another_computer_but_programs_models_and_keys() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (dirs(t.path(), "old"), dirs(t.path(), "new"));
        fill(&old);
        let file = t.path().join("anuvox.tar");
        backup(&old, &file, Parts { dub_sound: true, models: false }).unwrap();
        assert!(backup(&old, &file, Parts::default()).is_err(), "never over a file");
        let r = restore(&new, &file, false).unwrap();
        assert_eq!((r.parts, r.before.is_none()), (Parts { dub_sound: true, models: false }, true));
        assert!(std::fs::read_to_string(Config::path(&new)).unwrap().contains("resume = false"));
        let note: String = rusqlite::Connection::open(new.data.join("anuvox.db")).unwrap().query_row("SELECT text FROM note", [], |r| r.get(0)).unwrap();
        assert_eq!(note, "kept", "what was only in the journal came along");
        assert_eq!(std::fs::read_to_string(new.data.join("clips/ab/line.opus")).unwrap(), "sound");
        assert!(new.data.join("made-subtitles/film.bn.srt").exists());
        assert!(!new.data.join("models").exists() && !new.data.join("bin").exists());
    }

    #[test]
    fn what_is_there_is_kept_unless_replaced_and_then_moved_aside() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (dirs(t.path(), "old"), dirs(t.path(), "new"));
        fill(&old);
        let file = t.path().join("anuvox.tar");
        backup(&old, &file, Parts::default()).unwrap();
        std::fs::create_dir_all(&new.config).unwrap();
        std::fs::write(Config::path(&new), "schema = 1\n# mine\n").unwrap();
        std::fs::create_dir_all(new.data.join("models")).unwrap();
        std::fs::write(new.data.join("models/keep.bin"), "x").unwrap();
        let e = restore(&new, &file, false).unwrap_err();
        assert!(e.to_string().contains("--replace"), "{e}");
        assert!(std::fs::read_to_string(Config::path(&new)).unwrap().contains("# mine"), "nothing changed");
        let r = restore(&new, &file, true).unwrap();
        let aside = r.before.unwrap();
        assert!(std::fs::read_to_string(aside.join("config.toml")).unwrap().contains("# mine"));
        assert!(std::fs::read_to_string(Config::path(&new)).unwrap().contains("resume = false"));
        assert!(new.data.join("models/keep.bin").exists(), "models that the backup does not hold stay in use");
    }

    #[test]
    fn a_file_that_leads_out_or_is_not_a_backup_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let d = dirs(t.path(), "d");
        let file = t.path().join("bad.tar");
        let mut tar = tar::Builder::new(std::fs::File::create(&file).unwrap());
        let manifest = serde_json::to_vec(&Manifest { made_by: "x".into(), schema: 1, made: 0, parts: Parts::default() }).unwrap();
        let mut h = tar::Header::new_gnu();
        h.set_size(manifest.len() as u64);
        h.set_mode(0o644);
        tar.append_data(&mut h, MANIFEST, manifest.as_slice()).unwrap();
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o644);
        // tar refuses to write "..", so the name is put into the header by hand.
        h.as_old_mut().name[..13].copy_from_slice(b"data/../evil\0");
        h.set_cksum();
        tar.append(&h, &b"x"[..]).unwrap();
        tar.into_inner().unwrap();
        let e = restore(&d, &file, false).unwrap_err();
        assert!(e.to_string().contains("does not belong to Anuvox"), "{e}");
        assert!(!t.path().join("d/evil").exists());
        std::fs::write(t.path().join("plain.tar"), "not a tar").unwrap();
        assert!(restore(&d, &t.path().join("plain.tar"), false).is_err());
        for bad in ["config/../x", "/etc/passwd", "other/x", "data"] {
            assert!(destination(&d, Path::new(bad)).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_backup_from_a_newer_anuvox_is_not_put_in_place() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("new.tar");
        let mut tar = tar::Builder::new(std::fs::File::create(&file).unwrap());
        let manifest = serde_json::to_vec(&Manifest { made_by: "Anuvox 9".into(), schema: SCHEMA + 1, made: 0, parts: Parts::default() }).unwrap();
        let mut h = tar::Header::new_gnu();
        h.set_size(manifest.len() as u64);
        h.set_mode(0o644);
        tar.append_data(&mut h, MANIFEST, manifest.as_slice()).unwrap();
        tar.into_inner().unwrap();
        let e = restore(&dirs(t.path(), "d"), &file, false).unwrap_err();
        assert!(e.to_string().contains("newer Anuvox"), "{e}");
    }
}
