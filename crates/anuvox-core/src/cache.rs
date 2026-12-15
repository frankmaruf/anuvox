//! Results of earlier work: transcripts, translations and clips. Everything is stored as
//! soon as it exists, so an interrupted run continues where it stopped.

use crate::{Line, prepare::Dub};
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Each entry upgrades the database by one version.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE transcript (key TEXT PRIMARY KEY, media TEXT NOT NULL, lang TEXT NOT NULL, lines TEXT NOT NULL);
    CREATE TABLE translation (transcript TEXT NOT NULL, engine TEXT NOT NULL, target TEXT NOT NULL, line INTEGER NOT NULL,
        text TEXT NOT NULL, shortened INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (transcript, engine, target, line));
    CREATE TABLE dub (media TEXT NOT NULL, target TEXT NOT NULL, made INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (media, target));
",
    "ALTER TABLE transcript ADD COLUMN level REAL;",
];

pub struct Cache {
    db: Connection,
    clips: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Translation {
    pub text: String,
    /// Already shortened once to fit its time; it is not shortened again.
    pub shortened: bool,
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

impl Cache {
    pub fn open(database: &Path, clips: &Path) -> Result<Cache> {
        if let Some(dir) = database.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::with(Connection::open(database)?, clips)
    }

    fn with(mut db: Connection, clips: &Path) -> Result<Cache> {
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        let have: usize = db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
        if have > MIGRATIONS.len() {
            bail!("the Anuvox database was written by a newer version");
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(have) {
            let tx = db.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
            tx.commit()?;
        }
        Ok(Cache { db, clips: clips.into() })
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

    pub fn save_translations(&mut self, transcript: &str, engine: &str, target: &str, rows: &[(u32, String)], shortened: bool) -> Result<()> {
        let tx = self.db.transaction()?;
        for (line, text) in rows {
            tx.execute("INSERT OR REPLACE INTO translation VALUES (?, ?, ?, ?, ?, ?)", params![transcript, engine, target, line, text, shortened])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn clip(&self, key: &str) -> PathBuf {
        self.clips.join(&key[..2]).join(format!("{key}.wav"))
    }

    pub fn save_dub(&self, media: &str, dub: &Dub) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO dub VALUES (?, ?, unixepoch(), ?)", params![media, dub.target, serde_json::to_string(dub)?])?;
        Ok(())
    }

    /// The dub of a media item in one language, or the newest one.
    pub fn dub(&self, media: &str, target: Option<&str>) -> Result<Option<Dub>> {
        let data = self
            .db
            .query_row("SELECT data FROM dub WHERE media = ?1 AND (?2 IS NULL OR target = ?2) ORDER BY made DESC LIMIT 1", params![media, target], |r| r.get::<_, String>(0))
            .optional()?;
        data.map(|d| Ok(serde_json::from_str(&d)?)).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> Cache {
        Cache::with(Connection::open_in_memory().unwrap(), Path::new("/clips")).unwrap()
    }

    #[test]
    fn keys_do_not_collide_across_part_borders() {
        assert_ne!(key(&["ab", "c"]), key(&["a", "bc"]));
        assert_eq!(key(&["a", "b"]), key(&["a", "b"]));
    }

    #[test]
    fn stores_and_replaces_translations_per_engine_and_language() {
        let mut c = cache();
        c.save_translations("t", "e1", "bn", &[(1, "long".into()), (2, "b".into())], false).unwrap();
        c.save_translations("t", "e1", "bn", &[(1, "short".into())], true).unwrap();
        c.save_translations("t", "e2", "bn", &[(1, "other".into())], false).unwrap();
        let t = c.translations("t", "e1", "bn").unwrap();
        assert_eq!(t[&1], Translation { text: "short".into(), shortened: true });
        assert_eq!(t.len(), 2);
        assert!(c.translations("t", "e1", "hi").unwrap().is_empty());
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
    fn reopening_keeps_data_and_a_newer_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x/anuvox.db");
        let line = Line { id: 1, start: 0.5, end: 1.0, text: "はい".into() };
        Cache::open(&path, dir.path()).unwrap().save_transcript("k", "m", "ja", std::slice::from_ref(&line)).unwrap();
        let c = Cache::open(&path, dir.path()).unwrap();
        assert_eq!(c.transcript("k").unwrap().unwrap(), ("ja".into(), vec![line]));
        assert!(c.transcript("other").unwrap().is_none());
        c.db.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(Cache::open(&path, dir.path()).is_err());
    }
}
