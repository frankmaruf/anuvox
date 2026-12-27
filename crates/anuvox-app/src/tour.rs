//! Clicks through the whole window like a person would and saves a picture of every screen
//! (`--tour FOLDER`). For checking by eye that everything looks right, and by itself that the
//! buttons do what they say.

use crate::{App, Chat, Guide, Player, Preview, Script, Settings, view};
use anuvox_core::config::{Config, Dirs, Enhance};
use anuvox_player::control::{Command, Sleep, Sound, State, Status, TrackKind};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString, Timer, TimerMode,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::mpsc::Sender, time::Duration};

type Step = (&'static str, u64, Box<dyn Fn(&App)>, Box<dyn Fn(&App) -> bool>);

fn at(app: &App, event: fn(LogicalPosition) -> WindowEvent, x: f32, y: f32) {
    app.window().dispatch_event(event(LogicalPosition::new(x, y)));
}

fn point(app: &App, x: f32, y: f32) {
    at(app, |position| WindowEvent::PointerMoved { position }, x, y);
}

fn click(app: &App, x: f32, y: f32) {
    at(app, |position| WindowEvent::PointerMoved { position }, x, y);
    at(app, |position| WindowEvent::PointerPressed { position, button: PointerEventButton::Left }, x, y);
    at(app, |position| WindowEvent::PointerReleased { position, button: PointerEventButton::Left }, x, y);
}

/// A place on the island, counted from its middle and its top.
fn island(app: &App, from_middle: f32, y: f32) -> (f32, f32) {
    (app.get_stage_width() / 2.0 + from_middle, app.get_stage_height() - 140.0 + y)
}

fn key(app: &App, text: &str) {
    app.window().dispatch_event(WindowEvent::KeyPressed { text: text.into() });
    app.window().dispatch_event(WindowEvent::KeyReleased { text: text.into() });
}

/// How the stand-in Claude Code that answers questions behaves (tools/stand-ins/claude).
fn behave(how: &str) {
    let Ok(config) = Dirs::system().and_then(|d| Config::load(&d)) else { return };
    let profile = if config.assistant.profile.is_empty() { &config.translation.profile } else { &config.assistant.profile };
    if let Some(p) = config.claude_profiles.iter().find(|p| p.name == *profile) {
        std::fs::write(p.config_dir.join("behave"), how).ok();
    }
}

thread_local! {
    /// Where the film was before a jump.
    static BEFORE: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn image_size(file: &str) -> Option<(u32, u32)> {
    png_size(&std::fs::read(file).ok()?)
}

/// What another program gets when it asks for the copied picture.
fn pasted_picture() -> Option<(u32, u32)> {
    png_size(&std::process::Command::new("wl-paste").args(["--type", "image/png"]).output().ok()?.stdout)
}

/// Width and height of a PNG file.
fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?))
}

/// What the button beside the Bengali voice says.
fn voice_button(app: &App) -> SharedString {
    app.global::<Settings>().get_rows().iter().find(|r| r.id == "voice:bn").map(|r| r.text).unwrap_or_default()
}

/// How bright the island is where it lies over the film, 0 to 255.
fn glass(app: &App) -> Option<u32> {
    let (shot, scale) = (app.window().take_snapshot().ok()?, app.window().scale_factor());
    let (x, y) = island(app, -250.0, 8.0);
    let at = (y * scale) as u32 * shot.width() + (x * scale) as u32;
    shot.as_slice().get(at as usize).map(|p| (u32::from(p.r) + u32::from(p.g) + u32::from(p.b)) / 3)
}

thread_local! {
    /// The film as it was drawn before it was enhanced.
    static PLAIN: RefCell<Vec<u8>> = const { RefCell::new(vec![]) };
}

thread_local! {
    /// A picture saved while the film was enhanced.
    static SAVED: RefCell<Vec<u8>> = const { RefCell::new(vec![]) };
}

/// The picture that was saved last.
fn saved(s: &State) -> Vec<u8> {
    let file = s.notice.as_ref().and_then(|n| n.1.strip_prefix("Saved "));
    file.and_then(|f| std::fs::read(f).ok()).unwrap_or_default()
}

/// The middle of the film as it is drawn now, where nothing lies over it.
fn film(app: &App) -> Vec<u8> {
    let (Ok(shot), scale) = (app.window().take_snapshot(), app.window().scale_factor()) else { return vec![] };
    let at = |x: f32| (x * scale) as usize;
    let rows = shot.as_slice().chunks(shot.width() as usize).skip(at(200.0)).take(at(280.0));
    rows.flat_map(|r| &r[at(200.0)..at(850.0)]).flat_map(|p| [p.r, p.g, p.b]).collect()
}

/// How far the film is from what it was before it was enhanced, from 0 to 255.
fn enhanced(app: &App) -> f64 {
    let far = PLAIN.with_borrow(|plain| {
        let sum: u64 = film(app).iter().zip(plain).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        sum as f64 / plain.len().max(1) as f64
    });
    println!("       the film differs by {far:.3}");
    far
}

/// The settings file as it is now.
fn file() -> String {
    Dirs::system().and_then(|d| Ok(std::fs::read_to_string(Config::path(&d))?)).unwrap_or_default()
}

