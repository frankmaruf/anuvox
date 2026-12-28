//! Anuvox's own window.
//!
//! Three threads: the window (Slint, and mpv's drawing), the player (everything else), and mpv
//! itself. The window sends commands and shows the state. It never waits for the player, and
//! the player waits for the window only once, at the end.

// No console beside the window on Windows, except in builds for finding mistakes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod awake;
mod chat;
mod check;
mod clipboard;
mod copy;
mod drop;
mod keys;
#[cfg(target_os = "linux")]
mod now_playing;
#[cfg(unix)]
mod one;
mod page;
mod picture;
mod pin;
mod preview;
mod recent;
mod script;
mod settings;
mod tour;
mod view;
mod window;

use anuvox_core::{
    cache::Cache,
    config::{Config, Dirs},
    library::Library,
};
use anuvox_player::{
    control::{Command, Sound},
    controller::Controller,
    inside::MpvInside,
    transport::Transport,
};
use anuvox_studio::Studio;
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
    /// Dubs into this language meanwhile, to see that the work does not disturb the film.
    #[arg(long, hide = true, requires = "check", value_name = "LANGUAGE")]
    check_dub: Option<String>,
    /// Clicks through every screen and saves pictures into this folder.
    #[arg(long, hide = true)]
    tour: Option<PathBuf>,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn,pulseaudio=off".into())).with_writer(std::io::stderr).init();
    let args = Args::parse();
    #[cfg(target_os = "linux")]
    let testing = args.tour.is_some() || args.check.is_some();
    let dirs = Dirs::system()?;
    // A mistake in the settings must not keep anyone from watching a film.
    let (config, mut mistakes) = match Config::load(&dirs) {
        Ok(c) => (c, vec![]),
        Err(e) => (Config::default(), vec![format!("the settings are not used: {e:#}")]),
    };
    // A film opened from elsewhere goes to a window that is open and free, or replaces what plays
    // when that is chosen (FR-PLAY-035). Checks and walk-throughs always have a window of their own.
    #[cfg(unix)]
    let listener = match (args.tour.is_none() && args.check.is_none()).then(|| one::start(&dirs, &args.items, config.player.one_window)) {
        Some(one::Start::HandedOver) => return Ok(()),
        Some(one::Start::Window(l)) => l,
        None => None,
    };
    #[cfg(unix)]
    let busy = one::Busy::default();
    #[cfg(unix)]
    if !args.items.is_empty() {
        busy.coming();
    }

    let mut options = vec![("vo", "libmpv"), ("osd-bar", "no")];
    if let Some(d) = &args.audio_device {
        options.push(("audio-device", d));
    }
    for o in &args.mpv {
        options.push(o.split_once('=').with_context(|| format!("'{o}' is not name=value"))?);
    }
    let own: Vec<_> = config.player.mpv.clone().into_iter().collect();
    let (mut mpv, refused) = MpvInside::start_with(&options, &own)?;
    mistakes.extend(refused.into_iter().map(|r| format!("an option for mpv in the settings is wrong. {r}")));
    let versions =
        format!("Version {}, with {}. Free software under the GNU GPL, version 3 or later", env!("CARGO_PKG_VERSION"), mpv.get("mpv-version")?.as_str().unwrap_or("mpv"));
    let handle = Handle(mpv.handle());

    #[cfg(target_os = "linux")]
    drop::prepare();
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("femtovg".into()).require_opengl().select().context("no window with OpenGL is possible here")?;
    // The desktop finds the name, the icon and the file types by it: anuvox.desktop.
    #[cfg(all(unix, not(target_os = "macos")))]
    slint::set_xdg_app_id("anuvox").ok();
    let app = App::new().context("the window cannot be opened")?;
    let (send, commands) = channel();
    let (can_draw, drawing) = channel();
    let (freed, gone) = channel();
    let (new_settings, changes) = channel();
    let settings = page::for_player(&dirs, &config);
    // yt-dlp is fetched or updated beside the film, never in its way; a new one counts from
    // the next start.
    if config.online.keep_current {
        let (dirs, config) = (dirs.clone(), config.clone());
        std::thread::spawn(move || match anuvox_core::online::keep_current(&dirs, &config) {
            Ok(said) => tracing::info!("yt-dlp: {said}"),
            Err(e) => tracing::warn!("yt-dlp could not be kept current: {e:#}"),
        });
    }
    let providers: Vec<String> = config.providers.iter().map(|p| p.name.clone()).collect();
    // Keys of paid services: the system's keyring. Walks through the window and its checks use
    // the stand-in's key, in memory: the hidden screen has no keyring, and the owner's is not touched.
    let secrets: std::sync::Arc<dyn anuvox_core::secrets::Secrets> = if args.tour.is_some() || args.check.is_some() {
        use anuvox_core::secrets::Secrets;
        let m = anuvox_core::secrets::Memory::default();
        for p in &providers {
            m.set(&anuvox_core::secrets::provider_key(p), anuvox_llm::stand_in::KEY).ok();
        }
        std::sync::Arc::new(m)
    } else {
        std::sync::Arc::new(anuvox_core::secrets::Keyring)
    };
    let (page, wrong_keys) = page::Page::new(&app, &dirs, config, new_settings, versions, secrets.clone());
    mistakes.extend(wrong_keys);
    if !mistakes.is_empty() {
        window::tell(&app, &mistakes.join("\n"));
    }
    chat::start(&app, &dirs, secrets.clone());
    let check = args.check.map(|file| check::Check::start(file, send.clone()));
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut state = window::connect(&app, handle, &dirs, &page, &send, window::Signals { can_draw, freed }, check)?;
    // Checks and walk-throughs must not take the media keys from what the user listens to;
    // tools/hidden-screen.sh says so for every window on it.
    #[cfg(target_os = "linux")]
    if !testing && std::env::var_os("ANUVOX_NO_MEDIA_KEYS").is_none() {
        let weak = app.as_weak();
        state.tell_desktop(now_playing::start(send.clone(), move || drop(weak.upgrade_in_event_loop(|app| app.window().set_minimized(false)))));
    }

    let weak = app.as_weak();
    let pictures = clipboard::start(move |problem| drop(weak.upgrade_in_event_loop(move |app| window::tell(&app, &problem))));
    let weak = app.as_weak();
    mpv.before_close(move || {
        weak.upgrade_in_event_loop(|app| app.hide().unwrap_or_else(|e| tracing::warn!("{e}"))).ok();
        gone.recv_timeout(Duration::from_secs(5)).ok();
    });
    let for_script = app.as_weak();
    #[cfg(unix)]
    let has_film = busy.clone();
    let for_studio = secrets.clone();
    let player = std::thread::Builder::new().name("player".into()).spawn(move || -> Result<()> {
        // mpv switches the picture off for a film that it opens before anyone can draw it.
        if drawing.recv().is_err() {
            return Ok(()); // the window never opened
        }
        let database = dirs.data.join("anuvox.db");
        let cache = Cache::open(&database, &dirs.data.join("clips"))?;
        let mut player = Controller::new(Box::new(mpv), Library::open(&database)?, cache, settings, Box::new(anuvox_player::system_output))?;
        player.follow_settings(changes);
        player.use_dubber(Box::new(Studio::start(&dirs, for_studio)?));
        player.show_script_with(Box::new(move |dub| drop(for_script.upgrade_in_event_loop(move |app| script::show(&app, dub)))));
        player.copy_pictures_with(Box::new(move |png| drop(pictures.send(png))));
        player.run(&commands, false, |s| {
            #[cfg(unix)]
            has_film.film(s.status != anuvox_player::control::Status::Idle);
            state.show(s)
        })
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
    if let Some(language) = args.check_dub {
        // Once the film plays: one from the internet takes some seconds to open.
        let (send, timer) = (send.clone(), Box::leak(Box::new(slint::Timer::default())));
        let mut sent = false;
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(200), move || {
            let s = window::state();
            if !sent && s.status == anuvox_player::control::Status::Playing && s.duration > 0.0 {
                sent = true;
                send.send(Command::Sound { to: Sound::Dub(language.clone()) }).ok();
            }
        });
    }
    #[cfg(unix)]
    let listening = listener.map(|(l, path)| {
        let weak = app.as_weak();
        one::listen(l, send.clone(), busy, move || drop(weak.upgrade_in_event_loop(|app| app.window().set_minimized(false))));
        path
    });
    if let Some(folder) = args.tour {
        tour::start(&app, folder, args.items, send.clone(), window::state);
    } else if !args.items.is_empty() {
        send.send(Command::Open { items: args.items, add: false })?;
    }
    let shown = app.run().context("the window failed");
    #[cfg(unix)]
    if let Some(path) = listening {
        std::fs::remove_file(path).ok();
    }
    #[cfg(target_os = "linux")]
    drop::end();
    page.write_waiting(); // a slider moved just before the end
    copy::end();
    send.send(Command::Quit).ok(); // fails when the player has already ended
    drop((app, send));
    let played = player.join().map_err(|_| anyhow::anyhow!("the player crashed"))?;
    shown.and(played)
}
