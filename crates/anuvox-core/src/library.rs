//! What the player remembers: where each item stopped, how each sound output is set up, and
//! the open queue. Written all the time, so that a crash loses a few seconds at most.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::Path;

/// Positions this close to the start are not worth returning to.
const START: f64 = 10.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// Identity: the content of a file, or the address of a stream.
    pub key: String,
    /// Where it was last found.
    pub source: String,
    pub title: String,
    pub position: f64,
    pub duration: f64,
    pub speed: f64,
    /// Chosen tracks; 0 means switched off, `None` means never chosen.
    pub audio: Option<i64>,
    pub subtitle: Option<i64>,
    pub audio_delay: f64,
    pub subtitle_delay: f64,
    /// Chosen sound: "original", or the language of a dub. `None` means never chosen.
    pub sound: Option<String>,
    /// Audio and subtitle files the user added to it.
    pub added: Vec<Added>,
    /// For a film from the internet: the quality chosen for it, as the settings write it.
    pub quality: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Added {
    pub subtitle: bool,
    pub file: String,
}

impl Item {
    /// Watched to the end, give or take the credits.
    pub fn finished(&self) -> bool {
        self.duration > 0.0 && self.duration - self.position < (self.duration * 0.04).clamp(5.0, 180.0)
    }

    /// Where to continue, if that is not the beginning.
    pub fn resume_at(&self) -> Option<f64> {
        (self.position >= START && !self.finished()).then_some(self.position)
    }
}

/// Settings of one sound output, for example a Bluetooth headset.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// Percent, up to 100.
    pub volume: f64,
    /// Sound later (positive) or earlier than the picture, in seconds.
    pub delay: f64,
    /// Louder than full volume, in percent from 100 (as it is) to 400.
    pub booster: f64,
    /// Voices lifted, bass calmed.
    pub clear_speech: bool,
}

impl Default for Output {
    fn default() -> Self {
        Output { volume: 100.0, delay: 0.0, booster: 100.0, clear_speech: false }
    }
}

pub struct Library {
    db: Connection,
}

const ITEM: &str = "key, source, title, position, duration, speed, audio, subtitle, audio_delay, subtitle_delay, sound, added, quality";

fn item(r: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        key: r.get(0)?,
        source: r.get(1)?,
        title: r.get(2)?,
        position: r.get(3)?,
        duration: r.get(4)?,
        speed: r.get(5)?,
        audio: r.get(6)?,
        subtitle: r.get(7)?,
        audio_delay: r.get(8)?,
        subtitle_delay: r.get(9)?,
        sound: r.get(10)?,
        added: serde_json::from_str(&r.get::<_, String>(11)?).unwrap_or_default(),
        quality: r.get(12)?,
    })
}

impl Library {
    pub fn open(database: &Path) -> Result<Library> {
        Ok(Library { db: crate::cache::database(database)? })
    }

    pub fn item(&self, key: &str) -> Result<Option<Item>> {
        Ok(self.db.query_row(&format!("SELECT {ITEM} FROM item WHERE key = ?"), [key], item).optional()?)
    }

    pub fn save_item(&self, i: &Item) -> Result<()> {
        self.db.execute(
            &format!("INSERT OR REPLACE INTO item ({ITEM}, seen) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, unixepoch('subsec'))"),
            params![
                i.key,
                i.source,
                i.title,
                i.position,
                i.duration,
                i.speed,
                i.audio,
                i.subtitle,
                i.audio_delay,
                i.subtitle_delay,
                i.sound,
                serde_json::to_string(&i.added)?,
                i.quality
            ],
        )?;
        Ok(())
    }

    /// The last items played, newest first.
    pub fn recent(&self, limit: usize) -> Result<Vec<Item>> {
        let mut q = self.db.prepare(&format!("SELECT {ITEM} FROM item ORDER BY seen DESC, rowid DESC LIMIT ?"))?;
        Ok(q.query_map([limit as i64], item)?.collect::<Result<_, _>>()?)
    }

    pub fn clear_history(&self) -> Result<()> {
        self.db.execute_batch("DELETE FROM item; DELETE FROM player_session;")?;
        Ok(())
    }

    pub fn output(&self, name: &str) -> Result<Output> {
        let row = self.db.query_row("SELECT volume, delay, booster, clear_speech FROM output WHERE name = ?", [name], |r| {
            Ok(Output { volume: r.get(0)?, delay: r.get(1)?, booster: r.get(2)?, clear_speech: r.get(3)? })
        });
        Ok(row.optional()?.unwrap_or_default())
    }

