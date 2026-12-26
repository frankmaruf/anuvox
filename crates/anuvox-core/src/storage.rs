//! What Anuvox keeps on this computer: how much of what, where it is, and how to be rid of it,
//! each kind by itself (FR-CACHE-003). Settings, keys, models and programs are not touched here,
//! and never a film.

use crate::{
    cache::{self, Cache},
    config::Dirs,
    online,
};
use anyhow::Result;
use rusqlite::Connection;
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// A kind of thing that is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kept {
    /// The voices of dubs. They are played beside the film, and are never written into it.
    DubSound,
    /// Subtitles Anuvox has made.
    Subtitles,
    /// What was heard in films, and its translation.
    Words,
    /// Made again by itself whenever it is wanted.
    Cache,
    /// Questions to the assistant and its answers.
    Conversations,
}

impl Kept {
    pub const ALL: [Kept; 5] = [Kept::DubSound, Kept::Subtitles, Kept::Words, Kept::Cache, Kept::Conversations];

    pub fn name(self) -> &'static str {
        match self {
            Kept::DubSound => "dubs",
            Kept::Subtitles => "subtitles",
            Kept::Words => "words",
            Kept::Cache => "cache",
            Kept::Conversations => "conversations",
        }
    }

    pub fn from_name(name: &str) -> Option<Kept> {
        Kept::ALL.into_iter().find(|k| k.name() == name)
    }

    /// Its folder; what is in the database lies beside everything else.
    pub fn folder(self, dirs: &Dirs) -> PathBuf {
        match self {
            Kept::DubSound => dirs.data.join("clips"),
            Kept::Subtitles => made_subtitles(dirs),
            Kept::Words | Kept::Conversations => dirs.data.clone(),
            Kept::Cache => dirs.cache.clone(),
        }
    }
}

/// Where the subtitles are that Anuvox has made.
pub fn made_subtitles(dirs: &Dirs) -> PathBuf {
    dirs.data.join(crate::captions::FOLDER)
}

/// How much there is of a kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Amount {
    pub bytes: u64,
    /// Dubs, files, films or conversations.
    pub count: usize,
}

/// The film that is open. What it needs at this moment stays.
#[derive(Clone, Debug, Default)]
pub struct Open {
    pub key: String,
}

/// Folders whose content is fetched or made again by itself. The rest of the data folder,
/// such as models and Anuvox's own yt-dlp, is not among them on purpose.
fn cache_folders(dirs: &Dirs) -> [PathBuf; 3] {
    [dirs.cache.join("stills"), dirs.data.join("online"), dirs.data.join("subtitles")]
}

fn files(folder: &Path) -> usize {
    std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.path().is_file()).count()
}

fn database(dirs: &Dirs) -> PathBuf {
    dirs.data.join("anuvox.db")
}

fn number(db: &Connection, question: &str) -> Result<u64> {
    Ok(db.query_row(question, [], |r| r.get::<_, Option<i64>>(0))?.unwrap_or(0).max(0) as u64)
}

/// Counts everything of a kind. Large folders take a moment: not for the window's thread.
pub fn amount(dirs: &Dirs, kind: Kept) -> Result<Amount> {
    let db = || cache::database(&database(dirs));
    Ok(match kind {
        Kept::DubSound => Amount { bytes: cache::sound_bytes(&kind.folder(dirs)), count: number(&db()?, "SELECT COUNT(*) FROM dub")? as usize },
        Kept::Subtitles => Amount { bytes: cache::sound_bytes(&kind.folder(dirs)), count: files(&kind.folder(dirs)) },
        Kept::Words => {
            let db = db()?;
            let bytes = number(&db, "SELECT (SELECT SUM(LENGTH(CAST(lines AS BLOB))) FROM transcript)")? + number(&db, "SELECT SUM(LENGTH(CAST(text AS BLOB))) FROM translation")?;
            Amount { bytes, count: number(&db, "SELECT COUNT(DISTINCT media) FROM transcript")? as usize }
        }
        Kept::Cache => Amount { bytes: cache_folders(dirs).iter().map(|f| cache::sound_bytes(f)).sum(), count: cache_folders(dirs).iter().map(|f| files(f)).sum() },
        Kept::Conversations => {
            let db = db()?;
            Amount { bytes: number(&db, "SELECT SUM(LENGTH(CAST(data AS BLOB))) FROM conversation")?, count: number(&db, "SELECT COUNT(*) FROM conversation")? as usize }
        }
    })
}

/// Everything in Anuvox's own folders, models and all.
pub fn all_bytes(dirs: &Dirs) -> u64 {
    cache::sound_bytes(&dirs.data) + cache::sound_bytes(&dirs.cache)
}

