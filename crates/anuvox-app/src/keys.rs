//! Key presses: from Slint's names to mpv's, which the settings use too, and to commands.

use anuvox_player::control::{Command, default_shortcuts};
use slint::platform::Key;
use std::collections::HashMap;

/// Keys of the window in addition to the ones every Anuvox player has. They are commands, not
/// mpv's own actions, so that the window can show what they did.
fn window_shortcuts() -> Vec<(&'static str, Command)> {
    let skip = |by| Command::Skip { by, rough: false };
    vec![
        ("SPACE", Command::TogglePause),
        ("p", Command::TogglePause),
        ("LEFT", skip(-5.0)),
        ("RIGHT", skip(5.0)),
        ("Shift+LEFT", skip(-1.0)),
        ("Shift+RIGHT", skip(1.0)),
        ("Ctrl+LEFT", skip(-60.0)),
        ("Ctrl+RIGHT", skip(60.0)),
        // Volume, as in most players. mpv alone would move by a minute.
        ("UP", Command::VolumeBy { by: 5.0 }),
        ("DOWN", Command::VolumeBy { by: -5.0 }),
        ("0", Command::VolumeBy { by: 2.0 }),
        ("9", Command::VolumeBy { by: -2.0 }),
        ("*", Command::VolumeBy { by: 2.0 }),
        ("/", Command::VolumeBy { by: -2.0 }),
        ("m", Command::ToggleMute),
        ("]", Command::SpeedBy { by: 0.1 }),
        ("[", Command::SpeedBy { by: -0.1 }),
        ("j", Command::NextSubtitle),
        (".", Command::Frame { back: false }),
        (",", Command::Frame { back: true }),
        ("PGUP", Command::ChapterBy { by: 1 }),
        ("PGDWN", Command::ChapterBy { by: -1 }),
        ("f", Command::ToggleFullscreen),
        ("F11", Command::ToggleFullscreen),
        ("q", Command::Quit),
        ("Ctrl+q", Command::Quit),
    ]
}

pub struct Keys(HashMap<String, Command>);

impl Keys {
    /// The user's own shortcuts win.
    pub fn new(own: Vec<(String, Command)>) -> Keys {
        let window = window_shortcuts().into_iter().map(|(k, c)| (k.to_string(), c));
        Keys(window.chain(default_shortcuts()).chain(own).collect())
    }

    /// What a key does. Keys without a command of ours go to mpv, which knows many more.
    pub fn command(&self, text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Command> {
        let key = name(text, ctrl, alt, shift)?;
        Some(self.0.get(&key).cloned().unwrap_or(Command::Press { key }))
    }
}

/// Whether a key writes something. The space bar does not count: it plays.
pub fn writes(text: &str, ctrl: bool, alt: bool) -> bool {
    let letter = |c: char| !c.is_control() && !c.is_whitespace() && !('\u{e000}'..'\u{f8ff}').contains(&c);
    !ctrl && !alt && text.chars().next().is_some_and(letter)
}

/// mpv's name of a key, or nothing for keys that mean nothing alone.
fn name(text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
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

    #[test]
    fn own_shortcuts_win_and_the_rest_goes_to_mpv() {
        let keys = Keys::new(vec![("m".into(), Command::Next)]);
        assert_eq!(keys.command("m", false, false, false), Some(Command::Next));
        assert_eq!(keys.command("#", false, false, true), Some(Command::NextAudio));
        assert_eq!(keys.command("l", false, false, false), Some(Command::Press { key: "l".into() }));
    }
}
