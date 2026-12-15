//! Connects the window with the player: pictures and state in, commands out.

use crate::{App, Film, Keys, check::Check, keys, picture::*};
use anuvox_core::config::Config;
use anuvox_player::control::{Command, State};
use anyhow::{Context, Result};
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use slint::{ComponentHandle, GraphicsAPI, RenderingState};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
};

/// The player's side: hands a new state to the window without waiting for it.
pub struct StateSender {
    newest: Arc<Mutex<State>>,
    on_the_way: Arc<AtomicBool>,
    app: slint::Weak<App>,
    check: Option<Sender<State>>,
}

impl StateSender {
    pub fn show(&self, s: &State) {
        *self.newest.lock().unwrap_or_else(|e| e.into_inner()) = s.clone();
        if let Some(c) = &self.check {
            c.send(s.clone()).ok();
        }
        if self.on_the_way.swap(true, Ordering::SeqCst) {
            return; // the window has not yet taken the last one and will find this one instead
        }
        let (newest, on_the_way) = (self.newest.clone(), self.on_the_way.clone());
        let show = move |app: App| {
            on_the_way.store(false, Ordering::SeqCst);
            let state = newest.lock().unwrap_or_else(|e| e.into_inner()).clone();
            take_in(&app, &state);
        };
        self.app.upgrade_in_event_loop(show).ok();
    }
}

fn take_in(app: &App, s: &State) {
    app.set_name(if s.title.is_empty() { "Anuvox".into() } else { s.title.as_str().into() });
    if app.window().is_fullscreen() != s.fullscreen {
        app.window().set_fullscreen(s.fullscreen);
    }
}

pub fn connect(app: &App, mpv: Handle, config: &Config, send: &Sender<Command>, can_draw: Sender<()>, freed: Sender<()>, check: Option<PathBuf>) -> Result<StateSender> {
    let own = config.shortcuts.iter().map(|(k, v)| Ok((k.clone(), v.clone().try_into().with_context(|| format!("shortcut '{k}' in the settings"))?)));
    let shortcuts = keys::Keys::new(own.collect::<Result<_>>()?);
    let to_player = send.clone();
    app.global::<Keys>().on_pressed(move |text, ctrl, alt, shift| shortcuts.command(&text, ctrl, alt, shift).is_some_and(|c| to_player.send(c).is_ok()));

    let check = check.map(|file| Check::start(file, send.clone()));
    let states = check.as_ref().map(Check::states);
    let check = Rc::new(RefCell::new(check));
    let (weak, mut picture) = (app.as_weak(), None::<Picture>);
    app.window()
        .set_rendering_notifier(move |step, api| {
            let Some(app) = weak.upgrade() else { return };
            match step {
                RenderingState::RenderingSetup => match set_up(&app, mpv, api) {
                    Ok(p) => {
                        picture = Some(p);
                        can_draw.send(()).ok();
                    }
                    Err(e) => {
                        tracing::error!("{e:#}");
                        slint::quit_event_loop().ok();
                    }
                },
                RenderingState::BeforeRendering => {
                    let Some(p) = &mut picture else { return };
                    let scale = app.window().scale_factor();
                    let pixels = |length: f32| (length * scale).round() as u32;
                    match p.draw(pixels(app.get_stage_width()), pixels(app.get_stage_height()), app.get_glass()) {
                        Ok(drawn) => {
                            if let Some((picture, blurred)) = drawn.images {
                                app.global::<Film>().set_picture(picture);
                                app.global::<Film>().set_blurred(blurred);
                            }
                            if let Some(c) = check.borrow_mut().as_mut() {
                                c.frame(drawn.new_picture);
                            }
                        }
                        Err(e) => tracing::error!("{e:#}"),
                    }
                }
                RenderingState::AfterRendering => picture.iter().for_each(Picture::shown),
                RenderingState::RenderingTeardown => {
                    picture = None;
                    freed.send(()).ok();
                }
                _ => {}
            }
        })
        .context("the window cannot show films")?;
    Ok(StateSender { newest: Arc::default(), on_the_way: Arc::default(), app: app.as_weak(), check: states })
}

fn set_up(app: &App, mpv: Handle, api: &GraphicsAPI<'_>) -> Result<Picture> {
    let GraphicsAPI::NativeOpenGL { get_proc_address } = api else { anyhow::bail!("the window does not draw with OpenGL") };
    let display = app.window().window_handle();
    let wayland = match display.display_handle().map(|h| h.as_raw()) {
        Ok(RawDisplayHandle::Wayland(h)) => Some(h.display.as_ptr()),
        _ => None,
    };
    let weak = app.as_weak();
    let redraw = move || {
        weak.upgrade_in_event_loop(|app| app.window().request_redraw()).ok();
    };
    Picture::new(mpv, get_proc_address, wayland, Box::new(redraw))
}
