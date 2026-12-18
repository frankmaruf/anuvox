//! The connection to mpv. Everything above it neither knows nor cares whether mpv runs as a
//! program of its own or as a library inside Anuvox.

use anyhow::Result;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Property(String, Value),
    /// A file is open and its tracks are known.
    Loaded,
    /// Playback runs, also again after a seek.
    Running,
    Seeking,
    Ended {
        reason: End,
        error: Option<String>,
    },
    /// Sent by a key binding.
    Message(Vec<String>),
    /// A message mpv logged: the part of mpv it comes from, and its text.
    Log(String, String),
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Played to the end.
    Finished,
    Failed,
    /// Stopped or replaced on purpose.
    Stopped,
}

pub trait Transport: Send {
    fn command(&mut self, args: &[&str]) -> Result<()>;
    fn set(&mut self, property: &str, value: Value) -> Result<()>;
    fn get(&mut self, property: &str) -> Result<Value>;
    /// Reports the property now and at every change.
    fn observe(&mut self, property: &str) -> Result<()>;
    /// Sends mpv's messages of this level and the more serious ones as events.
    fn listen(&mut self, level: &str) -> Result<()>;
    /// The next event, if there is one. Never waits.
    fn next_event(&mut self) -> Option<Event>;
    /// Ends mpv and waits for it.
    fn close(&mut self);
}

/// The same behaviour on every computer: no settings of a separately installed mpv apply, and
/// mpv's own memory is off, because Anuvox remembers more and better.
pub(crate) const OPTIONS: &[(&str, &str)] = &[
    ("config", "no"),
    ("idle", "yes"),
    ("resume-playback", "no"),
    ("save-position-on-quit", "no"),
    ("keep-open", "no"),
    // Above full, mpv's volume comes after every filter and clips; louder is the booster's.
    ("volume-max", "100"),
    ("sub-auto", "fuzzy"),
    ("audio-file-auto", "no"),
    ("audio-pitch-correction", "yes"),
    ("volume-gain", "0"),
    // Off by default when mpv runs as a library.
    ("input-default-bindings", "yes"),
];

/// Reads an mpv event in its JSON form.
pub(crate) fn event(v: &Value) -> Option<Event> {
    Some(match v["event"].as_str()? {
        "property-change" => Event::Property(v["name"].as_str()?.into(), v["data"].clone()),
        "file-loaded" => Event::Loaded,
        "playback-restart" => Event::Running,
        "seek" => Event::Seeking,
        "end-file" => {
            let reason = match v["reason"].as_str() {
                Some("eof") => End::Finished,
                Some("error") => End::Failed,
                _ => End::Stopped,
            };
            Event::Ended { reason, error: v["file_error"].as_str().map(Into::into) }
        }
        "log-message" => Event::Log(v["prefix"].as_str()?.into(), v["text"].as_str()?.trim_end().into()),
        "client-message" => Event::Message(v["args"].as_array()?.iter().filter_map(|a| a.as_str().map(Into::into)).collect()),
        "shutdown" => Event::Closed,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_events_and_ignores_new_ones() {
        assert_eq!(event(&json!({"event": "property-change", "name": "pause", "data": true, "id": 1})), Some(Event::Property("pause".into(), json!(true))));
        assert_eq!(
            event(&json!({"event": "end-file", "reason": "error", "file_error": "no such file"})),
            Some(Event::Ended { reason: End::Failed, error: Some("no such file".into()) })
        );
        assert_eq!(event(&json!({"event": "end-file", "reason": "redirect"})), Some(Event::Ended { reason: End::Stopped, error: None }));
        assert_eq!(
            event(&json!({"event": "log-message", "prefix": "cplayer", "level": "error", "text": "Failed to open https://a.b/c.\n"})),
            Some(Event::Log("cplayer".into(), "Failed to open https://a.b/c.".into()))
        );
        assert_eq!(event(&json!({"event": "client-message", "args": ["anuvox", "{}"]})), Some(Event::Message(vec!["anuvox".into(), "{}".into()])));
        assert_eq!(event(&json!({"event": "brand-new"})), None);
        assert_eq!(event(&json!({"error": "success"})), None);
    }
}
