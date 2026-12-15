//! Anuvox's own window.
//!
//! Three threads: the window (Slint, and mpv's drawing), the player (everything else), and mpv
//! itself. The window sends commands and shows the state. It never waits for the player, and
//! the player waits for the window only once, at the end.

mod awake;
mod check;
mod keys;
mod picture;
mod recent;
mod tour;
mod view;
mod window;

use anuvox_core::{
    cache::Cache,
    config::{Config, Dirs},
    library::Library,
};
use anuvox_player::{
    control::Command,
    controller::{Controller, Settings},
    inside::MpvInside,
};
use anyhow::{Context, Result};
use clap::Parser;
use picture::Handle;
use slint::ComponentHandle;
use std::{path::PathBuf, sync::mpsc::channel, time::Duration};
use tracing_subscriber::EnvFilter;

slint::include_modules!();

/// Watches films, with a dub if there is one.
#[derive(Parser)]
#[command(version, name = "anuvox-app")]
struct Args {
    /// Files, folders or links.
    items: Vec<String>,
    /// Sound output by mpv's name, for example "pulse/…".
    #[arg(long)]
    audio_device: Option<String>,
    /// Further mpv option as name=value. Can be repeated.
    #[arg(long, value_name = "NAME=VALUE")]
    mpv: Vec<String>,
    /// Plays for half a minute, writes measurements to this file and ends.
    #[arg(long, hide = true)]
    check: Option<PathBuf>,
    /// With a menu open, so that controls and glass are drawn all the time.
    #[arg(long, hide = true, requires = "check")]
    check_menu: bool,
    /// Pauses after two seconds, to see that a resting window costs nothing.
    #[arg(long, hide = true, requires = "check")]
    check_paused: bool,
    /// Clicks through every screen and saves pictures into this folder.
    #[arg(long, hide = true)]
    tour: Option<PathBuf>,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn,pulseaudio=off".into())).with_writer(std::io::stderr).init();
    let args = Args::parse();
    let dirs = Dirs::system()?;
    let config = Config::load(&dirs)?;

    let mut options = vec![("vo", "libmpv"), ("osd-bar", "no")];
    if let Some(d) = &args.audio_device {
        options.push(("audio-device", d));
    }
    for o in &args.mpv {
        options.push(o.split_once('=').with_context(|| format!("'{o}' is not name=value"))?);
    }
    let mut mpv = MpvInside::start(&options)?;
    let handle = Handle(mpv.handle());

    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("femtovg".into()).require_opengl().select().context("no window with OpenGL is possible here")?;
    let app = App::new().context("the window cannot be opened")?;
    let (send, commands) = channel();
    let (can_draw, drawing) = channel();
    let (freed, gone) = channel();
    let check = args.check.map(|file| check::Check::start(file, send.clone()));
    let state = window::connect(&app, handle, &dirs, &config, &send, window::Signals { can_draw, freed }, check)?;

    let weak = app.as_weak();
    mpv.before_close(move || {
        weak.upgrade_in_event_loop(|app| app.hide().unwrap_or_else(|e| tracing::warn!("{e}"))).ok();
        gone.recv_timeout(Duration::from_secs(5)).ok();
    });
    let player = std::thread::Builder::new().name("player".into()).spawn(move || -> Result<()> {
        // mpv switches the picture off for a film that it opens before anyone can draw it.
        if drawing.recv().is_err() {
            return Ok(()); // the window never opened
        }
        let database = dirs.data.join("anuvox.db");
        let cache = Cache::open(&database, &dirs.data.join("clips"))?;
        let settings = Settings { player: config.player, dub: config.dub, show_notices: false, silent: false };
        let mut player = Controller::new(Box::new(mpv), Library::open(&database)?, cache, settings, Box::new(anuvox_player::system_output))?;
        player.run(&commands, false, |s| state.show(s))
    })?;
    if args.check_menu {
        let weak = app.as_weak();
        // Opening a film closes menus, so it is opened after that.
        slint::Timer::single_shot(Duration::from_secs(2), move || weak.upgrade().into_iter().for_each(|app| app.set_menu("sound".into())));
    }
    if args.check_paused {
        let send = send.clone();
        slint::Timer::single_shot(Duration::from_secs(2), move || drop(send.send(Command::Pause)));
    }
    if let Some(folder) = args.tour {
        tour::start(&app, folder, args.items, send.clone(), window::state);
    } else if !args.items.is_empty() {
        send.send(Command::Open { items: args.items, add: false })?;
    }
    let shown = app.run().context("the window failed");
    send.send(Command::Quit).ok(); // fails when the player has already ended
    drop((app, send));
    let played = player.join().map_err(|_| anyhow::anyhow!("the player crashed"))?;
    shown.and(played)
}
