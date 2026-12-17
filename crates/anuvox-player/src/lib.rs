//! The player. [`controller::Controller`] is the only thing that talks to mpv; everything else
//! sends it [`control::Command`]s and reads its [`control::State`].

mod clock;
pub mod control;
pub mod controller;
mod dub;
#[cfg(feature = "libmpv")]
pub mod inside;
pub mod ipc;
mod output;
pub mod queue;
pub mod transport;

pub use output::{play_once, system_output};
