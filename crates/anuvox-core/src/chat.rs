//! Conversations with the assistant about a film (section 9). What was said is kept as plain
//! text, which every backend understands, so that a conversation goes on with another one.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub role: Role,
    pub text: String,
    /// For an answer: the backend and model that gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Seconds since 1970.
    #[serde(default)]
    pub at: u64,
}

/// A Claude Code session that holds the same conversation. It lives in one profile's folder,
/// so another profile cannot go on with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub profile: String,
    pub id: String,
    /// How much of what was said it holds: turns after these went to another backend.
    #[serde(default)]
    pub known: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    pub said: Vec<Said>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Session>,
}

impl Conversation {
    /// The question asked last, if it has no answer yet.
    pub fn question(&self) -> Option<&str> {
        self.said.last().filter(|s| s.role == Role::User).map(|s| s.text.as_str())
    }
}