pub fn start(app: &App, folder: PathBuf, items: Vec<String>, send: Sender<Command>, state: fn() -> State) {
    let press = |from_middle: f32, y: f32| -> Box<dyn Fn(&App)> {
        Box::new(move |app| {
            let (x, y) = island(app, from_middle, y);
            click(app, x, y);
        })
    };
    let menu = |name: &'static str| -> Box<dyn Fn(&App) -> bool> { Box::new(move |app| app.get_menu() == name) };
    let special = |k: Key| -> Box<dyn Fn(&App)> { Box::new(move |app| key(app, &SharedString::from(k))) };
    let letter = |k: &'static str| -> Box<dyn Fn(&App)> { Box::new(move |app| key(app, k)) };
    let playing = || -> Box<dyn Fn(&App) -> bool> { Box::new(move |_| state().status == Status::Playing) };
    let paused = || -> Box<dyn Fn(&App) -> bool> { Box::new(move |_| state().status == Status::Paused) };
    let (dark, bright, rest) = (send.clone(), send.clone(), send.clone());
    let (open, close, typed, count) = (send.clone(), send.clone(), items.last().cloned().unwrap_or_default(), items.len());
    // The last film has no dub, so its dub button asks for a language when none is chosen.
    let (undubbed, guided, stop) = (items.last().cloned().unwrap_or_default(), send.clone(), send.clone());
    // Name, how long to wait before looking, what to do, what must be true then.
    #[rustfmt::skip]
    let steps: Vec<Step> = vec![
        ("start", 2500, Box::new(|_| ()), Box::new(|app| app.global::<Player>().get_recent().row_count() > 0)),
        // What tools/window-tour.sh has copied, with the clipboard of the real desktop.
        ("copied-elsewhere", 1800, Box::new(|app| {
            app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            key(app, "v");
            app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        }), Box::new(move |_| std::env::var_os("ANUVOX_COPIED").is_none() || state().status == Status::Playing)),
        ("closed-again", 900, Box::new(move |_| drop(close.send(Command::Close))), Box::new(move |_| state().status == Status::Idle)),
        ("q-is-a-letter-here", 400, letter("q"), Box::new(|app| app.get_typed() == "q")),
        ("field-left", 400, special(Key::Escape), Box::new(|app| app.get_typed().is_empty())),
        ("keys-after-the-field", 400, letter("x"), Box::new(|app| app.get_typed() == "x")),
        ("typed", 1800, Box::new(move |app| {
            click(app, 500.0, 254.0);
            key(app, &SharedString::from(Key::Backspace));
            typed.chars().for_each(|c| key(app, &c.to_string()));
            key(app, &SharedString::from(Key::Return));
        }), playing()),
        ("keys-after-typing", 500, letter(" "), paused()),
        ("player", 2500, Box::new(move |_| drop(open.send(Command::Open { items: items.clone(), add: false }))), playing()),
        // Beside the buttons but inside their boxes, a click does nothing to the film.
        ("box-touched", 700, press(-180.0, 74.0), playing()),
        ("top-box-touched", 700, Box::new(|app| click(app, app.get_stage_width() - 30.0, 50.0)), playing()),
        ("name-touched", 700, Box::new(|app| click(app, 60.0, 50.0)), playing()),
        // Nor when they have just gone, or are not there yet: they come instead.
        ("box-asleep", 4500, Box::new(|app| point(app, 640.0, 300.0)), Box::new(|app| !app.get_glass())),
        ("box-woken", 700, press(-180.0, 74.0), Box::new(move |app| app.get_glass() && state().status == Status::Playing)),
        ("box-asleep-again", 4500, Box::new(|app| point(app, 640.0, 300.0)), Box::new(|app| !app.get_glass())),
        ("play-button-woken", 700, press(0.0, 74.0), Box::new(move |app| app.get_glass() && state().status == Status::Playing)),
        ("film-touched", 700, Box::new(|app| click(app, 640.0, 200.0)), paused()),
        ("film-touched-again", 700, Box::new(|app| click(app, 640.0, 200.0)), playing()),
        ("paused", 500, press(0.0, 74.0), paused()),
        // Right of the bar: the film's length, and after a click what is left, also while the film rests.
        ("time-left", 500, press(316.0, 26.0), Box::new(move |app| {
            let (p, s) = (app.global::<Player>(), state());
            let left: String = p.get_left().iter().map(String::from).collect();
            // Counted when the shown second last changed, so up to a second more than now.
            let fits = [0.0, 1.0].iter().any(|late| left == format!("-{}", view::clock(s.duration - s.position + late)));
            let fine = p.get_show_left() && file().contains("time_left = true") && s.status == Status::Paused && fits;
            if !fine {
                eprintln!("time-left: shown {}, {left:?} at {} of {}, in the file {}", p.get_show_left(), s.position, s.duration, file().contains("time_left"));
            }
            fine
        })),
        ("length-again", 500, press(316.0, 26.0), Box::new(move |app| {
            let p = app.global::<Player>();
            !p.get_show_left() && !file().contains("time_left") && p.get_length().iter().map(String::from).collect::<String>() == view::clock(state().duration)
        })),
        ("playing", 500, press(0.0, 74.0), playing()),
        // The picture dragged moves the window (here there is no real pointer to move it with);
        // the press does not count as a click, so the film goes on.
        ("dragged-by-the-picture", 600, Box::new(|app| {
            let (x, y) = (app.get_stage_width() / 2.0, 260.0);
            point(app, x, y);
            at(app, |position| WindowEvent::PointerPressed { position, button: PointerEventButton::Left }, x, y);
            point(app, x + 40.0, y + 20.0);
            at(app, |position| WindowEvent::PointerReleased { position, button: PointerEventButton::Left }, x + 40.0, y + 20.0);
        }), playing()),
        ("seek", 700, press(0.0, 26.0), Box::new(move |_| (state().position / state().duration - 0.5).abs() < 0.02)),
        ("volume", 500, press(360.0 - 202.0, 74.0), menu("volume")),
        ("sound", 500, press(360.0 - 160.0, 74.0), menu("sound")),
        // Kept on for the rest of the walk, so that the dub is heard through them too.
        ("clear-speech", 800, Box::new(|app| app.global::<Player>().invoke_act("toggle_clear_speech".into())), Box::new(move |app| state().clear_speech && app.get_menu() == "sound")),
        ("boosted", 800, Box::new(|app| app.global::<Player>().invoke_set_booster(250.0)), Box::new(move |_| state().booster == 250.0 && state().status == Status::Playing)),
        // The sound's delay, typed, then moved by the button; the film has its keys again after Enter.
        ("delay-clicked", 400, press(274.0, -84.0), Box::new(move |app| app.get_menu() == "sound" && state().audio_delay == 0.0)),
        ("delay-typed", 600, Box::new(|app| {
            "-230".chars().for_each(|c| key(app, &c.to_string()));
            key(app, &SharedString::from(Key::Return));
        }), Box::new(move |app| state().audio_delay == -0.23 && app.global::<Player>().get_audio_delay() == "-230 ms")),
        ("delay-by-the-button", 600, press(328.0, -84.0), Box::new(move |app| state().audio_delay == -0.18 && app.global::<Player>().get_audio_delay() == "-180 ms")),
        ("keys-after-the-delay", 500, letter(" "), paused()),
        ("keys-after-the-delay-again", 500, letter(" "), playing()),
        ("delay-clicked-again", 400, press(274.0, -84.0), menu("sound")),
        ("delay-nonsense", 600, Box::new(|app| {
            "m".chars().for_each(|c| key(app, &c.to_string()));
            key(app, &SharedString::from(Key::Return));
        }), Box::new(move |app| state().audio_delay == -0.18 && !state().muted && app.global::<Player>().get_notice().contains("milliseconds"))),
        ("delay-clicked-to-reset", 400, press(274.0, -84.0), menu("sound")),
        ("delay-none", 600, Box::new(|app| {
            key(app, "0");
            key(app, &SharedString::from(Key::Return));
        }), Box::new(move |_| state().audio_delay == 0.0)),
        // A menu closed while its field has the keys: they go back to the film.
        ("delay-clicked-and-left", 400, press(274.0, -84.0), menu("sound")),
        ("delay-left", 500, Box::new(|app| click(app, 100.0, 300.0)), menu("")),
        ("keys-after-the-menu", 500, letter(" "), paused()),
        ("keys-after-the-menu-again", 500, letter(" "), playing()),
        ("subtitles", 500, press(360.0 - 118.0, 74.0), menu("subtitles")),
        ("speed", 500, press(360.0 - 78.0, 74.0), menu("speed")),
        ("closed-by-click-beside", 400, Box::new(|app| click(app, 100.0, 300.0)), Box::new(move |app| app.get_menu().is_empty() && state().status == Status::Playing)),
        ("full-volume", 300, special(Key::UpArrow), Box::new(move |_| state().volume == 100.0 && state().notice.is_some_and(|n| n.1.contains("Sound booster")))),
        ("quieter", 300, special(Key::DownArrow), Box::new(move |_| state().volume == 95.0)),
        ("more", 500, Box::new(|app| click(app, app.get_stage_width() - 52.0, 50.0)), menu("more")),
        ("escape", 300, special(Key::Escape), menu("")),
        ("saved", 1500, letter("s"), Box::new(move |_| state().notice.is_some_and(|n| n.1.strip_prefix("Saved ").and_then(image_size) == Some((1280, 720))))),
        ("picture-copied", 1500, Box::new(|app| {
            if std::env::var_os("ANUVOX_COPIED").is_none() {
                return; // on a real desktop this would replace what the user has copied
            }
            app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            key(app, "c");
            app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        }), Box::new(|_| std::env::var_os("ANUVOX_COPIED").is_none() || pasted_picture() == Some((1280, 720)))),
        // Made by tools/window-tour.sh: twelve, fifty seconds each.
        ("chapters", 500, letter("c"), Box::new(|app| app.get_menu() == "chapters" && app.global::<Player>().get_chapter_rows().row_count() == 12)),
        ("chapter-chosen", 700, Box::new(|app| click(app, app.get_stage_width() - 180.0, 551.0)), Box::new(move |app| app.get_menu().is_empty() && (500.0..503.0).contains(&state().position))),
        // Over the seek bar: a picture of the place under the pointer, gone when that leaves.
        ("seek-bar-picture", 2500, Box::new(|app| {
            let (x, y) = island(app, 60.0, 26.0);
            point(app, x, y);
        }), Box::new(|app| app.get_bar_pointed() && app.global::<Preview>().get_ready() && app.global::<Preview>().get_picture().size().width == 288)),
        ("seek-bar-left", 400, Box::new(|app| point(app, 600.0, 300.0)), Box::new(|app| !app.get_bar_pointed() && !app.global::<Preview>().get_ready())),
        ("part-started", 1500, letter("l"), Box::new(move |_| state().part.is_some_and(|p| p.to.is_none()))),
        ("part-repeated", 600, letter("l"), Box::new(move |app| {
            let p = app.global::<Player>();
            state().part.is_some_and(|p| p.to.is_some_and(|to| to > p.from)) && p.get_part_to() > p.get_part_from() && p.get_part_name() == "Stop repeating"
        })),
        ("on-top", 700, Box::new(|app| {
            app.set_menu("".into());
            click(app, app.get_stage_width() - 272.0, 50.0);
        }), Box::new(|app| app.global::<Player>().get_on_top() && file().contains("on_top = true"))),
        ("on-top-no-more", 700, Box::new(|app| app.global::<Player>().invoke_toggle_on_top()), Box::new(|app| !app.global::<Player>().get_on_top() && !file().contains("on_top"))),
        // Enhancing, on a resting film: every level is seen in the picture, and gone while compared.
        ("enhance-rest", 1500, Box::new(move |_| [Command::Pause, Command::Seek { to: 72.0, rough: false }].into_iter().for_each(|c| drop(rest.send(c)))), Box::new(|app| {
            PLAIN.set(film(app));
            PLAIN.with_borrow(|p| !p.is_empty())
        })),
        ("enhance-menu", 600, Box::new(|app| click(app, app.get_stage_width() - 316.0, 50.0)), menu("enhance")),
        ("enhance-light", 900, Box::new(|app| click(app, app.get_stage_width() - 200.0, 212.0)), Box::new(move |app| file().contains("enhance = \"light\"") && state().enhance == Enhance::Light && enhanced(app) > 0.1)),
        ("enhance-strong", 900, Box::new(|app| click(app, app.get_stage_width() - 200.0, 268.0)), Box::new(move |app| file().contains("enhance = \"strong\"") && state().enhance == Enhance::Strong && enhanced(app) > 0.4)),
        // Saved pictures are of the film itself.
        ("enhance-saved", 1500, letter("S"), Box::new(move |_| {
            SAVED.set(saved(&state()));
            SAVED.with_borrow(|s| !s.is_empty())
        })),
        ("enhance-held", 900, Box::new(|app| {
            let (x, y) = (app.get_stage_width() - 200.0, 316.0);
            point(app, x, y);
            at(app, |position| WindowEvent::PointerPressed { position, button: PointerEventButton::Left }, x, y);
        }), Box::new(move |app| app.get_comparing() && state().enhance == Enhance::Off && enhanced(app) < 0.02)),
        ("enhance-let-go", 900, Box::new(|app| at(app, |position| WindowEvent::PointerReleased { position, button: PointerEventButton::Left }, app.get_stage_width() - 200.0, 316.0)), Box::new(|app| !app.get_comparing() && app.get_menu() == "enhance" && enhanced(app) > 0.4)),
        ("enhance-key-held", 900, Box::new(|app| {
            app.set_menu("".into());
            (0..5).for_each(|_| app.window().dispatch_event(WindowEvent::KeyPressed { text: "b".into() })); // as it repeats
        }), Box::new(|app| app.get_comparing() && enhanced(app) < 0.02)),
        ("enhance-key-let-go", 900, Box::new(|app| app.window().dispatch_event(WindowEvent::KeyReleased { text: "b".into() })), Box::new(|app| !app.get_comparing() && enhanced(app) > 0.4)),
        ("enhance-key-off", 900, Box::new(|app| {
            app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            key(app, "e");
            app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        }), Box::new(move |app| !file().contains("enhance") && state().enhance == Enhance::Off && enhanced(app) < 0.02)),
        ("enhance-off-saved", 1500, letter("S"), Box::new(move |_| SAVED.with_borrow(|s| !s.is_empty() && *s == saved(&state())))),
        ("enhance-over", 500, letter(" "), playing()),
        ("mini", 1200, Box::new(|app| app.global::<Player>().invoke_mini(true)), Box::new(|app| {
            let size = app.window().size().to_logical(app.window().scale_factor());
            app.get_mini() && (size.width - 480.0).abs() < 3.0 && size.height < 400.0
        })),
        ("mini-left", 1200, Box::new(|app| key(app, &SharedString::from(Key::Escape))), Box::new(|app| {
            let size = app.window().size().to_logical(app.window().scale_factor());
            !app.get_mini() && (size.width - 1280.0).abs() < 3.0 && (size.height - 720.0).abs() < 3.0
        })),
        // Back by its own button, which goes with the small player: nothing stays lit, and the controls go.
        ("mini-again", 1200, Box::new(|app| app.global::<Player>().invoke_mini(true)), Box::new(|app| app.get_mini())),
        ("mini-left-by-button", 1200, Box::new(|app| click(app, app.get_stage_width() - 26.0, 26.0)), Box::new(|app| !app.get_mini())),
        ("mini-button-forgotten", 4500, Box::new(|_| ()), Box::new(|app| !app.get_mini() && !app.get_glass())),
        ("controls-back", 500, Box::new(|app| point(app, 640.0, 300.0)), Box::new(|app| app.get_glass())),
        ("sleep-row", 500, Box::new(|app| click(app, app.get_stage_width() - 52.0, 50.0)), menu("more")),
        ("sleep-menu", 500, Box::new(|app| app.set_menu("sleep".into())), Box::new(|app| app.get_menu() == "sleep" && app.global::<Player>().get_sleeps().row_count() == 8)),
        ("sleep-chosen", 700, Box::new(|app| {
            app.set_menu("".into());
            app.global::<Player>().invoke_choose_sleep(30);
        }), Box::new(move |app| state().sleep == Sleep::In(1800.0) && app.global::<Player>().get_sleep_text() == "Pauses in 30 min")),
        ("sleep-off-part-off", 700, Box::new(|app| {
            app.global::<Player>().invoke_choose_sleep(0);
            key(app, "l");
            point(app, 610.0, 300.0);
        }), Box::new(move |_| state().sleep == Sleep::Off && state().part.is_none() && state().status == Status::Playing)),
        // Through the glass one sees the film as it is now: a dark scene, then a camera flash.
        ("glass-dark", 900, Box::new(move |_| [Command::Pause, Command::Seek { to: 355.0, rough: false }].into_iter().for_each(|c| drop(dark.send(c)))), Box::new(|app| glass(app).is_some_and(|x| x < 40))),
        ("glass-bright", 900, Box::new(move |_| drop(bright.send(Command::Seek { to: 358.7, rough: false }))), Box::new(|app| glass(app).is_some_and(|x| x > 50))),
        ("glass-again", 500, Box::new(move |app| {
            key(app, " ");
            point(app, 600.0, 300.0); // or the controls are gone by the next step
        }), playing()),
        ("pasted-nonsense", 700, Box::new(|app| app.global::<Player>().invoke_open_item("some words".into())), Box::new(move |_| state().status == Status::Playing && state().queue.len() == count)),
        ("queue", 700, Box::new(|app| click(app, app.get_stage_width() - 140.0, 50.0)), Box::new(|app| app.get_side() == "queue" && app.get_stage_width() < 1000.0)),
        ("facts", 700, letter("i"), Box::new(|app| app.get_figures() && app.global::<Player>().get_statistics().contains("720"))),
        // The button vanishes under the pointer, and its hint must go with it.
        ("removed-under-the-pointer", 5000, Box::new(move |app| {
            let (x, y) = (app.get_stage_width(), 120.0 + 52.0 * (count - 1) as f32 + 25.0);
            key(app, "i");
            point(app, x + 100.0, y);
            click(app, x + 400.0 - 12.0 - 24.0, y);
            point(app, 300.0, 300.0);
        }), Box::new(move |app| state().queue.len() == count - 1 && !app.get_glass())),
        ("full-screen", 900, Box::new(|app| {
            app.set_side("".into());
            click(app, 300.0, 200.0);
            click(app, 300.0, 200.0);
        }), Box::new(move |_| state().fullscreen && state().status == Status::Playing)),
        ("window-again-by-key", 900, letter("f"), Box::new(move |_| !state().fullscreen)),
        // The button is elsewhere once the window has grown, and the mouse has not moved.
        ("full-screen-by-button", 1200, press(324.0, 74.0), Box::new(move |_| state().fullscreen)),
        ("full-screen-button-forgotten", 4500, Box::new(|_| ()), Box::new(move |app| state().fullscreen && !app.get_glass())),
        ("window-again", 900, letter("f"), Box::new(move |_| !state().fullscreen)),
        ("narrow", 900, Box::new(move |app| {
            app.window().set_size(LogicalSize::new(600.0, 400.0));
            point(app, 310.0, 90.0);
        }), Box::new(|app| (app.get_stage_width() - 600.0).abs() < 1.0)),
        ("narrow-menu", 600, press(284.0 - 160.0, 74.0), menu("sound")),
        ("wide", 900, Box::new(|app| {
            key(app, &SharedString::from(Key::Escape));
            app.window().set_size(LogicalSize::new(1280.0, 720.0));
        }), menu("")),
        // Longer than the controls stay by themselves: under a resting pointer they must not go.
        ("resting-on-play", 4500, Box::new(move |app| {
            let (x, y) = island(app, 0.0, 74.0);
            point(app, x, 300.0);
            point(app, x, y);
        }), Box::new(|app| app.get_glass())),
        // Settings: the film plays on, or waits if chosen; no key reaches it, and changes go into the file and the film.
        ("settings", 600, Box::new(move |app| { point(app, 640.0, 300.0); click(app, app.get_stage_width() - 96.0, 50.0) }), Box::new(move |app| app.get_settings() && state().status == Status::Playing)),
        ("settings-rest", 500, Box::new(|app| { key(app, "q"); key(app, " "); key(app, "m") }), Box::new(move |app| app.get_settings() && state().status == Status::Playing && !state().muted)),
        ("settings-pause-chosen", 900, Box::new(|app| {
            app.global::<Settings>().invoke_switch("pause_in_settings".into(), true);
            app.invoke_close_settings();
        }), Box::new(move |app| !app.get_settings() && state().status == Status::Playing && file().contains("pause_in_settings = true"))),
        ("settings-paused", 900, Box::new(|app| { point(app, 640.0, 300.0); click(app, app.get_stage_width() - 96.0, 50.0) }), Box::new(move |app| app.get_settings() && state().status == Status::Paused)),
        ("settings-picture", 600, Box::new(|app| { click(app, 84.0, 155.0); click(app, 1153.0, 130.0) }), Box::new(|_| file().contains("hardware_decoding = false"))),
        // From here with real clicks at the places a person would click.
        ("settings-playback", 700, Box::new(|app| { click(app, 100.0, 109.0); click(app, 1022.0, 403.0) }), Box::new(|_| file().contains("wheel = \"seek\""))),
        ("settings-languages", 900, Box::new(|app| {
            click(app, 100.0, 201.0);
            click(app, 1128.0, 126.0);
            click(app, 600.0, 280.0);
            click(app, 600.0, 148.0);
        }), Box::new(|_| file().contains("audio_languages = [\"ja\", \"bn\"]"))),
        ("settings-subtitles", 700, Box::new(|app| {
            key(app, &SharedString::from(Key::Escape));
            click(app, 100.0, 247.0);
            click(app, 1157.0, 196.0);
        }), Box::new(|app| app.get_settings() && app.global::<Settings>().get_list().is_empty() && file().contains("subtitle_size = 1.1"))),
        ("settings-dubbing", 900, Box::new(|app| {
            click(app, 100.0, 293.0);
            click(app, 752.0, 146.0);
            click(app, 1030.0, 250.0);
        }), Box::new(|_| file().contains("dub_language = \"hi\"") && file().contains("duck_level = 0.5"))),
        ("settings-voices", 1500, Box::new(|app| at(app, |position| WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -420.0 }, 800.0, 400.0)), Box::new(|app| {
            let (rows, login) = (app.global::<Settings>().get_rows(), "someone@example.org, max plan");
            rows.iter().any(|r| r.id == "profile" && r.at == 1 && r.notes.row_data(1).is_some_and(|n| n == login))
                && rows.iter().any(|r| r.id == "needs" && r.note.contains("OmniVoice"))
        })),
        ("settings-profile", 1200, Box::new(|app| app.global::<Settings>().invoke_pick("profile".into(), 2)), Box::new(|_| file().contains("profile = \"other\""))),
        ("settings-voice-tried", 250, Box::new(|app| app.global::<Settings>().invoke_press("voice:bn".into())), Box::new(move |app| voice_button(app) == "One moment")),
        ("settings-voice-heard", 3000, Box::new(|_| ()), Box::new(move |app| voice_button(app) == "Listen" && state().notice.is_none_or(|n| !n.1.contains("voice")))),
        // Another translator: a service with a key, apart from the assistant; its model is chosen.
        ("settings-translate-with", 1200, Box::new(|app| app.global::<Settings>().invoke_pick("translate_with".into(), 2)), Box::new(|app| {
            let rows = app.global::<Settings>().get_rows();
            file().contains("provider = \"Stand-in\"") && !file().contains("backend =")
                && rows.iter().any(|r| r.id == "translation_model" && r.text.is_empty())
                && rows.iter().any(|r| r.id == "translation_key" && r.kind == "secret" && r.text == "••••cdef")
                && !rows.iter().any(|r| r.id == "profile")
        })),
        // A model's name counts on Enter only: half typed, it could name another, dearer model.
        ("settings-translate-typed", 1000, Box::new(|app| app.global::<Settings>().invoke_typing("translation_model".into(), "stand-in".into())), Box::new(|_| {
            !file().contains("provider_model")
        })),
        // Its key, entered here, goes to the keyring, never into the file.
        ("settings-translate-key", 1500, Box::new(|app| app.global::<Settings>().invoke_secret("translation_key".into(), "sk-tour-sentinel-7c3e".into())), Box::new(|app| {
            !file().contains("sk-tour-sentinel") && app.global::<Settings>().get_rows().iter().any(|r| r.id == "translation_key" && r.text == "••••7c3e")
        })),
        ("settings-translate-key-back", 1500, Box::new(|app| app.global::<Settings>().invoke_secret("translation_key".into(), anuvox_llm::stand_in::KEY.into())), Box::new(|app| {
            app.global::<Settings>().get_rows().iter().any(|r| r.id == "translation_key" && r.text == "••••cdef")
        })),
        ("settings-translate-back", 900, Box::new(|app| app.global::<Settings>().invoke_pick("translate_with".into(), 0)), Box::new(|app| {
            !file().contains("provider = ") && app.global::<Settings>().get_rows().iter().any(|r| r.id == "profile")
        })),
        // The model on this computer: no key, no profile; with no model downloaded, the way to Models.
        ("settings-translate-local", 900, Box::new(|app| app.global::<Settings>().invoke_pick("translate_with".into(), 1)), Box::new(|app| {
            let rows = app.global::<Settings>().get_rows();
            file().contains("provider = \"This computer\"")
                && rows.iter().any(|r| r.id == "translation_local" && r.kind == "button" && r.text == "Models")
                && !rows.iter().any(|r| r.id == "translation_key" || r.id == "profile")
                && rows.iter().any(|r| r.id == "translate_with" && r.fixed == 2 && r.at == 1)
        })),
        ("settings-translate-local-models", 900, Box::new(|app| app.global::<Settings>().invoke_press("translation_local".into())), Box::new(|app| {
            let rows = app.global::<Settings>().get_rows();
            app.global::<Settings>().get_section() == 8
                && rows.iter().any(|r| r.id == "model:qwen3.5-4b" && r.kind == "actions" && r.options.row_data(0).is_some_and(|o| o == "Download 3.0 GB"))
                && rows.iter().any(|r| r.id == "models_folder")
        })),
        ("settings-translate-local-back", 900, Box::new(|app| { click(app, 100.0, 293.0); app.global::<Settings>().invoke_pick("translate_with".into(), 0) }), Box::new(|_| {
            !file().contains("provider = ")
        })),
        ("settings-assistant", 900, Box::new(|app| click(app, 100.0, 339.0)), Box::new(|app| {
            app.global::<Settings>().get_rows().iter().any(|r| r.id == "assistant_with" && r.options.row_count() == 4 && r.at == 0)
        })),
        // A service chosen: its key is asked for, and shown only by its end.
        ("settings-assistant-key", 1200, Box::new(|app| app.global::<Settings>().invoke_pick("assistant_with".into(), 2)), Box::new(|app| {
            // The panel follows the settings at once: it says where questions go.
            let chat = app.global::<Chat>();
            file().contains("backend = \"Stand-in\"") && app.global::<Settings>().get_rows().iter().any(|r| r.id == "assistant_key" && r.kind == "secret" && r.text == "••••cdef")
                && chat.get_backend() == 2 && chat.get_about().contains("Stand-in")
        })),
        // A key entered in the window goes to the keyring, never into the file; the service gets it.
        ("settings-assistant-key-entered", 1500, Box::new(|app| app.global::<Settings>().invoke_secret("assistant_key".into(), "sk-tour-sentinel-4f2a".into())), Box::new(|app| {
            !file().contains("sk-tour-sentinel") && app.global::<Settings>().get_rows().iter().any(|r| r.id == "assistant_key" && r.text == "••••4f2a")
        })),
        ("settings-assistant-key-wrong", 5000, Box::new(|app| {
            let chat = app.global::<Chat>();
            chat.invoke_choose_model("stand-in-large".into());
            chat.invoke_send("Hello?".into());
        }), Box::new(|app| app.global::<Chat>().get_turns().iter().any(|t| t.who == "failed" && t.text.contains("did not accept the key") && !t.text.contains("sentinel")))),
        ("settings-assistant-key-right", 1500, Box::new(|app| app.global::<Settings>().invoke_secret("assistant_key".into(), anuvox_llm::stand_in::KEY.into())), Box::new(|app| {
            app.global::<Settings>().get_rows().iter().any(|r| r.id == "assistant_key" && r.text == "••••cdef")
        })),
        ("settings-assistant-back", 700, Box::new(|app| {
            app.global::<Chat>().set_draft("".into());
            app.global::<Settings>().invoke_pick("assistant_with".into(), 0);
        }), Box::new(|app| !file().contains("backend =") && app.global::<Chat>().get_backend() == 0)),
        ("settings-key-removed", 600, Box::new(|app| { click(app, 100.0, 385.0); click(app, 1119.0, 118.0) }), Box::new(|_| file().contains("p = \"none\""))),
        ("settings-shortcuts", 600, Box::new(|app| {
            app.global::<Settings>().set_waiting("key:9".into());
            key(app, "m");
        }), Box::new(|app| {
            let row = app.global::<Settings>().get_rows().row_data(9).unwrap_or_default();
            row.name == "Next in the queue" && row.keys.iter().any(|k| k.key == "m") && file().contains("m = { do = \"next\" }")
        })),
        ("settings-key-after-search", 700, Box::new(|app| {
            click(app, 140.0, 46.0);
            "or pause".chars().for_each(|c| key(app, &c.to_string()));
            click(app, 1160.0, 152.0);
            key(app, "x");
        }), Box::new(|app| app.global::<Settings>().get_search() == "or pause" && file().contains("x = { do = \"toggle_pause\" }"))),
        ("settings-privacy", 600, Box::new(|app| { click(app, 100.0, 431.0); app.global::<Settings>().invoke_press("forget".into()) }), Box::new(|app| app.global::<Settings>().get_rows().row_data(1).is_some_and(|r| r.text == "Really?"))),
        ("settings-local-only", 600, Box::new(|app| app.global::<Settings>().invoke_switch("local_only".into(), true)), Box::new(|app| {
            file().contains("[privacy]\nlocal_only = true") && app.global::<Settings>().get_rows().iter().any(|r| r.id == "local_only" && r.on)
        })),
        ("settings-local-only-off", 600, Box::new(|app| app.global::<Settings>().invoke_switch("local_only".into(), false)), Box::new(|_| !file().contains("local_only"))),
        ("settings-models", 600, Box::new(|app| click(app, 100.0, 477.0)), Box::new(|app| {
            let rows = app.global::<Settings>().get_rows();
            rows.iter().filter(|r| r.id.starts_with("model:")).count() >= 6 && rows.iter().any(|r| r.id == "model:omnivoice" && r.note.contains("the settings use it") && r.options.row_data(0).is_some_and(|o| o == "Download 945 MB"))
        })),
        ("settings-typed-and-left", 900, Box::new(|app| {
            click(app, 100.0, 523.0);
            click(app, 700.0, 175.0);
            "deband=yes".chars().for_each(|c| key(app, &c.to_string()));
            click(app, 100.0, 109.0);
        }), Box::new(|app| app.global::<Settings>().get_section() == 0 && file().contains("deband = \"yes\""))),
        ("settings-escape-after-typing", 700, special(Key::Escape), Box::new(|app| !app.get_settings())),
        ("settings-again", 700, Box::new(move |app| { point(app, 640.0, 300.0); click(app, app.get_stage_width() - 96.0, 50.0) }), Box::new(|app| app.get_settings())),
        ("settings-advanced", 500, Box::new(|app| click(app, 100.0, 523.0)), Box::new(|app| app.global::<Settings>().get_rows().row_count() == 6)),
        ("settings-storage", 1500, Box::new(|app| click(app, 100.0, 569.0)), Box::new(|app| {
            let rows = app.global::<Settings>().get_rows();
            rows.iter().any(|r| r.id == "store:dubs" && r.note.contains("clips")) && rows.iter().all(|r| !r.note.contains("Counting"))
        })),
        ("settings-cache-asked", 400, Box::new(|app| app.global::<Settings>().invoke_pick("store:cache".into(), 1)), Box::new(|app| {
            app.global::<Settings>().get_rows().iter().any(|r| r.id == "store:cache" && r.options.row_data(1).is_some_and(|o| o == "Really clear?"))
        })),
        ("settings-cache-cleared", 1500, Box::new(|app| app.global::<Settings>().invoke_pick("store:cache".into(), 1)), Box::new(|app| app.global::<Player>().get_notice().starts_with("Cleared: "))),
        // The pages of the picture and the sound, with something changed on them.
        ("settings-picture-looks", 700, Box::new(|app| {
            let s = app.global::<Settings>();
            s.invoke_show(1);
            s.invoke_step("brightness".into(), 1);
            s.invoke_step("contrast".into(), -1);
            s.invoke_pick("screenshot_format".into(), 1);
        }), Box::new(|_| file().contains("brightness = ") && file().contains("contrast = -") && file().contains("screenshot_format = \"jpg\""))),
        ("settings-sound-looks", 700, Box::new(|app| {
            let s = app.global::<Settings>();
            s.invoke_show(2);
            s.invoke_step("bass".into(), 1);
            s.invoke_switch("even_loudness".into(), true);
        }), Box::new(|_| file().contains("bass = ") && file().contains("even_loudness = true"))),
        ("settings-looks-back", 700, Box::new(|app| {
            let s = app.global::<Settings>();
            s.invoke_step("brightness".into(), -1);
            s.invoke_step("contrast".into(), 1);
            s.invoke_pick("screenshot_format".into(), 0);
            s.invoke_step("bass".into(), -1);
            s.invoke_switch("even_loudness".into(), false);
        }), Box::new(|_| ["brightness", "contrast", "screenshot_format", "bass", "even_loudness"].iter().all(|k| !file().contains(k)))),
        ("settings-search", 600, Box::new(|app| {
            click(app, 140.0, 46.0);
            "wheel over".chars().for_each(|c| key(app, &c.to_string()));
        }), Box::new(|app| app.global::<Settings>().get_rows().iter().map(|r| r.heading.to_string()).collect::<Vec<_>>() == ["Playback"])),
        ("settings-search-left", 400, special(Key::Escape), Box::new(|app| app.get_settings() && app.global::<Settings>().get_search().is_empty())),
        ("settings-narrow", 900, Box::new(|app| { app.global::<Settings>().invoke_show(0); app.window().set_size(LogicalSize::new(620.0, 420.0)) }), Box::new(|app| app.get_settings())),
        ("settings-closed", 1500, Box::new(|app| {
            app.window().set_size(LogicalSize::new(1280.0, 720.0));
            key(app, &SharedString::from(Key::Escape));
        }), Box::new(move |app| !app.get_settings() && state().status == Status::Playing && state().hardware_decoder.is_empty())),
        ("dropping", 300, Box::new(|app| app.set_dropping("Let go to watch".into())), Box::new(|_| true)),
        ("calm", 4500, Box::new(move |app| { app.set_dropping("".into()); point(app, 640.0, 300.0) }), Box::new(|app| !app.get_glass() && app.get_line_shown())),
        ("no-line", 600, Box::new(|app| app.global::<Settings>().invoke_switch("progress_line".into(), false)), Box::new(|app| !app.get_line_shown() && file().contains("progress_line = false"))),
        ("line-again", 600, Box::new(|app| app.global::<Settings>().invoke_switch("progress_line".into(), true)), Box::new(|app| app.get_line_shown() && !file().contains("progress_line"))),
        // Subtitles stand above the controls, and in their own place without them.
        ("words-above", 1500, {
            let send = send.clone();
            Box::new(move |app| {
                BEFORE.set(state().position);
                send.send(Command::Subtitle { track: 1 }).ok();
                send.send(Command::Seek { to: 33.5, rough: false }).ok();
                point(app, 640.0, 310.0);
            })
        }, Box::new(move |app| app.get_covered() > 10.0 && state().selected(TrackKind::Subtitle) == 1)),
        ("words-below", 3300, {
            let send = send.clone();
            Box::new(move |_| drop(send.send(Command::Seek { to: 32.0, rough: false })))
        }, Box::new(|app| app.get_covered() == 0.0)),
        ("words-gone", 900, {
            let send = send.clone();
            Box::new(move |_| [Command::Subtitle { track: 0 }, Command::Seek { to: BEFORE.get(), rough: false }].into_iter().for_each(|c| drop(send.send(c))))
        }, Box::new(move |_| state().selected(TrackKind::Subtitle) == 0)),
        // The buttons go sooner, and the arrow keys jump further, when the settings say so.
        ("hides-sooner", 2300, Box::new(|app| {
            app.global::<Settings>().invoke_step("hide_after".into(), -2);
            point(app, 640.0, 320.0);
        }), Box::new(|app| file().contains("hide_after = 1.0") && !app.get_glass())),
        ("jumps-further", 900, Box::new(move |app| {
            let s = app.global::<Settings>();
            s.invoke_step("hide_after".into(), 2);
            (0..3).for_each(|_| s.invoke_step("skip".into(), 1));
            BEFORE.set(state().position);
            key(app, &SharedString::from(Key::LeftArrow));
        }), Box::new(move |_| {
            let back = BEFORE.get() - state().position;
            let skip = file().lines().find_map(|l| l.strip_prefix("skip = ")?.parse::<f64>().ok()).unwrap_or(0.0);
            skip > 5.0 && !file().contains("hide_after") && (back - skip).abs() < 2.0
        })),
        ("jumps-as-usual", 600, Box::new(|app| (0..3).for_each(|_| app.global::<Settings>().invoke_step("skip".into(), -1))), Box::new(|_| !file().lines().any(|l| l.starts_with("skip = ")))),
        // Dubbing, with the stand-ins of tools/window-tour.sh. The film has no English dub yet.
        ("dub-controls", 400, Box::new(|app| point(app, 660.0, 330.0)), Box::new(|app| app.get_glass())),
        ("dub-menu", 600, Box::new(|app| {
            let (x, y) = island(app, -284.0, 74.0);
            point(app, x, y);
            at(app, |position| WindowEvent::PointerPressed { position, button: PointerEventButton::Right }, x, y);
            at(app, |position| WindowEvent::PointerReleased { position, button: PointerEventButton::Right }, x, y);
        }), Box::new(|app| {
            let rows = app.global::<Player>().get_languages();
            app.get_menu() == "dub" && rows.row_count() == 3 && rows.row_data(2).is_some_and(|r| r.name == "English" && r.note == "Not made yet")
        })),
        ("dub-asked-for", 1500, Box::new(|app| { app.set_menu("".into()); app.global::<Player>().invoke_choose_language(2) }), Box::new(move |app| {
            state().waiting_for_dub && state().status == Status::Playing && app.global::<Player>().get_making_here()
        })),
        ("dub-long-wait", 10500, Box::new(|_| ()), Box::new(move |_| state().waiting_for_dub)),
        ("dub-not-waited-for", 700, Box::new(|app| click(app, app.get_stage_width() / 2.0 + 130.0, app.get_stage_height() / 2.0)), Box::new(move |_| !state().waiting_for_dub && state().status == Status::Playing)),
        ("dub-heard", 6000, Box::new(|app| point(app, 640.0, 310.0)), Box::new(move |_| {
            let s = state();
            !s.waiting_for_dub && s.sound == Sound::Dub("en".into()) && s.making.is_some() && !s.dub_ready.is_empty()
        })),
        // The film has subtitles beside it. The stand-in for speech detection hears speech every
        // five seconds, wherever it listens, so they do not fit here: they are refused, and
        // listening goes on.
        ("dub-subtitles-offered", 600, Box::new(|app| app.set_menu("dub".into())), Box::new(|app| {
            let p = app.global::<Player>();
            p.get_readable_subtitles() && p.get_dub_from().is_empty() && p.get_dubbed()
        })),
        // Its row in the menu: the film is listened to again by itself.
        ("dub-subtitles-refused", 4000, Box::new(|app| click(app, 430.0, if app.global::<Player>().get_can_tell_speakers() { 431.0 } else { 487.0 })), Box::new(move |_| {
            let s = state();
            s.notice.as_ref().is_some_and(|n| n.1.contains("subtitles can") && n.1.ends_with("listened to instead")) && s.making.as_ref().is_some_and(|m| m.here && m.problem.is_none())
        })),
        // It was heard as Japanese, which the user can correct.
        ("dub-spoken", 600, Box::new(|app| app.set_menu("spoken".into())), Box::new(|app| {
            let p = app.global::<Player>();
            let rows = p.get_spoken_languages();
            p.get_dub_spoken() == "Japanese" && rows.row_count() > 30 && rows.iter().filter(|r| r.on).count() == 1 && rows.iter().any(|r| r.on && r.name == "Japanese")
        })),
        ("controls-back", 400, Box::new(|app| { app.set_menu("".into()); point(app, 640.0, 300.0) }), Box::new(|app| app.get_glass())),
        ("transcript", 900, Box::new(|app| { click(app, app.get_stage_width() - 228.0, 50.0) }), Box::new(|app| {
            app.get_side() == "transcript" && app.global::<Script>().get_now() >= 0 && app.get_stage_width() < 1000.0
        })),
        ("transcript-clicked", 900, Box::new(|app| click(app, 1100.0, 260.0)), Box::new(move |app| {
            let g = app.global::<Script>();
            g.get_rows().row_data(g.get_now().max(0) as usize).is_some_and(|r| r.time == view::clock(state().position) || r.time == view::clock(state().position - 1.0))
        })),
        ("transcript-search", 700, Box::new(|app| {
            click(app, 1100.0, 88.0);
            "駅".chars().for_each(|c| key(app, &c.to_string()));
        }), Box::new(|app| {
            let rows = app.global::<Script>().get_rows();
            // A line not translated yet shows what was said first.
            rows.row_count() > 0 && rows.iter().all(|r| r.first.contains('駅') || r.second.contains('駅'))
        })),
        ("transcript-none", 500, Box::new(|app| key(app, "x")), Box::new(|app| app.global::<Script>().get_rows().row_count() == 0)),
        ("transcript-again", 700, special(Key::Escape), Box::new(|app| app.get_side() == "transcript" && app.global::<Script>().get_rows().row_count() > 10)),
        // The assistant, with the stand-ins: Claude Code, and services with a key on this computer.
        ("assistant-awake", 400, Box::new(|app| point(app, 400.0, 300.0)), Box::new(|app| app.get_glass())),
        ("assistant", 900, Box::new(|app| click(app, app.get_stage_width() - 184.0, 50.0)), Box::new(|app| {
            let fine = app.get_side() == "assistant" && app.global::<Chat>().get_about().contains("Claude Code");
            if !fine {
                eprintln!("assistant: side {:?}, stage {}, about {:?}", app.get_side(), app.get_stage_width(), app.global::<Chat>().get_about());
            }
            fine
        })),
        // Keys of the film are words in the question box: nothing quits, mutes or goes full screen.
        ("assistant-keys-are-words", 700, Box::new(|app| {
            // Never typed at the film: "q" would end it.
            if app.get_side() != "assistant" {
                return;
            }
            for k in ["q", "m", "f", " "] {
                key(app, k);
            }
            key(app, &SharedString::from(Key::UpArrow));
            // Pasting a film's path is text here, not a film to open.
            app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            key(app, "v");
            app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        }), Box::new(move |app| {
            let s = state();
            app.global::<Chat>().get_draft().starts_with("qmf ") && !s.muted && s.status == Status::Playing && !s.fullscreen && s.title == "film10"
        })),
        ("assistant-answer", 5000, Box::new(|app| {
            app.global::<Chat>().set_draft("".into());
            "Who speaks?".chars().for_each(|c| key(app, &c.to_string()));
            key(app, &SharedString::from(Key::Return));
        }), Box::new(|app| {
            let g = app.global::<Chat>();
            !g.get_answering() && g.get_turns().iter().any(|t| t.who == "answer" && t.text.starts_with("You asked: Who speaks?"))
        })),
        // Another backend in the middle of the conversation: it is told what was said.
        ("assistant-other-backend", 5000, Box::new(|app| {
            let g = app.global::<Chat>();
            g.invoke_choose_backend(2);
            g.invoke_choose_model("stand-in-large".into());
            g.invoke_send("And now?".into());
        }), Box::new(|app| {
            let g = app.global::<Chat>();
            g.get_backend() == 2 && g.get_turns().iter().any(|t| t.who == "answer" && t.text == "You asked: And now? Earlier questions: 1.")
        })),
        // A tool wants to write: the panel comes back by itself, and asks.
        ("assistant-wish", 6000, Box::new(|app| {
            let g = app.global::<Chat>();
            g.invoke_choose_backend(0);
            behave("write");
            app.set_side("".into());
            g.invoke_send("Save the names".into());
        }), Box::new(|app| app.get_side() == "assistant" && app.global::<Chat>().get_turns().iter().any(|t| t.who == "wish" && !t.id.is_empty()))),
        ("assistant-refused", 5000, Box::new(|app| {
            let g = app.global::<Chat>();
            if let Some(t) = g.get_turns().iter().find(|t| t.who == "wish" && !t.id.is_empty()) {
                g.invoke_decide(t.id, false);
            }
        }), Box::new(|app| app.global::<Chat>().get_turns().iter().any(|t| t.who == "answer" && t.text == "I was not allowed to write the file."))),
        ("assistant-closed", 500, Box::new(|app| {
            behave("13 2");
            app.set_side("".into());
        }), Box::new(|app| app.get_side().is_empty())),
        ("dub-whole", 1500, Box::new(|app| {
            app.set_side("".into());
            point(app, 640.0, 300.0);
            app.set_menu("prepare".into());
        }), Box::new(|app| app.get_menu() == "prepare" && app.global::<Player>().get_to_prepare().row_count() == 3)),
        // The last of the three languages, English, by its row.
        ("dub-whole-chosen", 1500, Box::new(|app| click(app, 430.0, app.get_stage_height() - 188.0)), Box::new(|app| {
            app.get_menu() == "dub" && app.global::<Player>().get_making_text().starts_with("English, the whole film")
        })),
        ("dub-finished", 25000, Box::new(|app| app.set_menu("".into())), Box::new(move |_| state().making.is_none() && state().partial_dubs.is_empty() && state().dubs.iter().any(|d| d == "en"))),
        ("dub-versions", 600, Box::new(|app| app.set_menu("versions".into())), Box::new(move |app| {
            let rows = app.global::<Player>().get_versions();
            let english = state().versions.iter().filter(|v| v.language == "en").count();
            app.get_menu() == "versions" && rows.row_count() == english && english > 0 && rows.iter().filter(|r| r.on).count() == 1
        })),
        ("copy-saved", 6000, Box::new(|app| app.global::<Player>().invoke_save_copy()), Box::new(|app| {
            let said = app.global::<Player>().get_notice();
            said.strip_prefix("Saved ").is_some_and(|p| p.ends_with(".anuvox.mkv") && std::path::Path::new(p).exists())
        })),
        ("subtitles-to-make", 700, Box::new(|app| app.set_menu("captions".into())), Box::new(|app| app.get_menu() == "captions" && app.global::<Player>().get_to_caption().row_count() == 3)),
        ("subtitles-made", 25000, Box::new(|app| app.global::<Player>().invoke_make_subtitles(0)), Box::new(move |app| {
            let listed = app.global::<Player>().get_subtitles().iter().any(|r| r.on && r.name == "Bengali" && r.note.starts_with("Made by Anuvox"));
            listed && state().making.is_none() && state().made_subtitles.iter().any(|m| m.whole)
        })),
        ("subtitles-listed", 700, Box::new(|app| app.set_menu("subtitles".into())), Box::new(|app| app.get_menu() == "subtitles")),
        ("subtitles-copy-saved", 6000, Box::new(|app| {
            app.set_menu("captions".into());
            app.global::<Player>().invoke_save_subtitled();
        }), Box::new(|app| {
            let said = app.global::<Player>().get_notice();
            said.strip_prefix("Saved ").is_some_and(|p| p.ends_with(".mkv") && std::path::Path::new(p).exists())
        })),
        ("subtitles-deleted", 1000, Box::new(|app| app.global::<Player>().invoke_act("delete-subtitles".into())), Box::new(move |_| state().made_subtitles.is_empty())),
        ("dub-off", 500, Box::new(|app| {
            point(app, 640.0, 300.0);
            app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            key(app, "d");
            app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        }), Box::new(move |_| state().sound == Sound::Original)),
        // The guide at the first dub: no language chosen yet, and a film without a dub.
        ("guide-film", 3000, Box::new(move |app| {
            app.set_menu("".into());
            drop(guided.send(Command::Open { items: vec![undubbed.clone()], add: false }));
        }), Box::new(move |_| state().dubs.is_empty() && state().status == Status::Playing)),
        ("guide", 1200, Box::new(|app| {
            // Clicking the chosen language again leaves none chosen.
            app.global::<Settings>().invoke_pick("dub_language".into(), 1);
            app.global::<Player>().invoke_dub();
        }), Box::new(|app| {
            let g = app.global::<Guide>();
            g.get_shown() && g.get_languages().row_count() == 3 && g.get_account().contains("Claude") && !file().contains("dub_language")
        })),
        ("guide-chosen", 600, Box::new(|app| app.global::<Guide>().invoke_choose(2)), Box::new(|app| {
            let g = app.global::<Guide>();
            g.get_chosen() == 2 && g.get_needs().is_empty()
        })),
        ("guide-not-now", 400, Box::new(|app| app.global::<Guide>().invoke_close()), Box::new(move |app| !app.global::<Guide>().get_shown() && state().sound == Sound::Original)),
        ("guide-again", 600, Box::new(|app| { app.global::<Player>().invoke_dub(); }), Box::new(|app| app.global::<Guide>().get_shown() && app.global::<Guide>().get_chosen() == -1)),
        ("guide-started", 1500, Box::new(|app| {
            let g = app.global::<Guide>();
            g.invoke_choose(2);
            g.invoke_start();
        }), Box::new(move |app| {
            let s = state();
            !app.global::<Guide>().get_shown() && s.making.is_some() && s.sound == Sound::Dub("en".into()) && file().contains("dub_language = \"en\"")
        })),
        ("guide-stopped", 500, Box::new(move |_| drop(stop.send(Command::StopDub))), Box::new(move |_| state().making.is_none())),
        ("closed", 1500, Box::new(move |_| drop(send.send(Command::Close))), Box::new(move |_| state().status == Status::Idle)),
    ];
    let (weak, n, failed) = (app.as_weak(), RefCell::new(0), Rc::new(RefCell::new(0)));
    let next = move || -> Option<u64> {
        let app = weak.upgrade()?;
        let mut n = n.borrow_mut();
        if *n > 0 {
            let (name, _, _, fine) = &steps[*n - 1];
            let fine = fine(&app);
            *failed.borrow_mut() += i32::from(!fine);
            println!("{} {name}", if fine { "ok    " } else { "FAILED" });
            if let Ok(shot) = app.window().take_snapshot() {
                let file = std::fs::File::create(folder.join(format!("{:02}-{name}.ppm", *n)));
                let write = |mut f: std::fs::File| -> std::io::Result<()> {
                    use std::io::Write;
                    writeln!(f, "P6 {} {} 255", shot.width(), shot.height())?;
                    f.write_all(&shot.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]).collect::<Vec<u8>>())
                };
                file.and_then(write).unwrap_or_else(|e| println!("no picture: {e}"));
            }
        }
        let Some((_, wait, act, _)) = steps.get(*n) else {
            println!("{} of {} failed", failed.borrow(), steps.len());
            app.hide().ok();
            return None;
        };
        act(&app);
        *n += 1;
        Some(*wait)
    };
    // Every step has its own waiting time, so the timer is set anew each time.
    fn again(timer: &Rc<Timer>, wait: u64, next: Rc<dyn Fn() -> Option<u64>>) {
        let t = timer.clone();
        timer.start(TimerMode::SingleShot, Duration::from_millis(wait), move || {
            if let Some(wait) = next() {
                let (t, next) = (t.clone(), next.clone());
                Timer::single_shot(Duration::ZERO, move || again(&t, wait, next));
            }
        });
    }
    again(&Rc::new(Timer::default()), 100, Rc::new(next));
}