    pub fn save_output(&self, name: &str, o: &Output) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO output (name, volume, delay, booster, clear_speech) VALUES (?, ?, ?, ?, ?)",
            params![name, o.volume, o.delay, o.booster, o.clear_speech],
        )?;
        Ok(())
    }

    /// What was said with the assistant about an item.
    pub fn conversation(&self, key: &str) -> Result<crate::chat::Conversation> {
        let data: Option<String> = self.db.query_row("SELECT data FROM conversation WHERE key = ?", [key], |r| r.get(0)).optional()?;
        Ok(data.map(|d| serde_json::from_str(&d)).transpose()?.unwrap_or_default())
    }

    pub fn save_conversation(&self, key: &str, c: &crate::chat::Conversation) -> Result<()> {
        if c.said.is_empty() && c.session.is_none() {
            self.db.execute("DELETE FROM conversation WHERE key = ?", [key])?;
        } else {
            self.db.execute("INSERT OR REPLACE INTO conversation VALUES (?, ?)", params![key, serde_json::to_string(c)?])?;
        }
        Ok(())
    }

    /// Small things a window wants back next time, such as its size. They are no settings.
    pub fn recall<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        crate::cache::recall(&self.db, name)
    }

    pub fn keep<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        crate::cache::keep(&self.db, name, value)
    }

    /// The open queue and whatever else the player wants back after closing.
    pub fn session<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        let data = self.db.query_row("SELECT data FROM player_session", [], |r| r.get::<_, String>(0)).optional()?;
        // A session written by another version is not worth an error; the player starts empty.
        Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
    }

    pub fn save_session<T: Serialize>(&self, session: &T) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO player_session VALUES (1, ?)", [serde_json::to_string(session)?])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(position: f64, duration: f64) -> Item {
        Item { key: "k".into(), position, duration, ..Default::default() }
    }

    #[test]
    fn resumes_in_the_middle_but_not_at_the_edges() {
        assert_eq!(at(5.0, 6000.0).resume_at(), None);
        assert_eq!(at(3000.0, 6000.0).resume_at(), Some(3000.0));
        assert_eq!(at(5900.0, 6000.0).resume_at(), None, "only the credits were left");
        assert!(!at(50.0, 60.0).finished() && at(56.0, 60.0).finished());
        assert_eq!(at(500.0, 0.0).resume_at(), Some(500.0), "unknown length");
    }

    #[test]
    fn remembers_items_outputs_and_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        let l = Library::open(&path).unwrap();
        let film = Item { audio: Some(2), subtitle: Some(0), sound: Some("bn".into()), added: vec![Added { subtitle: true, file: "/a.srt".into() }], ..at(100.0, 600.0) };
        l.save_item(&film).unwrap();
        l.save_item(&Item { key: "later".into(), ..at(1.0, 2.0) }).unwrap();
        l.save_output("headset", &Output { volume: 60.0, delay: 0.18, booster: 250.0, clear_speech: true }).unwrap();
        l.save_session(&vec!["a", "b"]).unwrap();

        let l = Library::open(&path).unwrap();
        assert_eq!(l.item("k").unwrap().unwrap(), film);
        assert_eq!(l.recent(9).unwrap().iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["later", "k"]);
        assert_eq!(l.output("headset").unwrap(), Output { volume: 60.0, delay: 0.18, booster: 250.0, clear_speech: true });
        assert_eq!(l.output("speakers").unwrap(), Output::default());
        assert_eq!(l.session::<Vec<String>>().unwrap().unwrap(), ["a", "b"]);
        assert_eq!(l.session::<u32>().unwrap(), None, "a session in an unknown form is ignored");
        l.clear_history().unwrap();
        assert!(l.recent(9).unwrap().is_empty());
        assert_eq!(l.output("headset").unwrap().volume, 60.0, "outputs are settings, not history");
    }

    #[test]
    fn keeps_a_conversation_per_item() {
        use crate::chat::{Conversation, Role, Said, Session};
        let dir = tempfile::tempdir().unwrap();
        let l = Library::open(&dir.path().join("a.db")).unwrap();
        assert_eq!(l.conversation("film").unwrap(), Conversation::default());
        let c = Conversation {
            said: vec![Said { role: Role::User, text: "Who is she?".into(), by: None, at: 1 }, Said { role: Role::Assistant, text: "Aiko.".into(), by: Some("x".into()), at: 2 }],
            session: Some(Session { profile: "/p".into(), id: "s1".into(), known: 2 }),
        };
        l.save_conversation("film", &c).unwrap();
        assert_eq!(l.conversation("film").unwrap(), c);
        l.save_conversation("film", &Conversation::default()).unwrap();
        assert_eq!(l.conversation("film").unwrap(), Conversation::default());
    }

    #[test]
    fn a_volume_above_full_becomes_the_booster() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        drop(Library::open(&path).unwrap());
        // As an earlier Anuvox left it: mpv's own boost up to 200 %.
        let db = rusqlite::Connection::open(&path).unwrap();
        let before = crate::cache::MIGRATIONS.iter().position(|m| m.contains("ADD COLUMN booster")).unwrap();
        // The migrations after it are made again too.
        db.execute_batch(&format!(
            "DROP TABLE output; DROP TABLE conversation; CREATE TABLE output (name TEXT PRIMARY KEY, volume REAL NOT NULL, delay REAL NOT NULL);
             INSERT INTO output VALUES ('loud', 150, 0.1), ('quiet', 70, 0), ('loudest', 200, 0); PRAGMA user_version = {before};"
        ))
        .unwrap();
        drop(db);
        let l = Library::open(&path).unwrap();
        assert_eq!(l.output("loud").unwrap(), Output { volume: 100.0, delay: 0.1, booster: 225.0, clear_speech: false });
        assert_eq!(l.output("quiet").unwrap(), Output { volume: 70.0, ..Output::default() });
        assert_eq!((l.output("loudest").unwrap().volume, l.output("loudest").unwrap().booster), (100.0, 400.0));
    }
}
