//! Results of earlier work: transcripts, translations and clips. Everything is stored as
//! soon as it exists, so an interrupted run continues where it stopped.

use crate::{Line, prepare::Dub};
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Each entry upgrades the database by one version.
pub(crate) const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE transcript (key TEXT PRIMARY KEY, media TEXT NOT NULL, lang TEXT NOT NULL, lines TEXT NOT NULL);
    CREATE TABLE translation (transcript TEXT NOT NULL, engine TEXT NOT NULL, target TEXT NOT NULL, line INTEGER NOT NULL,
        text TEXT NOT NULL, shortened INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (transcript, engine, target, line));
    CREATE TABLE dub (media TEXT NOT NULL, target TEXT NOT NULL, made INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (media, target));
",
    "ALTER TABLE transcript ADD COLUMN level REAL;",
    // Dubs made with other voices or translators stand side by side. Earlier rows held absolute
    // paths; running prepare again rebuilds them from the stored clips.
    "DROP TABLE dub;
     CREATE TABLE dub (id INTEGER PRIMARY KEY, media TEXT NOT NULL, target TEXT NOT NULL, made_with TEXT NOT NULL,
        made INTEGER NOT NULL, data TEXT NOT NULL, UNIQUE (media, target, made_with));",
    // From here on, migrations only add: nothing a user has is dropped again.
    "CREATE TABLE item (key TEXT PRIMARY KEY, source TEXT NOT NULL, title TEXT NOT NULL, position REAL NOT NULL, duration REAL NOT NULL,
        speed REAL NOT NULL, audio INTEGER, subtitle INTEGER, audio_delay REAL NOT NULL, subtitle_delay REAL NOT NULL, sound TEXT, seen REAL NOT NULL);
     CREATE TABLE output (name TEXT PRIMARY KEY, volume REAL NOT NULL, delay REAL NOT NULL);
     CREATE TABLE player_session (id INTEGER PRIMARY KEY CHECK (id = 1), data TEXT NOT NULL);",
    "ALTER TABLE item ADD COLUMN added TEXT NOT NULL DEFAULT '[]';",
    "CREATE TABLE memory (name TEXT PRIMARY KEY, data TEXT NOT NULL);",
    // When a dub was last heard, so that the least used gives up its sound first.
    "ALTER TABLE dub ADD COLUMN used INTEGER;",
    // The quality chosen for a film from the internet.
    "ALTER TABLE item ADD COLUMN quality TEXT;",
    // The sound booster and clear speech of each output. A volume above 100 % was mpv's own
    // boost, which clipped; it becomes as loud a booster (see Output::booster).
    "ALTER TABLE output ADD COLUMN booster REAL NOT NULL DEFAULT 100;
     ALTER TABLE output ADD COLUMN clear_speech INTEGER NOT NULL DEFAULT 0;
     UPDATE output SET booster = MIN(400, 100 * (volume / 100) * (volume / 100)), volume = 100 WHERE volume > 100;",
    // What was said with the assistant about each film, as JSON (see chat::Conversation).
    "CREATE TABLE conversation (key TEXT PRIMARY KEY, data TEXT NOT NULL);",
];

pub struct Cache {
    db: Connection,
    clips: PathBuf,
}

/// What [`Cache::trim`] removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trimmed {
    pub dubs: usize,
    pub bytes: u64,
}

/// The clip files a dub plays, and the natural ones its faster copies were made from.
fn sounds(dub: &Dub) -> HashSet<String> {
    let mut out = HashSet::new();
    for c in dub.lines.iter().filter_map(|l| l.clip.as_ref()) {
        out.insert(c.clone());
        // "ab/key.x1180.wav" was made from "ab/key.wav".
        if let Some((natural, rate)) = c.strip_suffix(".wav").and_then(|s| s.rsplit_once(".x"))
            && rate.len() == 4
            && rate.chars().all(|ch| ch.is_ascii_digit())
        {
            out.insert(format!("{natural}.wav"));
        }
    }
    out
}

