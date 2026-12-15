//! What plays now and what comes next. Pure logic, no player needed.

use crate::control::{Entry, Repeat};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
};

const VIDEO: &[&str] = &["mkv", "mp4", "m4v", "webm", "avi", "mov", "wmv", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "ogv", "3gp", "vob", "rmvb", "divx"];
const AUDIO: &[&str] = &["mp3", "flac", "m4a", "ogg", "opus", "wav", "aac", "wma", "ape", "alac", "aiff", "mka", "wv", "dsf"];

/// Addresses have a scheme such as `https://`; everything else is a file.
pub fn is_address(source: &str) -> bool {
    source.split_once("://").is_some_and(|(scheme, _)| scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
}

fn kind(path: &Path) -> Option<&'static [&'static str]> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    [VIDEO, AUDIO].into_iter().find(|k| k.contains(&ext.as_str()))
}

/// Orders names the way people do: "episode 2" before "episode 10".
pub fn natural(a: &str, b: &str) -> Ordering {
    fn parts(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars().flat_map(char::to_lowercase) {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, t)) if *d == digit => t.push(c),
                _ => out.push((digit, c.into())),
            }
        }
        out
    }
    let (x, y) = (parts(a), parts(b));
    for ((dx, sx), (dy, sy)) in x.iter().zip(&y) {
        let order = if *dx && *dy {
            let (nx, ny) = (sx.trim_start_matches('0'), sy.trim_start_matches('0'));
            nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny))
        } else {
            sx.cmp(sy)
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

fn media_in(folder: &Path, like: Option<&Path>) -> Vec<PathBuf> {
    let wanted = like.map(kind);
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.retain(|p| kind(p).is_some() && wanted.is_none_or(|w| w.map(<[_]>::as_ptr) == kind(p).map(<[_]>::as_ptr)));
    // Copies with a dub inside are versions of a film, not the next episode.
    files.retain(|p| !p.to_string_lossy().ends_with(".anuvox.mkv") || like == Some(p));
    files.sort_by(|a, b| natural(&a.to_string_lossy(), &b.to_string_lossy()));
    files
}

/// Turns what the user gave into things to play: a folder becomes its media files.
pub fn expand(source: &str) -> Vec<String> {
    if is_address(source) {
        return vec![source.into()];
    }
    let path = std::path::absolute(source).unwrap_or_else(|_| source.into());
    if path.is_dir() { media_in(&path, None).iter().map(|p| p.to_string_lossy().into_owned()).collect() } else { vec![path.to_string_lossy().into_owned()] }
}

/// The file after this one in its folder, for going on with a series.
pub fn next_in_folder(source: &str) -> Option<String> {
    if is_address(source) {
        return None;
    }
    let path = Path::new(source);
    let files = media_in(path.parent()?, Some(path));
    let at = files.iter().position(|p| p == path)?;
    files.get(at + 1).map(|p| p.to_string_lossy().into_owned())
}

pub fn title(source: &str) -> String {
    if is_address(source) {
        return source.into();
    }
    Path::new(source).file_stem().map_or_else(|| source.into(), |s| s.to_string_lossy().into_owned())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    entries: Vec<Entry>,
    current: Option<u64>,
    next_id: u64,
    pub repeat: Repeat,
    /// Playing order by id while shuffled.
    order: Option<Vec<u64>>,
    seed: u64,
}

impl Queue {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn current(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| Some(e.id) == self.current)
    }
    pub fn shuffled(&self) -> bool {
        self.order.is_some()
    }

    pub fn replace(&mut self, sources: Vec<String>) {
        self.entries.clear();
        self.current = None;
        if let Some(o) = &mut self.order {
            o.clear();
        }
        self.add(sources);
        self.current = self.order().first().copied();
    }

    pub fn add(&mut self, sources: Vec<String>) {
        let mut new = Vec::new();
        for source in sources {
            self.next_id += 1;
            new.push(self.next_id);
            self.entries.push(Entry { id: self.next_id, title: title(&source), source });
        }
        if self.order.is_some() {
            self.mix(&mut new);
            self.order.get_or_insert_default().extend(new);
        }
    }

    fn order(&self) -> Vec<u64> {
        self.order.clone().unwrap_or_else(|| self.entries.iter().map(|e| e.id).collect())
    }

    /// Small and repeatable; a queue needs no better randomness.
    fn mix(&mut self, ids: &mut [u64]) {
        for i in (1..ids.len()).rev() {
            self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ids.swap(i, (self.seed >> 33) as usize % (i + 1));
        }
    }

    /// Shuffling keeps what is playing and mixes the rest; switching it off returns to the list.
    pub fn shuffle(&mut self, on: bool, seed: u64) {
        if on == self.shuffled() {
            return;
        }
        self.order = None;
        if on {
            self.seed = seed;
            let mut rest: Vec<u64> = self.entries.iter().map(|e| e.id).filter(|id| Some(*id) != self.current).collect();
            self.mix(&mut rest);
            self.order = Some(self.current.into_iter().chain(rest).collect());
        }
    }

    /// Moves on. `ended` means the item finished by itself, when repeating one applies.
    pub fn next(&mut self, ended: bool) -> Option<&Entry> {
        if !(ended && self.repeat == Repeat::One) {
            let order = self.order();
            let at = order.iter().position(|id| Some(*id) == self.current).map_or(0, |i| i + 1);
            let next = order.get(at).copied().or_else(|| if self.repeat == Repeat::All { order.first().copied() } else { None });
            self.current = Some(next?);
        }
        self.current()
    }

    pub fn previous(&mut self) -> Option<&Entry> {
        let order = self.order();
        let at = order.iter().position(|id| Some(*id) == self.current)?;
        let back = if at > 0 {
            order.get(at - 1)
        } else if self.repeat == Repeat::All {
            order.last()
        } else {
            None
        };
        self.current = Some(*back?);
        self.current()
    }

    pub fn select(&mut self, id: u64) -> Option<&Entry> {
        self.entries.iter().any(|e| e.id == id).then(|| self.current = Some(id))?;
        self.current()
    }

    /// Removes an entry. Says whether it was the one playing; the one after it is then next.
    pub fn remove(&mut self, id: u64) -> bool {
        let playing = self.current == Some(id);
        if playing {
            let order = self.order();
            let at = order.iter().position(|i| *i == id).unwrap_or(0);
            self.current = order.get(at + 1).or_else(|| at.checked_sub(1).and_then(|i| order.get(i))).copied();
        }
        self.entries.retain(|e| e.id != id);
        if let Some(o) = &mut self.order {
            o.retain(|i| *i != id);
        }
        playing
    }

    pub fn move_to(&mut self, id: u64, to: usize) {
        if let Some(from) = self.entries.iter().position(|e| e.id == id) {
            let e = self.entries.remove(from);
            self.entries.insert(to.min(self.entries.len()), e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(names: &[&str]) -> Queue {
        let mut q = Queue::default();
        q.replace(names.iter().map(|n| format!("/v/{n}.mkv")).collect());
        q
    }
    fn now(q: &Queue) -> &str {
        q.current().map_or("-", |e| &e.title)
    }
    fn walk(q: &mut Queue, steps: usize) -> Vec<String> {
        (0..steps).map(|_| q.next(true).map_or("-".into(), |e| e.title.clone())).collect()
    }

    #[test]
    fn names_are_ordered_like_people_do() {
        let mut v = ["S1 E10", "s1 e2", "S1 E1", "S1 E02b", "S2 E1", "Film"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["Film", "S1 E1", "s1 e2", "S1 E02b", "S1 E10", "S2 E1"]);
    }

    #[test]
    fn addresses_are_not_files() {
        assert!(is_address("https://example.org/a b") && is_address("rtsp://cam"));
        assert!(!is_address("/home/x://y") && !is_address("C://films/a.mkv") && !is_address("film.mkv"));
    }

    #[test]
    fn plays_through_and_repeats_as_asked() {
        let mut q = queue(&["a", "b"]);
        assert_eq!(now(&q), "a");
        assert_eq!(walk(&mut q, 2), ["b", "-"]);
        assert_eq!(now(&q), "b", "the end does not lose the place");
        q.repeat = Repeat::All;
        assert_eq!(walk(&mut q, 3), ["a", "b", "a"]);
        q.repeat = Repeat::One;
        assert_eq!(walk(&mut q, 2), ["a", "a"]);
        assert_eq!(q.next(false).unwrap().title, "b", "the next button leaves a repeated item");
        assert_eq!(q.previous().unwrap().title, "a");
        assert!(q.previous().is_none());
    }

    #[test]
    fn shuffle_plays_everything_once_and_keeps_the_current_item() {
        let names: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let mut q = queue(&names.iter().map(String::as_str).collect::<Vec<_>>());
        walk(&mut q, 5);
        q.shuffle(true, 7);
        assert_eq!(now(&q), "5");
        let mut played = walk(&mut q, 19);
        assert_ne!(played, names[6..].iter().chain(&names[..5]).cloned().collect::<Vec<_>>());
        assert!(q.next(true).is_none());
        played.push("5".into());
        played.sort_by(|a, b| natural(a, b));
        assert_eq!(played, names);
        q.add(vec!["/v/new.mkv".into()]);
        assert_eq!(walk(&mut q, 2), ["new", "-"]);
        q.shuffle(false, 0);
        assert_eq!(q.entries()[3].title, "3", "the list itself never changed");
    }

    #[test]
    fn removing_and_moving() {
        let mut q = queue(&["a", "b", "c"]);
        let id = |q: &Queue, t: &str| q.entries().iter().find(|e| e.title == t).unwrap().id;
        q.next(true);
        assert!(!q.remove(id(&q, "a")));
        assert!(q.remove(id(&q, "b")));
        assert_eq!(now(&q), "c");
        q.add(vec!["/v/d.mkv".into()]);
        q.move_to(id(&q, "d"), 0);
        assert_eq!(q.entries().iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["d", "c"]);
        q.move_to(999, 0);
        assert!(q.remove(id(&q, "c")));
        assert_eq!(now(&q), "d", "the last one removed falls back to the one before");
        assert!(q.remove(id(&q, "d")));
        assert!(q.current().is_none() && q.next(true).is_none());
    }

    #[test]
    fn a_folder_is_a_series() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["e10.mkv", "e2.mkv", "e1.mkv", "e1.srt", "theme.mp3", "e1.anuvox.mkv", "notes.txt"] {
            std::fs::write(dir.path().join(f), "").unwrap();
        }
        let names = |v: Vec<String>| v.iter().map(|s| title(s)).collect::<Vec<_>>();
        assert_eq!(names(expand(dir.path().to_str().unwrap())), ["e1", "e2", "e10", "theme"]);
        let file = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        assert_eq!(next_in_folder(&file("e2.mkv")), Some(file("e10.mkv")));
        assert_eq!(next_in_folder(&file("e10.mkv")), None, "music is not the next episode");
        assert_eq!(next_in_folder("https://example.org/e1.mkv"), None);
    }

    #[test]
    fn survives_saving() {
        let mut q = queue(&["a", "b", "c"]);
        q.shuffle(true, 3);
        q.next(true);
        let back: Queue = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert_eq!(back, q);
    }
}
