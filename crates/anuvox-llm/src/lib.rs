//! Language model backends: the user's own Claude Code installation, and services reached with a key.

pub mod anthropic_api;
pub mod api_translator;
pub mod chat;
pub mod claude_assistant;
pub mod claude_code;
pub mod local_server;
pub mod openai;
mod process;
pub mod spending;
pub mod stand_in;
pub(crate) mod translation;