/// Removes everything of a kind but what the open film needs now. Says how many bytes that was.
pub fn clear(dirs: &Dirs, kind: Kept, open: &Open) -> Result<u64> {
    let before = amount(dirs, kind)?.bytes;
    match kind {
        Kept::DubSound => {
            let spare: Vec<String> = Some(open.key.clone()).filter(|k| !k.is_empty()).into_iter().collect();
            Cache::open(&database(dirs), &kind.folder(dirs))?.trim(0, &spare, Duration::from_secs(600))?;
        }
        Kept::Subtitles => remove_files(&kind.folder(dirs), |_| false),
        Kept::Words => {
            let db = cache::database(&database(dirs))?;
            // What was found out about films on the way goes as well. What the user said of a
            // film ("spoken …") and the window's size are no words of a film.
            db.execute_batch(
                "DELETE FROM translation; DELETE FROM transcript;
                 DELETE FROM memory WHERE name LIKE 'terms %' OR name LIKE 'who %' OR name LIKE 'fit %' OR name LIKE 'cast %'
                    OR name LIKE 'borders %' OR name LIKE 'language %' OR name LIKE 'online %';",
            )?;
            shrink(&db);
        }
        Kept::Cache => {
            // The sound of a film from the internet may be on its way or being read.
            let own = online::file_stem(&open.key);
            let busy = |p: &Path| {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let fresh = p.metadata().and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < Duration::from_secs(600));
                !open.key.is_empty() && name.starts_with(&own) || fresh
            };
            let [stills, online, subtitles] = cache_folders(dirs);
            remove_files(&stills, |_| false);
            remove_files(&online, busy);
            remove_files(&subtitles, busy);
        }
        Kept::Conversations => {
            let db = cache::database(&database(dirs))?;
            db.execute("DELETE FROM conversation WHERE key <> ?", [&open.key])?;
            shrink(&db);
            let folder = dirs.cache.join("assistant");
            let own = assistant_folder(dirs, &open.key);
            for e in std::fs::read_dir(&folder).into_iter().flatten().flatten().filter(|e| e.path() != own) {
                std::fs::remove_dir_all(e.path()).ok();
            }
        }
    }
    Ok(before.saturating_sub(amount(dirs, kind)?.bytes))
}

/// The folder a Claude Code process works in for a film, with the film's transcript.
pub fn assistant_folder(dirs: &Dirs, key: &str) -> PathBuf {
    dirs.cache.join("assistant").join(&blake3::hash(key.as_bytes()).to_hex()[..16])
}

/// The database gives back the room of what was deleted. While somebody else writes to it that
/// is not possible, and it does so the next time.
fn shrink(db: &Connection) {
    if let Err(e) = db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);") {
        tracing::info!("the database keeps its size for now: {e}");
    }
}

/// Files directly in this folder, never what they may point to, and no folders.
fn remove_files(folder: &Path, stays: impl Fn(&Path) -> bool) {
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| !t.is_dir()) && !stays(&e.path()) {
            std::fs::remove_file(e.path()).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Line,
        chat::Conversation,
        library::{Item, Library},
    };

    fn put(path: PathBuf, old: bool) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "0123456789").unwrap();
        if old {
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        }
    }

    #[test]
    fn each_kind_goes_alone_and_nothing_else_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = Dirs { config: dir.path().join("c"), data: dir.path().join("d"), cache: dir.path().join("k") };
        let c = Cache::open(&database(&dirs), &dirs.data.join("clips")).unwrap();
        let line = Line { id: 1, start: 0.0, end: 1.0, text: "はい".into(), speaker: None };
        c.save_transcript("t", "film", "ja", &[line]).unwrap();
        c.save_translations("t", "e", "bn", &[(1, "হ্যাঁ".into())], false).unwrap();
        ["borders film x", "terms film bn", "spoken film/0", "window"].iter().for_each(|n| c.keep(n, &1).unwrap());
        let l = Library::open(&database(&dirs)).unwrap();
        l.save_item(&Item { key: "film".into(), ..Default::default() }).unwrap();
        let said: Conversation = serde_json::from_value(serde_json::json!({ "said": [{ "role": "user", "text": "Who?", "at": 0 }] })).unwrap();
        ["film", "other"].iter().for_each(|k| l.save_conversation(k, &said).unwrap());
        let d = &dirs.data;
        for (p, old) in [
            ("online/a.m4a", true),
            ("online/b.m4a", false),
            ("subtitles/s.ass", true),
            ("made-subtitles/x.bn.srt", true),
            ("models/m.bin", true),
            ("bin/yt-dlp", true),
            ("clips/ab/old.wav", true),
        ] {
            put(d.join(p), old);
        }
        std::fs::File::options().write(true).open(d.join("clips/ab/old.wav")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(2 * 86_400)).unwrap();
        put(dirs.cache.join("stills/a.jpg"), true);
        put(assistant_folder(&dirs, "film").join("transcript.txt"), true);
        put(assistant_folder(&dirs, "other").join("transcript.txt"), true);
        let how_many = || Kept::ALL.map(|k| amount(&dirs, k).unwrap().count);
        assert_eq!(how_many(), [0, 1, 1, 4, 2]);
        let open = Open { key: "film".into() };

        assert_eq!(clear(&dirs, Kept::Cache, &open).unwrap(), 30);
        assert_eq!(how_many(), [0, 1, 1, 1, 2], "what is being fetched stays");
        assert_eq!(clear(&dirs, Kept::DubSound, &open).unwrap(), 10);
        assert_eq!(clear(&dirs, Kept::Subtitles, &open).unwrap(), 10);
        assert!(clear(&dirs, Kept::Words, &open).unwrap() > 10);
        assert_eq!(how_many(), [0, 0, 0, 1, 2]);
        let left = ["borders film x", "terms film bn", "spoken film/0", "window"].map(|n| c.recall::<i32>(n).unwrap().is_some());
        assert_eq!(left, [false, false, true, true], "what the user has said and the window stay");
        clear(&dirs, Kept::Conversations, &open).unwrap();
        assert_eq!((how_many()[4], assistant_folder(&dirs, "film").exists(), assistant_folder(&dirs, "other").exists()), (1, true, false));
        assert_eq!(l.recent(9).unwrap().len(), 1, "the history is another matter");
        assert!(d.join("models/m.bin").exists() && d.join("bin/yt-dlp").exists(), "models and programs are no cache");
    }

    #[test]
    fn names_lead_back() {
        assert!(Kept::ALL.into_iter().all(|k| Kept::from_name(k.name()) == Some(k)));
    }
}