/// Bytes in a folder of clips, without opening the database.
pub fn sound_bytes(clips: &Path) -> u64 {
    files(clips).iter().map(|(_, size, _)| size).sum()
}

/// Every file under a folder: its path inside, size, and when it was last changed.
fn files(folder: &Path) -> Vec<(String, u64, SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![folder.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                todo.push(e.path());
            } else if let Ok(inside) = e.path().strip_prefix(folder) {
                out.push((inside.to_string_lossy().replace('\\', "/"), meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Translation {
    pub text: String,
    /// Already shortened once to fit its time; it is not shortened again.
    pub shortened: bool,
}

pub struct StoredDub {
    pub id: i64,
    /// Local date and time.
    pub made: String,
    pub dub: Dub,
}

/// Joins everything that determines a result into one key.
pub fn key(parts: &[&str]) -> String {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().to_hex()[..32].to_string()
}

/// Opens the database, bringing an older one up to date.
pub(crate) fn database(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    migrate(Connection::open(path)?)
}

fn migrate(mut db: Connection) -> Result<Connection> {
    let patience = std::time::Duration::from_secs(10);
    db.busy_timeout(patience)?;
    // The change to this mode does not wait for others by itself, as everything else does.
    let until = std::time::Instant::now() + patience;
    while let Err(e) = db.pragma_update(None, "journal_mode", "WAL") {
        if e.sqlite_error_code() != Some(rusqlite::ErrorCode::DatabaseBusy) || std::time::Instant::now() > until {
            return Err(e.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let version = |db: &Connection| db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).map(|v| v as usize);
    while version(&db)? < MIGRATIONS.len() {
        // Another part of the program may be doing the same. Only one gets through here, and
        // the version counts as it is then.
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let have = version(&tx)?;
        if let Some(sql) = MIGRATIONS.get(have) {
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", have as i64 + 1)?;
        }
        tx.commit()?;
    }
    if version(&db)? > MIGRATIONS.len() {
        bail!("the Anuvox database was written by a newer version");
    }
    Ok(db)
}

pub(crate) fn recall<T: DeserializeOwned>(db: &Connection, name: &str) -> Result<Option<T>> {
    let data = db.query_row("SELECT data FROM memory WHERE name = ?", [name], |r| r.get::<_, String>(0)).optional()?;
    Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
}

pub(crate) fn keep<T: Serialize>(db: &Connection, name: &str, value: &T) -> Result<()> {
    db.execute("INSERT OR REPLACE INTO memory VALUES (?, ?)", params![name, serde_json::to_string(value)?])?;
    Ok(())
}

impl Cache {
    pub fn open(path: &Path, clips: &Path) -> Result<Cache> {
        Ok(Cache { db: database(path)?, clips: clips.into() })
    }

    /// Small things about a film or anything else, by a name of their own.
    pub fn recall<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        recall(&self.db, name)
    }

    pub fn keep<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        keep(&self.db, name, value)
    }

    pub fn transcript(&self, key: &str) -> Result<Option<(String, Vec<Line>)>> {
        let row = self.db.query_row("SELECT lang, lines FROM transcript WHERE key = ?", [key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?;
        row.map(|(lang, lines)| Ok((lang, serde_json::from_str(&lines)?))).transpose()
    }

    pub fn save_transcript(&self, key: &str, media: &str, lang: &str, lines: &[Line]) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO transcript (key, media, lang, lines) VALUES (?, ?, ?, ?)", params![key, media, lang, serde_json::to_string(lines)?])?;
        Ok(())
    }

    /// How loud the media's own speech is, in dB, once it has been measured.
    pub fn speech_level(&self, key: &str) -> Result<Option<f64>> {
        Ok(self.db.query_row("SELECT level FROM transcript WHERE key = ?", [key], |r| r.get(0)).optional()?.flatten())
    }

    pub fn save_speech_level(&self, key: &str, level: f64) -> Result<()> {
        self.db.execute("UPDATE transcript SET level = ? WHERE key = ?", params![level, key])?;
        Ok(())
    }

    pub fn translations(&self, transcript: &str, engine: &str, target: &str) -> Result<HashMap<u32, Translation>> {
        let mut q = self.db.prepare("SELECT line, text, shortened FROM translation WHERE transcript = ? AND engine = ? AND target = ?")?;
        let rows = q.query_map([transcript, engine, target], |r| Ok((r.get(0)?, Translation { text: r.get(1)?, shortened: r.get(2)? })))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn save_translations(&self, transcript: &str, engine: &str, target: &str, rows: &[(u32, String)], shortened: bool) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        for (line, text) in rows {
            tx.execute("INSERT OR REPLACE INTO translation VALUES (?, ?, ?, ?, ?, ?)", params![transcript, engine, target, line, text, shortened])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Where clips are. A dub names its clips relative to this folder, so that everything can
    /// move to another computer or user.
    pub fn clips(&self) -> &Path {
        &self.clips
    }

    /// Another folder for files, beside the clips.
    pub fn folder(&self, name: &str) -> PathBuf {
        self.clips.with_file_name(name)
    }

    pub fn clip_name(key: &str) -> String {
        format!("{}/{key}.wav", &key[..2])
    }

    pub fn save_dub(&self, media: &str, dub: &Dub) -> Result<()> {
        self.db.execute(
            "INSERT INTO dub (media, target, made_with, made, data) VALUES (?, ?, ?, unixepoch(), ?)
             ON CONFLICT DO UPDATE SET made = excluded.made, data = excluded.data",
            params![media, dub.target, dub.made_with, serde_json::to_string(dub)?],
        )?;
        Ok(())
    }

    /// All dubs of a media item, newest first.
    pub fn dubs(&self, media: &str) -> Result<Vec<StoredDub>> {
        let mut q = self.db.prepare("SELECT id, datetime(made, 'unixepoch', 'localtime'), data FROM dub WHERE media = ? ORDER BY made DESC, id DESC")?;
        let rows = q.query_map([media], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?;
        rows.map(|r| r.map_err(Into::into).and_then(|(id, made, data)| Ok(StoredDub { id, made, dub: serde_json::from_str(&data)? }))).collect()
    }

    /// Forgets a dub. Its clips stay: other dubs may speak the same words.
    pub fn delete_dub(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM dub WHERE id = ?", [id])?;
        Ok(())
    }

    /// The dub is heard now.
    pub fn touch_dub(&self, id: i64) -> Result<()> {
        self.db.execute("UPDATE dub SET used = unixepoch() WHERE id = ?", [id])?;
        Ok(())
    }

    /// Bytes of sound kept for dubs.
    pub fn clip_bytes(&self) -> u64 {
        files(&self.clips).iter().map(|(_, size, _)| size).sum()
    }

    /// Keeps the sound of dubs within `limit` bytes (FR-CACHE-002). The dubs heard longest ago
    /// go first, whole: a dub without some of its sound could not be heard. Their words stay,
    /// so making them again costs the voice only. Dubs of the films in `spare`, and those heard
    /// or worked on within `recent`, are left. Sound that no dub needs goes as well, once it is
    /// a day old (younger, it may belong to a dub that is being made).
    pub fn trim(&self, limit: u64, spare: &[String], recent: Duration) -> Result<Trimmed> {
        let mut q = self.db.prepare("SELECT id, media, unixepoch() - COALESCE(used, made), data FROM dub ORDER BY COALESCE(used, made), id")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?;
        let mut dubs = Vec::new();
        for row in rows {
            let (id, media, age, data) = row?;
            let dub: Dub = serde_json::from_str(&data)?;
            dubs.push((id, media, age, sounds(&dub)));
        }
        let mut needed: HashMap<String, usize> = HashMap::new();
        for (.., names) in &dubs {
            names.iter().for_each(|n| *needed.entry(n.clone()).or_default() += 1);
        }
        let on_disk = files(&self.clips);
        let size: HashMap<String, u64> = on_disk.iter().map(|(n, s, _)| (n.clone(), *s)).collect();
        let mut kept: u64 = size.values().sum();
        let mut done = Trimmed::default();
        let day = SystemTime::now() - Duration::from_secs(86_400);
        let remove = |name: &str, done: &mut Trimmed, kept: &mut u64| {
            if let Some(s) = size.get(name)
                && std::fs::remove_file(self.clips.join(name)).is_ok()
            {
                *kept -= s;
                done.bytes += s;
            }
        };
        for (name, _, modified) in &on_disk {
            if !needed.contains_key(name) && *modified < day {
                remove(name, &mut done, &mut kept);
            }
        }
        for (id, media, age, names) in &dubs {
            if kept <= limit {
                break;
            }
            if spare.contains(media) || Duration::from_secs((*age).max(0) as u64) < recent {
                continue;
            }
            self.delete_dub(*id)?;
            done.dubs += 1;
            for n in names {
                let left = needed.get_mut(n).map(|c| {
                    *c -= 1;
                    *c
                });
                if left == Some(0) {
                    remove(n, &mut done, &mut kept);
                }
            }
        }
        if done.dubs > 0 || done.bytes > 0 {
            tracing::info!("{} dubs and {} MB of their sound removed; {} MB kept", done.dubs, done.bytes / 1_000_000, kept / 1_000_000);
        }
        Ok(done)
    }

    /// The newest dub of a media item, in one language when it is named.
    pub fn dub(&self, media: &str, target: Option<&str>) -> Result<Option<Dub>> {
        Ok(self.dubs(media)?.into_iter().map(|d| d.dub).find(|d| target.is_none_or(|t| d.target == t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> Cache {
        Cache { db: migrate(Connection::open_in_memory().unwrap()).unwrap(), clips: "/clips".into() }
    }

    #[test]
    fn keys_do_not_collide_across_part_borders() {
        assert_ne!(key(&["ab", "c"]), key(&["a", "bc"]));
        assert_eq!(key(&["a", "b"]), key(&["a", "b"]));
    }

    #[test]
    fn stores_and_replaces_translations_per_engine_and_language() {
        let c = cache();
        c.save_translations("t", "e1", "bn", &[(1, "long".into()), (2, "b".into())], false).unwrap();
        c.save_translations("t", "e1", "bn", &[(1, "short".into())], true).unwrap();
        c.save_translations("t", "e2", "bn", &[(1, "other".into())], false).unwrap();
        let t = c.translations("t", "e1", "bn").unwrap();
        assert_eq!(t[&1], Translation { text: "short".into(), shortened: true });
        assert_eq!(t.len(), 2);
        assert!(c.translations("t", "e1", "hi").unwrap().is_empty());
    }

    #[test]
    fn several_parts_of_the_program_may_open_a_new_database_at_once() {
        for _ in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("new.db");
            let open = || {
                std::thread::spawn({
                    let path = path.clone();
                    move || database(&path).map(drop)
                })
            };
            let all: Vec<_> = (0..6).map(|_| open()).collect();
            for t in all {
                t.join().unwrap().unwrap();
            }
        }
    }

    #[test]
    fn an_older_database_is_upgraded_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(MIGRATIONS[0]).unwrap();
        old.execute("INSERT INTO transcript VALUES ('k', 'm', 'ja', '[]')", []).unwrap();
        old.pragma_update(None, "user_version", 1).unwrap();
        drop(old);
        let c = Cache::open(&path, dir.path()).unwrap();
        assert_eq!((c.transcript("k").unwrap().unwrap().0.as_str(), c.speech_level("k").unwrap()), ("ja", None));
        c.save_speech_level("k", -15.5).unwrap();
        assert_eq!(c.speech_level("k").unwrap(), Some(-15.5));
    }

    #[test]
    fn a_dub_with_another_voice_does_not_replace_the_first() {
        let c = cache();
        let dub = |with: &str, gain| Dub {
            source: "ja".into(),
            target: "bn".into(),
            made_with: with.into(),
            gain,
            lines: vec![],
            ready: None,
            track: 0,
            subtitles: None,
            speakers: false,
        };
        for (with, gain) in [("voice A", 1.0), ("voice B", 1.0), ("voice A", 2.0)] {
            c.save_dub("m", &dub(with, gain)).unwrap();
        }
        let all = c.dubs("m").unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|d| d.dub == dub("voice A", 2.0)) && all.iter().any(|d| d.dub == dub("voice B", 1.0)));
        assert!(c.dub("m", Some("hi")).unwrap().is_none());
    }

    #[test]
    fn the_sound_heard_longest_ago_goes_first_and_shared_sound_stays() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cache::open(&dir.path().join("a.db"), &dir.path().join("clips")).unwrap();
        let clip = |name: &str, bytes: usize, days_old: u64| {
            let path = c.clips().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, vec![0u8; bytes]).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(days_old * 86_400)).unwrap();
        };
        let line = |clip: &str| crate::prepare::DubLine {
            line: Line { id: 1, start: 0.0, end: 1.0, text: String::new(), speaker: None },
            translation: String::new(),
            clip: Some(clip.into()),
            start: 0.0,
            seconds: 1.0,
            rate: 1.0,
        };
        let dub = |with: &str, clips: &[&str]| Dub {
            source: "ja".into(),
            target: "bn".into(),
            made_with: with.into(),
            gain: 1.0,
            lines: clips.iter().map(|c| line(c)).collect(),
            ready: None,
            track: 0,
            subtitles: None,
            speakers: false,
        };
        clip("aa/old.wav", 1000, 9);
        clip("aa/old.x1100.wav", 900, 9);
        clip("bb/shared.wav", 1000, 9);
        clip("cc/new.wav", 1000, 9);
        clip("dd/lost.wav", 500, 9);
        clip("dd/fresh.wav", 500, 0);
        c.save_dub("film1", &dub("old", &["aa/old.x1100.wav", "bb/shared.wav"])).unwrap();
        c.save_dub("film2", &dub("new", &["cc/new.wav", "bb/shared.wav"])).unwrap();
        c.db.execute("UPDATE dub SET made = made - 7200", []).unwrap();
        let ids: Vec<i64> = c.dubs("film2").unwrap().iter().map(|d| d.id).collect();
        c.touch_dub(ids[0]).unwrap();
        c.db.execute("UPDATE dub SET used = used - 3600", []).unwrap();
        assert_eq!(c.clip_bytes(), 4900);
        // Only what nobody needs, and is old enough not to be on its way into a dub.
        assert_eq!(c.trim(10_000, &[], Duration::from_secs(60)).unwrap(), Trimmed { dubs: 0, bytes: 500 });
        // What was heard or worked on lately stays.
        assert_eq!(c.trim(0, &[], Duration::from_secs(7 * 86_400)).unwrap(), Trimmed::default());
        // The open film is spared; the other dub goes, but not the sound the first one needs too.
        assert_eq!(c.trim(1000, &["film1".into()], Duration::from_secs(60)).unwrap(), Trimmed { dubs: 1, bytes: 1000 });
        assert!(c.clips().join("bb/shared.wav").exists());
        // Then the one heard longest ago, with the natural sound its faster copy was made from.
        assert_eq!(c.trim(2500, &[], Duration::from_secs(60)).unwrap(), Trimmed { dubs: 1, bytes: 2900 });
        assert!(c.dubs("film1").unwrap().is_empty() && c.clip_bytes() == 500 && c.clips().join("dd/fresh.wav").exists());
    }

    #[test]
    fn reopening_keeps_data_and_a_newer_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x/anuvox.db");
        let line = Line { id: 1, start: 0.5, end: 1.0, text: "はい".into(), speaker: None };
        Cache::open(&path, dir.path()).unwrap().save_transcript("k", "m", "ja", std::slice::from_ref(&line)).unwrap();
        let c = Cache::open(&path, dir.path()).unwrap();
        assert_eq!(c.transcript("k").unwrap().unwrap(), ("ja".into(), vec![line]));
        assert!(c.transcript("other").unwrap().is_none());
        c.db.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(Cache::open(&path, dir.path()).is_err());
    }
}
