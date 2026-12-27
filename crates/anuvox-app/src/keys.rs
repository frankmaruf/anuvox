//! Key presses: from Slint's names to mpv's, which the settings use too, and to what they do.

use anuvox_player::control::{Command, default_shortcuts, read_shortcuts};
use serde_json::{Value, json};
use slint::platform::Key;
use std::collections::BTreeMap;

/// What a key can do: anything the player can, and a few things only the window can.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Player(Command),
    Window(&'static str),
}

/// Everything the settings offer to put on a key, in their order and words. The first keys
/// are the usual ones.
fn actions() -> Vec<(&'static str, Action, &'static [&'static str])> {
    use Action::{Player as P, Window as W};
    let skip = |by| P(Command::Skip { by, rough: false });
    vec![
        ("Play or pause", P(Command::TogglePause), &["SPACE", "p"]),
        ("Back, 5 seconds or as set", skip(-5.0), &["LEFT"]),
        ("Forward, 5 seconds or as set", skip(5.0), &["RIGHT"]),
        ("1 second back", skip(-1.0), &["Shift+LEFT"]),
        ("1 second forward", skip(1.0), &["Shift+RIGHT"]),
        ("1 minute back", skip(-60.0), &["Ctrl+LEFT"]),
        ("1 minute forward", skip(60.0), &["Ctrl+RIGHT"]),
        ("One picture back", P(Command::Frame { back: true }), &[","]),
        ("One picture forward", P(Command::Frame { back: false }), &["."]),
        ("Next in the queue", P(Command::Next), &[]),
        ("Previous in the queue", P(Command::Previous), &[]),
        // mpv's own key for it.
        ("Repeat a part: start, end, off", P(Command::MarkPart), &["l"]),
        ("Next chapter", P(Command::ChapterBy { by: 1 }), &["PGUP"]),
        ("Previous chapter", P(Command::ChapterBy { by: -1 }), &["PGDWN"]),
        ("Chapters", W("chapters"), &["c"]),
        // Up and down, as in most players. mpv alone would move by a minute.
        ("Louder", P(Command::VolumeBy { by: 5.0 }), &["UP"]),
        ("Quieter", P(Command::VolumeBy { by: -5.0 }), &["DOWN"]),
        ("A little louder", P(Command::VolumeBy { by: 2.0 }), &["0", "*"]),
        ("A little quieter", P(Command::VolumeBy { by: -2.0 }), &["9", "/"]),
        ("Sound off and on", P(Command::ToggleMute), &["m"]),
        ("Clear speech on and off", P(Command::ToggleClearSpeech), &[]),
        ("Next sound track or dub", P(Command::NextAudio), &[]),
        ("Dub on and off", W("dub"), &["Ctrl+d"]),
        ("Dub, dub with original, original", P(Command::NextMode), &[]),
        ("Next subtitles", P(Command::NextSubtitle), &["j"]),
        ("Faster", P(Command::SpeedBy { by: 0.1 }), &["]"]),
        ("Slower", P(Command::SpeedBy { by: -0.1 }), &["["]),
        ("Normal speed", P(Command::Speed { to: 1.0 }), &[]),
        ("Full screen", P(Command::ToggleFullscreen), &["f", "F11"]),
        ("Keep the window on top", W("on_top"), &["Ctrl+p"]),
        ("Small player", W("mini"), &["Ctrl+m"]),
        ("Enhance the picture: light, strong, off", W("enhance"), &["Ctrl+e"]),
        // mpv has one of the things it does on this key.
        ("Show it without enhancing, while held", W("compare"), &["b"]),
        ("Save the picture with subtitles", P(Command::Screenshot { subtitles: true }), &[]),
        ("Save the picture without subtitles", P(Command::Screenshot { subtitles: false }), &[]),
        ("Copy the picture", P(Command::CopyPicture { subtitles: true }), &["Ctrl+c"]),
        ("Open a file", W("browse"), &["Ctrl+o"]),
        ("Show the queue", W("queue"), &["Ctrl+l"]),
        ("What is said", W("transcript"), &["Ctrl+t"]),
        ("Ask about the film", W("assistant"), &["Ctrl+k"]),
        ("Picture facts", W("facts"), &["i"]),
        ("Settings", W("settings"), &["Ctrl+,"]),
        ("Close the film", P(Command::Close), &["Ctrl+w"]),
        ("Quit", P(Command::Quit), &["q", "Ctrl+q"]),
    ]
}

fn usual() -> BTreeMap<String, Action> {
    let window = actions().into_iter().flat_map(|(_, a, keys)| keys.iter().map(move |k| (k.to_string(), a.clone())));
    default_shortcuts().into_iter().map(|(k, c)| (k, Action::Player(c))).chain(window).collect()
}

/// `[shortcuts]` in the settings: a key and what it does.
pub type Own = BTreeMap<String, toml::Value>;

pub struct Keys {
    /// `None` is a key that was switched off.
    keys: BTreeMap<String, Option<Action>>,
}

/// An action with the keys it is on.
pub struct Line {
    pub name: String,
    pub action: Action,
    pub keys: Vec<String>,
}

impl Keys {
    /// The user's own shortcuts win. Says which of them cannot be understood.
    pub fn new(own: &Own) -> (Keys, Vec<String>) {
        let (player, mut mistakes) = read_shortcuts(own, serde_json::to_value);
        let mut keys: BTreeMap<_, _> = usual().into_iter().map(|(k, a)| (k, Some(a))).collect();
        keys.extend(player.into_iter().map(|(k, c)| (k, c.map(Action::Player))));
        for (key, name) in own.iter().filter_map(|(k, v)| Some((k, v.get("window")?))) {
            match actions().into_iter().find(|(_, a, _)| matches!(a, Action::Window(w) if name.as_str() == Some(w))) {
                Some((_, a, _)) => drop(keys.insert(key.clone(), Some(a))),
                None => mistakes.push(format!("the shortcut '{key}' in the settings means nothing: there is no {name} in the window")),
            }
        }
        (Keys { keys }, mistakes)
    }

    /// What a key does. Keys without an action of ours go to mpv, which knows many more.
    pub fn action(&self, text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Action> {
        let key = name(text, ctrl, alt, shift)?;
        match self.keys.get(&key) {
            Some(known) => known.clone(),
            None => Some(Action::Player(Command::Press { key })),
        }
    }

    /// All actions with their keys: first the ones everybody has, then the user's own.
    pub fn lines(&self) -> Vec<Line> {
        let on = |a: &Action| self.keys.iter().filter(|(_, b)| b.as_ref() == Some(a)).map(|(k, _)| k.clone()).collect();
        let mut lines: Vec<Line> = actions().into_iter().map(|(name, action, _)| Line { name: name.into(), keys: on(&action), action }).collect();
        for a in self.keys.values().flatten() {
            if !lines.iter().any(|l| l.action == *a) {
                lines.push(Line { name: value(a).to_string(), keys: on(a), action: a.clone() });
            }
        }
        lines
    }

    /// The name of what the key does now, if it does something.
    pub fn taken(&self, key: &str) -> Option<String> {
        let a = self.keys.get(key)?.as_ref()?;
        self.lines().into_iter().find(|l| l.action == *a).map(|l| l.name)
    }
}

fn value(a: &Action) -> Value {
    match a {
        Action::Player(c) => serde_json::to_value(c).unwrap_or_default(),
        Action::Window(w) => json!({ "window": w }),
    }
}

/// What to write into the settings so that a key does this, or nothing. `None` is no entry,
/// when that is what the key does anyway.
pub fn entry(key: &str, action: Option<&Action>) -> Option<toml_edit::Value> {
    if usual().get(key) == action {
        return None;
    }
    Some(action.map_or_else(|| "none".into(), |a| to_toml(&value(a))))
}

fn to_toml(v: &Value) -> toml_edit::Value {
    match v {
        Value::Object(o) => o.iter().map(|(k, v)| (k, to_toml(v))).collect::<toml_edit::InlineTable>().into(),
        Value::Array(a) => a.iter().map(to_toml).collect::<toml_edit::Array>().into(),
        Value::Number(n) => n.as_i64().map_or_else(|| n.as_f64().unwrap_or_default().into(), Into::into),
        Value::Bool(b) => (*b).into(),
        Value::String(s) => s.into(),
        Value::Null => "none".into(),
    }
}

/// A key the way it stands on the keyboard.
pub fn shown(key: &str) -> String {
    let part = |p: &str| match p {
        "SPACE" => "Space".into(),
        "ENTER" => "Enter".into(),
        "BS" => "Backspace".into(),
        "DEL" => "Delete".into(),
        "INS" => "Insert".into(),
        "TAB" => "Tab".into(),
        "LEFT" => "\u{2190}".into(),
        "RIGHT" => "\u{2192}".into(),
        "UP" => "\u{2191}".into(),
        "DOWN" => "\u{2193}".into(),
        "HOME" => "Home".into(),
        "END" => "End".into(),
        "PGUP" => "Page up".into(),
        "PGDWN" => "Page down".into(),
        "PLUS" => "+".into(),
        other => other.to_string(),
    };
    key.split('+').map(part).collect::<Vec<String>>().join(" ")
}

/// Whether a key writes something. The space bar does not count: it plays.
pub fn writes(text: &str, ctrl: bool, alt: bool) -> bool {
    let letter = |c: char| !c.is_control() && !c.is_whitespace() && !('\u{e000}'..'\u{f8ff}').contains(&c);
    !ctrl && !alt && text.chars().next().is_some_and(letter)
}

/// mpv's name of a key, or nothing for keys that mean nothing alone.
pub fn name(text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
    let special = [
        (Key::Space, "SPACE"),
        (Key::Return, "ENTER"),
        (Key::Escape, "ESC"),
        (Key::Backspace, "BS"),
        (Key::Tab, "TAB"),
        (Key::Delete, "DEL"),
        (Key::Insert, "INS"),
        (Key::LeftArrow, "LEFT"),
        (Key::RightArrow, "RIGHT"),
        (Key::UpArrow, "UP"),
        (Key::DownArrow, "DOWN"),
        (Key::Home, "HOME"),
        (Key::End, "END"),
        (Key::PageUp, "PGUP"),
        (Key::PageDown, "PGDWN"),
        (Key::F1, "F1"),
        (Key::F2, "F2"),
        (Key::F3, "F3"),
        (Key::F4, "F4"),
        (Key::F5, "F5"),
        (Key::F6, "F6"),
        (Key::F7, "F7"),
        (Key::F8, "F8"),
        (Key::F9, "F9"),
        (Key::F10, "F10"),
        (Key::F11, "F11"),
        (Key::F12, "F12"),
    ];
    let c = text.chars().next()?;
    let known = special.into_iter().find(|(k, _)| char::from(*k) == c).map(|(_, n)| n);
    let base = match known {
        Some(n) => n.to_string(),
        // mpv itself uses it to join keys.
        None if c == '+' => "PLUS".into(),
        None if c.is_control() || ('\u{e000}'..'\u{f8ff}').contains(&c) => return None,
        None => text.to_string(),
    };
    // Shift is already part of a letter: "S" is not "Shift+s".
    let held = [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift && known.is_some(), "Shift+")];
    Some(held.into_iter().filter(|(on, _)| *on).map(|(_, n)| n).collect::<String>() + &base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keys_like_mpv() {
        let key = |k: Key| char::from(k).to_string();
        assert_eq!(name(" ", false, false, false).unwrap(), "SPACE");
        assert_eq!(name(&key(Key::LeftArrow), true, false, true).unwrap(), "Ctrl+Shift+LEFT");
        assert_eq!(name("S", false, false, true).unwrap(), "S");
        assert_eq!(name("+", false, false, true).unwrap(), "PLUS");
        assert_eq!(name(&key(Key::Shift), false, false, true), None);
        assert_eq!(name("", false, false, false), None);
        assert!(writes("q", false, false) && writes("ক", false, false));
        assert!(!writes(" ", false, false) && !writes("q", true, false) && !writes(&key(Key::F11), false, false));
    }

    fn own(text: &str) -> Own {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn own_shortcuts_win_and_the_rest_goes_to_mpv() {
        let (keys, mistakes) = Keys::new(&own("m = { do = \"next\" }\nj = \"none\"\nx = { window = \"queue\" }\ny = { window = \"moon\" }"));
        let does = |k: &str| keys.action(k, false, false, false);
        assert_eq!(does("m"), Some(Action::Player(Command::Next)));
        assert_eq!(does("#"), Some(Action::Player(Command::NextAudio)));
        assert_eq!(does("L"), Some(Action::Player(Command::Press { key: "L".into() })));
        assert_eq!((does("j"), does("x")), (None, Some(Action::Window("queue"))));
        assert!(mistakes.len() == 1 && mistakes[0].contains("'y'"), "{mistakes:?}");
        assert_eq!(keys.taken("m").as_deref(), Some("Next in the queue"));
    }

    #[test]
    fn every_usual_key_has_a_name_in_the_settings() {
        let (keys, _) = Keys::new(&Own::new());
        let named = keys.lines();
        assert_eq!(named.len(), actions().len(), "an action shows up without a name");
        let all: usize = named.iter().map(|l| l.keys.len()).sum();
        assert_eq!(all, usual().len());
        // The same key for two things would silently lose one of them.
        let listed: usize = actions().iter().map(|a| a.2.len()).sum::<usize>() + default_shortcuts().len();
        assert_eq!(listed, usual().len());
    }

    #[test]
    fn what_is_written_into_the_settings_is_understood_again() {
        assert!(entry("m", Some(&Action::Player(Command::ToggleMute))).is_none(), "that is usual");
        for action in actions().into_iter().map(|(_, a, _)| Some(a)).chain([None]) {
            // "none" only means something on a key that usually does something.
            let key = if action.is_none() { "m" } else { "F9" };
            let text = format!("{key} = {}", entry(key, action.as_ref()).unwrap());
            let (keys, mistakes) = Keys::new(&own(&text));
            assert!(mistakes.is_empty(), "{text}: {mistakes:?}");
            assert_eq!(keys.keys[key], action, "{text}");
        }
        assert!(entry("F9", None).is_none());
    }

    #[test]
    fn odd_keys_survive_the_settings_file() {
        use anuvox_core::config::{Config, Dirs};
        let dir = tempfile::tempdir().unwrap();
        let dirs = Dirs { config: dir.path().into(), data: dir.path().into(), cache: dir.path().into() };
        let action = Action::Player(Command::Close);
        for key in ["Ctrl+RIGHT", ".", "#", "\"", "\\", "'", "=", "[", "ক", "Ctrl+PLUS"] {
            let c = Config::change(&dirs, &[(&["shortcuts", key], entry(key, Some(&action)))]).unwrap();
            let (keys, mistakes) = Keys::new(&c.shortcuts);
            assert_eq!((keys.keys[key].as_ref(), mistakes.len()), (Some(&action), 0), "{key}");
        }
        assert_eq!(Config::load(&dirs).unwrap().shortcuts.len(), 10);
    }

    #[test]
    fn shows_keys_as_they_are_printed() {
        assert_eq!(["Ctrl+LEFT", "Ctrl+PLUS", "q"].map(shown), ["Ctrl \u{2190}", "Ctrl +", "q"]);
    }
}
