//! Connects the window with the player: pictures and state in, commands out.

#[cfg(target_os = "linux")]
use crate::now_playing;
use crate::{
    App, Choice, Film, Keys, Player, Preview, Queued, Recent, Script, Stretch, awake,
    check::Check,
    copy,
    drop::{self, Drag},
    keys,
    page::Page,
    picture::{Handle, Picture},
    pin, preview, recent, script,
    settings::{ENHANCE, Input},
    view,
};
use anuvox_core::{
    config::{Dirs, Wheel},
    lang::TARGETS,
    library::Library,
};
use anuvox_player::{
    control::{Command, Making, Mode, Repeat, Sound, State, Status, TrackKind},
    queue::is_address,
};
use anyhow::{Context, Result};
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use slint::{ComponentHandle, GraphicsAPI, Model, ModelRc, RenderingState, SharedString, Timer, TimerMode, VecModel, platform::WindowEvent};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

/// The player's side: hands a new state to the window without waiting for it.
pub struct StateSender {
    newest: Arc<Mutex<State>>,
    flash: Arc<Mutex<Option<view::Flash>>>,
    on_the_way: Arc<AtomicBool>,
    app: slint::Weak<App>,
    awake: Sender<bool>,
    check: Option<Sender<State>>,
    #[cfg(target_os = "linux")]
    desktop: Option<now_playing::Desktop>,
}

const SUBTITLES: [&str; 7] = ["srt", "ass", "ssa", "vtt", "sub", "sup", "idx"];

thread_local! {
    /// What the window shows now, on the window's thread.
    static SHOWN: RefCell<Shown> = RefCell::default();
}

#[derive(Default)]
struct Shown {
    state: State,
    dirs: Option<Dirs>,
    /// The language films are dubbed into when nothing else is chosen; may be empty.
    preferred: String,
    /// When the present dub was first seen, and how far it was then.
    making: Option<(Instant, Making)>,
}

/// What the window shows at this moment.
pub fn state() -> State {
    SHOWN.with_borrow(|s| s.state.clone())
}

/// The user's language, for the dub button.
pub fn prefer(language: &str) {
    SHOWN.with_borrow_mut(|s| s.preferred = language.into());
}

/// The open film, if it is a file on this computer.
fn playing_file(s: &State) -> Option<&str> {
    s.queue.iter().find(|e| Some(e.id) == s.current).map(|e| e.source.as_str()).filter(|f| !is_address(f))
}

/// Seconds until the dub is finished, going by how fast it was so far.
fn time_left(m: &Making) -> Option<f64> {
    SHOWN.with_borrow_mut(|s| {
        let same = |a: &Making| (&a.title, &a.language, a.whole) == (&m.title, &m.language, m.whole);
        let known = s.making.take().filter(|(_, a)| same(a) && a.done <= m.done).unwrap_or_else(|| (Instant::now(), m.clone()));
        let (passed, made) = (known.0.elapsed().as_secs_f64(), m.done - known.1.done);
        s.making = Some(known);
        // The first minute says little.
        (passed > 20.0 && made > 0.01).then(|| (1.0 - m.done) * passed / made)
    })
}

impl StateSender {
    /// The desktop's media controls follow the film too.
    #[cfg(target_os = "linux")]
    pub fn tell_desktop(&mut self, d: now_playing::Desktop) {
        self.desktop = Some(d);
    }

    pub fn show(&self, s: &State) {
        let old = std::mem::replace(&mut *lock(&self.newest), s.clone());
        // Compared here, where no state is ever left out.
        if let Some(f) = view::flash(&old, s) {
            *lock(&self.flash) = Some(f);
        }
        let watching = |s: &State| s.status == Status::Playing && s.picture.width > 0;
        if watching(&old) != watching(s) {
            self.awake.send(watching(s)).ok();
        }
        if let Some(c) = &self.check {
            c.send(s.clone()).ok();
        }
        #[cfg(target_os = "linux")]
        if let Some(d) = &self.desktop {
            d.show(s);
        }
        if self.on_the_way.swap(true, Ordering::SeqCst) {
            return; // the window has not yet taken the last one and will find this one instead
        }
        let (newest, flash, on_the_way) = (self.newest.clone(), self.flash.clone(), self.on_the_way.clone());
        let show = move |app: App| {
            on_the_way.store(false, Ordering::SeqCst);
            let state = lock(&newest).clone();
            take_in(&app, state);
            if let Some(f) = lock(&flash).take() {
                let p = app.global::<Player>();
                p.set_flash_icon(f.icon.into());
                p.set_flash_text(f.text.into());
                p.set_flash_number(p.get_flash_number() + 1);
            }
        };
        self.app.upgrade_in_event_loop(show).ok();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Changes only the rows that differ, so that the row under the pointer stays the same one,
/// and a list that grows keeps its place.
pub fn fill<T: Clone + PartialEq + 'static>(now: &ModelRc<T>, new: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    let Some(model) = now.as_any().downcast_ref::<VecModel<T>>() else { return set(ModelRc::new(VecModel::from(new))) };
    let keep = model.row_count().min(new.len());
    // A list that is quite another one is replaced at once; one row after the other would be slow.
    if keep < new.len() / 2 && keep < model.row_count() / 2 {
        return model.set_vec(new);
    }
    while model.row_count() > new.len() {
        model.remove(model.row_count() - 1);
    }
    let mut rows = new.into_iter();
    for (i, row) in rows.by_ref().take(keep).enumerate() {
        if model.row_data(i).as_ref() != Some(&row) {
            model.set_row_data(i, row);
        }
    }
    model.extend(rows);
}

fn cells(text: &str) -> Vec<SharedString> {
    text.chars().map(|c| SharedString::from(c.to_string())).collect()
}

fn choices(rows: Vec<view::Choice>) -> Vec<Choice> {
    rows.into_iter().map(|c| Choice { id: c.id, name: c.name.into(), note: c.note.into(), on: c.on, voice: c.voice }).collect()
}

fn take_in(app: &App, s: State) {
    let old = SHOWN.with_borrow_mut(|shown| std::mem::replace(&mut shown.state, s.clone()));
    let p = app.global::<Player>();
    let open = s.status != Status::Idle;
    if s.fullscreen && app.get_mini() {
        app.set_mini(false); // the whole screen is asked for instead
        keep_on_top(app);
    }
    if app.window().is_fullscreen() != s.fullscreen {
        app.window().set_fullscreen(s.fullscreen);
    }
    p.set_fullscreen(s.fullscreen);
    p.set_open(open);
    p.set_playing(s.status == Status::Playing);
    p.set_waiting(s.buffering || s.status == Status::Loading);
    p.set_live(s.duration <= 0.0);
    p.set_progress(if s.duration > 0.0 { (s.position / s.duration) as f32 } else { 0.0 });
    p.set_speaking(s.speaking);
    if view::clock(s.position) != view::clock(old.position) || s.duration != old.duration || p.get_position().row_count() == 0 {
        fill(&p.get_position(), cells(&view::clock(s.position)), |m| p.set_position(m));
        fill(&p.get_length(), cells(&view::clock(s.duration)), |m| p.set_length(m));
        fill(&p.get_left(), cells(&format!("-{}", view::clock(s.duration - s.position))), |m| p.set_left(m));
    }
    if s.position != old.position {
        script::follow(app, s.position);
    }
    // Everything below changes rarely; the position alone changes with every picture.
    let quiet = State { position: s.position, picture: s.picture.clone(), speaking: s.speaking, ..old.clone() };
    if s.picture != old.picture || s.hardware_decoder != old.hardware_decoder {
        p.set_statistics(view::statistics(&s).into());
    }
    if quiet == s && p.get_title().as_str() == s.title {
        return;
    }
    app.set_name(if s.title.is_empty() { "Anuvox".into() } else { s.title.as_str().into() });
    p.set_title(s.title.as_str().into());
    p.set_has_dub(!s.dubs.is_empty());
    p.set_dubbed(s.sound != Sound::Original && s.mode != Mode::Original);
    let source = s.queue.iter().find(|e| Some(e.id) == s.current).map(|e| e.source.as_str()).unwrap_or_default();
    let sound = s.tracks.iter().any(|t| t.kind == TrackKind::Audio);
    // A film from the internet too, but not a live stream, which has no end to be ahead of.
    let live = s.site.as_ref().is_some_and(|w| w.live);
    p.set_can_dub(s.can_dub && open && sound && s.duration > 0.0 && !live);
    p.set_link(is_address(source));
    p.set_quality_text(s.quality.map(view::quality_name).unwrap_or_default().into());
    fill(&p.get_qualities(), choices(view::qualities(&s)), |m| p.set_qualities(m));
    let voice = match view::dub_button(&s, &SHOWN.with_borrow(|s| s.preferred.clone())) {
        Some(Sound::Dub(l)) => Some(l),
        _ => {
            if let Sound::Dub(l) = &s.sound {
                Some(l.clone())
            } else {
                None
            }
        }
    };
    p.set_voice(voice.map(|l| view::own_name(&l)).unwrap_or_default().into());
    let part = |t: f64| (t / s.duration.max(1.0)) as f32;
    fill(&p.get_ready(), s.dub_ready.iter().map(|(a, b)| Stretch { from: part(*a), to: part(*b) }).collect(), |m| p.set_ready(m));
    p.set_whole_dub(matches!(&s.sound, Sound::Dub(l) if !s.partial_dubs.contains(l) && s.dubs.contains(l)) && !is_address(source));
    p.set_waiting_for_dub(s.waiting_for_dub);
    p.set_making(s.making.is_some());
    p.set_making_here(s.making.as_ref().is_some_and(|m| m.here));
    p.set_making_whole(s.making.as_ref().is_some_and(|m| m.whole));
    p.set_making_text(s.making.as_ref().map(|m| view::making(m, time_left(m), m.here && s.dub_from.is_some())).unwrap_or_default().into());
    p.set_dub_from(s.dub_from.clone().unwrap_or_default().into());
    p.set_readable_subtitles(s.readable_subtitles());
    p.set_problem(s.making.as_ref().and_then(|m| m.problem.clone()).unwrap_or_default().into());
    fill(&p.get_languages(), choices(view::languages(&s)), |m| p.set_languages(m));
    fill(&p.get_to_prepare(), choices(view::to_prepare(&s)), |m| p.set_to_prepare(m));
    fill(&p.get_to_caption(), choices(view::to_caption(&s)), |m| p.set_to_caption(m));
    p.set_made_subtitles(s.made_subtitles.len() as i32);
    p.set_can_save_subtitles(s.made_subtitles.iter().any(|m| m.whole) && !is_address(source));
    p.set_making_captions(s.making.as_ref().is_some_and(|m| m.captions));
    fill(&p.get_versions(), choices(view::versions(&s)), |m| p.set_versions(m));
    p.set_dub_each_voice(s.dub_each_voice);
    p.set_dub_spoken(s.dub_spoken.as_deref().and_then(anuvox_core::lang::name).unwrap_or_default().into());
    fill(&p.get_spoken_languages(), choices(view::spoken(&s)), |m| p.set_spoken_languages(m));
    p.set_volume(s.volume as f32);
    p.set_muted(s.muted);
    p.set_booster(s.booster as f32);
    p.set_clear_speech(s.clear_speech);
    p.set_enhance_reduced(s.enhance_reduced);
    p.set_speed(s.speed as f32);
    p.set_speed_text(view::speed(s.speed).into());
    p.set_under_dub(s.under_dub);
    p.set_audio_delay(view::delay(s.audio_delay).into());
    p.set_subtitle_delay(view::delay(s.subtitle_delay).into());
    p.set_subtitle_size(format!("{:.0} %", s.subtitle_size * 100.0).into());
    p.set_shuffle(s.shuffle);
    p.set_repeat(view::repeat(s.repeat));
    let mark = |at: Option<f64>| at.filter(|_| s.duration > 0.0).map_or(-1.0, part);
    p.set_part_from(mark(s.part.map(|p| p.from)));
    p.set_part_to(mark(s.part.and_then(|p| p.to)));
    let (name, note) = view::part(s.part);
    p.set_part_name(name.into());
    p.set_part_note(note.into());
    p.set_sleep_text(view::sleep_text(s.sleep).into());
    fill(&p.get_sleeps(), choices(view::sleeps(&s)), |m| p.set_sleeps(m));
    fill(&p.get_sounds(), choices(view::sounds(&s)), |m| p.set_sounds(m));
    fill(&p.get_subtitles(), choices(view::subtitles(&s)), |m| p.set_subtitles(m));
    fill(&p.get_outputs(), choices(view::outputs(&s)), |m| p.set_outputs(m));
    fill(&p.get_chapter_rows(), choices(view::chapters(&s)), |m| p.set_chapter_rows(m));
    p.set_chapter_now(s.chapter.unwrap_or(0) as i32);
    let marks = s.chapters.iter().map(|c| (c.start / s.duration.max(1.0)) as f32).filter(|x| *x > 0.001 && *x < 1.0);
    fill(&p.get_chapters(), marks.collect(), |m| p.set_chapters(m));
    let queue = s.queue.iter().map(|e| Queued { id: e.id as i32, title: e.title.as_str().into(), now: Some(e.id) == s.current });
    fill(&p.get_queue(), queue.collect(), |m| p.set_queue(m));
    if let Some((_, text)) = s.notice.as_ref().filter(|n| old.notice.as_ref().is_none_or(|o| o.0 != n.0)) {
        tell(app, text);
    }
    if !open && old.status != Status::Idle {
        look_up_recent(app);
    }
}

/// Shows a message for a few seconds.
pub fn tell(app: &App, text: &str) {
    let p = app.global::<Player>();
    p.set_notice(sentence(text).into());
    p.set_notice_number(p.get_notice_number() + 1);
}

/// Messages come as parts of a sentence; alone on the screen they start like one.
fn sentence(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|first| first.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn look_up_recent(app: &App) {
    let Some(dirs) = SHOWN.with_borrow(|s| s.dirs.clone()) else { return };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let show = |films: Vec<recent::Film>| {
            let put = move |app: App| {
                let card = |f: recent::Film| {
                    let picture = f.picture.and_then(|p| slint::Image::load_from_path(&p).ok());
                    Recent {
                        source: f.source.into(),
                        title: f.title.into(),
                        left: f.left.into(),
                        done: f.done,
                        dub: f.dub.into(),
                        has_picture: picture.is_some(),
                        picture: picture.unwrap_or_default(),
                    }
                };
                app.global::<Player>().set_recent(ModelRc::new(VecModel::from(films.into_iter().map(card).collect::<Vec<_>>())));
            };
            weak.upgrade_in_event_loop(put).ok();
        };
        if let Err(e) = recent::find(&dirs, show) {
            tracing::warn!("history: {e:#}");
        }
    });
}

/// The window's buttons, as commands of the control interface.
fn connect_actions(app: &App, dirs: &Dirs, page: &Rc<Page>, send: &Sender<Command>) {
    let p = app.global::<Player>();
    // A failed send means the player is ending, and the window with it.
    let to_player = {
        let send = send.clone();
        move |c: Command| drop(send.send(c))
    };

    let send = to_player.clone();
    p.on_act(move |name| {
        let command = match name.as_str() {
            "back" => Command::Skip { by: -10.0, rough: false },
            "forward" => Command::Skip { by: 10.0, rough: false },
            "picture" => Command::Screenshot { subtitles: false },
            "copy" => Command::CopyPicture { subtitles: false },
            "shuffle-on" => Command::Shuffle { on: true },
            "shuffle-off" => Command::Shuffle { on: false },
            "repeat-off" => Command::Repeat { mode: Repeat::Off },
            "repeat-one" => Command::Repeat { mode: Repeat::One },
            "repeat-all" => Command::Repeat { mode: Repeat::All },
            "from-subtitles" => Command::DubFrom { subtitles: true },
            "delete-subtitles" => Command::DeleteMadeSubtitles,
            "from-speech" => Command::DubFrom { subtitles: false },
            "each-voice" => Command::Voices { each: true },
            "one-voice" => Command::Voices { each: false },
            "delete-versions" => {
                // All of the heard language but the one that is heard.
                let s = state();
                let Sound::Dub(heard) = &s.sound else { return };
                s.versions.iter().filter(|v| v.language == *heard && !v.heard).for_each(|v| send(Command::DeleteDub { id: v.id }));
                return;
            }
            plain => match serde_json::from_value(serde_json::json!({ "do": plain })) {
                Ok(c) => c,
                Err(e) => return tracing::error!("the window sends '{plain}': {e}"),
            },
        };
        send(command);
    });
    let send = to_player.clone();
    p.on_seek(move |part, rough| send(Command::Seek { to: f64::from(part) * state().duration, rough }));
    let weak = app.as_weak();
    let show = move |place: preview::Place, picture: Option<preview::Small>| {
        let put = move |app: App| {
            let p = app.global::<Preview>();
            // The film may be another one by now, and the pointer elsewhere.
            let fits = playing_file(&state()).is_some_and(|f| f == place.source) && app.get_bar_pointed();
            p.set_ready(fits && picture.is_some());
            picture.filter(|_| fits).into_iter().for_each(|i| p.set_picture(slint::Image::from_rgb8(i)));
        };
        weak.upgrade_in_event_loop(put).ok();
    };
    let previews = preview::start(show);
    p.on_time_at(move |part| {
        let s = state();
        if let Some(file) = playing_file(&s).filter(|_| s.picture.width > 0 && s.duration > 0.0) {
            previews.send(preview::Place::new(file, s.duration, f64::from(part) * s.duration)).ok();
        }
        view::place(&s, f64::from(part) * s.duration).into()
    });
    let send = to_player.clone();
    p.on_choose_chapter(move |n| send(Command::Chapter { to: n as usize }));
    let send = to_player.clone();
    p.on_choose_sleep(move |id| send(Command::Sleep { to: view::sleep(id) }));
    let send = to_player.clone();
    p.on_set_volume(move |v| send(Command::Volume { to: snap(v, 100.0, 4.0) }));
    let send = to_player.clone();
    p.on_set_booster(move |v| send(Command::Booster { to: snap(v, 100.0, 6.0) }));
    let send = to_player.clone();
    p.on_set_speed(move |x| send(Command::Speed { to: f64::from(x) }));
    let send = to_player.clone();
    let settings = page.clone();
    p.on_set_under_dub(move |to| {
        send(Command::UnderDub { to });
        settings.later(if state().mode == Mode::Mixed { "mixed_level" } else { "duck_level" }, Input::Level(to));
    });
    let send = to_player.clone();
    p.on_choose_sound(move |id| {
        let s = state();
        send(match id {
            // Back to the track that was heard under the dub.
            0 => Command::Sound { to: Sound::Original },
            id if id < 0 => match s.dubs.get((-1 - id) as usize) {
                Some(l) => Command::Sound { to: Sound::Dub(l.clone()) },
                None => return,
            },
            id => Command::Audio { track: id.into() },
        });
    });
    let (send, settings) = (to_player.clone(), page.clone());
    p.on_dub(move || match view::dub_button(&state(), &settings.config().player.dub_language) {
        Some(to) => {
            send(Command::Sound { to });
            false
        }
        // The first time: a short guide instead of a bare list of languages.
        None => {
            settings.open_guide();
            false
        }
    });
    let (send, settings) = (to_player.clone(), page.clone());
    p.on_choose_language(move |n| {
        let Some(l) = TARGETS.iter().rev().nth(n as usize) else { return };
        // The first choice is taken as the user's language. The settings can change it.
        if settings.config().player.dub_language.is_empty() {
            settings.input("dub_language", Input::Pick(n as usize));
        }
        send(Command::Sound { to: Sound::Dub(l.code.into()) });
    });
    let send = to_player.clone();
    p.on_choose_quality(move |n| {
        if let Some(q) = usize::try_from(n).ok().and_then(|n| anuvox_core::config::Quality::ALL.get(n)) {
            send(Command::Quality { to: *q });
        }
    });
    let send = to_player.clone();
    p.on_choose_version(move |id| send(Command::UseDub { id: i64::from(id) }));
    let send = to_player.clone();
    p.on_choose_spoken(move |n| match usize::try_from(n).ok().and_then(|n| anuvox_core::lang::all().nth(n)) {
        Some((code, _)) => send(Command::Spoken { language: code.into() }),
        None => send(Command::Spoken { language: String::new() }),
    });
    let send = to_player.clone();
    p.on_prepare_dub(move |n| {
        if let Some(l) = TARGETS.iter().rev().nth(n as usize) {
            send(Command::PrepareDub { to: l.code.into() });
        }
    });
    let send = to_player.clone();
    p.on_make_subtitles(move |n| {
        if let Some(l) = TARGETS.iter().rev().nth(n as usize) {
            send(Command::MakeSubtitles { to: l.code.into() });
        }
    });
    let send = to_player.clone();
    p.on_dub_again(move || send(Command::DubAgain));
    let (weak, places) = (app.as_weak(), dirs.clone());
    p.on_save_copy(move || {
        let s = state();
        let (Sound::Dub(language), Some(film)) = (&s.sound, s.queue.iter().find(|e| Some(e.id) == s.current)) else { return };
        let weak = weak.clone();
        let say = move |text: String| drop(weak.upgrade_in_event_loop(move |app| tell(&app, &text)));
        copy::start(&places, PathBuf::from(&film.source), copy::With::Dub(language.clone()), say);
    });
    let (weak, places) = (app.as_weak(), dirs.clone());
    p.on_save_subtitled(move || {
        let s = state();
        let Some(film) = s.queue.iter().find(|e| Some(e.id) == s.current) else { return };
        let weak = weak.clone();
        let say = move |text: String| drop(weak.upgrade_in_event_loop(move |app| tell(&app, &text)));
        let files = s.made_subtitles.iter().filter(|m| m.whole).map(|m| m.file.clone()).collect();
        copy::start(&places, PathBuf::from(&film.source), copy::With::Subtitles(files), say);
    });
    let g = app.global::<Script>();
    let weak = app.as_weak();
    g.on_find(move |_| weak.upgrade().into_iter().for_each(|app| script::find(&app)));
    let weak = app.as_weak();
    g.on_save(move |what| weak.upgrade().into_iter().for_each(|app| script::save(&app, &what)));
    let send = to_player.clone();
    g.on_go(move |row| {
        if let Some(to) = script::place(row as usize) {
            send(Command::Seek { to, rough: false });
        }
    });
    let send = to_player.clone();
    p.on_choose_subtitle(move |id| send(Command::Subtitle { track: id.into() }));
    let send = to_player.clone();
    p.on_choose_output(move |id| {
        if let Some(o) = state().outputs.get(id as usize) {
            send(Command::Output { name: o.name.clone() });
        }
    });
    let send = to_player.clone();
    let settings = page.clone();
    p.on_step(move |what, n| {
        if what == "subtitle-size" {
            return settings.input("subtitle_size", Input::Step(n)); // for all films
        }
        let (s, n) = (state(), f64::from(n));
        send(match what.as_str() {
            "audio-delay" => Command::AudioDelay { to: view::delay_moved(s.audio_delay, n * 0.05) },
            _ => Command::SubtitleDelay { to: view::delay_moved(s.subtitle_delay, n * 0.1) },
        });
    });
    let (send, weak) = (to_player.clone(), app.as_weak());
    p.on_write_delay(move |what, text| match view::delay_written(&text) {
        Some(to) if what == "audio-delay" => send(Command::AudioDelay { to }),
        Some(to) => send(Command::SubtitleDelay { to }),
        None => weak.upgrade().into_iter().for_each(|app| tell(&app, "Write a number of milliseconds, such as -250")),
    });
    let settings = page.clone();
    let send = to_player.clone();
    p.on_subtitle_room(move |below| send(Command::SubtitleRoom { below: f64::from(below) }));
    let weak = app.as_weak();
    p.on_resized(move || {
        // Not from within the window's own work. Where the mouse is now, its next move tells.
        let weak = weak.clone();
        Timer::single_shot(Duration::ZERO, move || {
            weak.upgrade().into_iter().for_each(|app| app.window().dispatch_event(WindowEvent::PointerExited));
        });
    });
    let send = to_player.clone();
    p.on_compare(move |on| send(Command::Compare { on }));
    let picture = page.clone();
    p.on_choose_enhance(move |n| picture.input("enhance", Input::Pick(n as usize)));
    let (picture, weak) = (page.clone(), app.as_weak());
    p.on_next_enhance(move || {
        let Some(app) = weak.upgrade() else { return };
        let to = (app.global::<Player>().get_enhance() as usize + 1) % ENHANCE.len();
        picture.input("enhance", Input::Pick(to));
        tell(&app, ["The picture as it is", "Picture enhanced: light", "Picture enhanced: strong"][to]);
    });
    let picture = page.clone();
    p.on_tune(move |what, n| picture.input(&what, Input::Step(n)));
    p.on_toggle_on_top(move || {
        let on = !settings.config().player.on_top;
        settings.input("on_top", Input::On(on));
    });
    let (weak, settings, send, before) = (app.as_weak(), page.clone(), to_player.clone(), Cell::new((1280.0, 720.0)));
    p.on_mini(move |on| {
        let Some(app) = weak.upgrade() else { return };
        if on == app.get_mini() || on && state().status == Status::Idle {
            return;
        }
        let w = app.window();
        let place = if on {
            let c = settings.config().player.clone();
            if w.is_fullscreen() {
                send(Command::ToggleFullscreen);
                w.set_fullscreen(false);
                SHOWN.with_borrow_mut(|s| s.state.fullscreen = false);
            } else if !w.is_maximized() {
                let size = w.size().to_logical(w.scale_factor());
                before.set((size.width, size.height));
            }
            w.set_maximized(false);
            app.invoke_close_all();
            let (width, height) = mini_size(c.mini_size.width(), &state().picture);
            pin::Place { width, height, corner: Some(c.mini_corner) }
        } else {
            let (width, height) = before.get();
            pin::Place { width, height, corner: None }
        };
        app.set_mini(on);
        let weak = app.as_weak();
        // The frame goes first, or the desktop would count it in.
        Timer::single_shot(Duration::from_millis(60), move || {
            let Some(app) = weak.upgrade() else { return };
            app.window().set_size(slint::LogicalSize::new(place.width, place.height));
            let on_top = app.get_mini() || app.global::<Player>().get_on_top();
            pin::set(&app, on_top, Some(place), |_, _| ());
        });
    });
    let settings = page.clone();
    p.on_toggle_time_left(move || {
        let on = !settings.config().player.time_left;
        settings.input("time_left", Input::On(on));
    });
    let send = to_player.clone();
    p.on_play_entry(move |id| send(Command::PlayEntry { id: id as u64 }));
    let send = to_player.clone();
    p.on_remove_entry(move |id| send(Command::RemoveEntry { id: id as u64 }));
    let weak = app.as_weak();
    p.on_move_window(move || {
        use slint::winit_030::WinitWindowAccessor;
        let Some(app) = weak.upgrade() else { return };
        // A window that fills the screen stays where it is.
        if app.window().is_fullscreen() || app.window().is_maximized() {
            return;
        }
        app.window().with_winit_window(|w| w.drag_window().map_err(|e| tracing::info!("the window cannot be moved: {e}")).ok());
    });
    let send = to_player.clone();
    p.on_move_entry(move |id, to| send(Command::MoveEntry { id: id as u64, to: to as usize }));
    let send = to_player.clone();
    p.on_open_item(move |item| send(Command::Open { items: vec![drop::item(&item)], add: false }));
    let (send, settings, turned) = (to_player.clone(), page.clone(), Cell::new(0.0));
    p.on_wheel(move |by| {
        // A wheel moves by 60 at once, a touchpad by many small steps.
        turned.set(turned.get() + by);
        let steps = (turned.get() / 60.0).trunc();
        if steps != 0.0 {
            turned.set(turned.get() - steps * 60.0);
            let by = f64::from(steps) * 5.0;
            match settings.config().player.wheel {
                Wheel::Volume => send(Command::VolumeBy { by }),
                Wheel::Seek => send(Command::Skip { by: f64::from(steps) * settings.config().player.skip.clamp(1.0, 600.0), rough: false }),
                Wheel::Nothing => {}
            }
        }
    });
    let (weak, send) = (app.as_weak(), to_player.clone());
    p.on_browse(move |what| {
        if let Some(app) = weak.upgrade() {
            browse(&app, what.as_str().into(), send.clone());
        }
    });
    let (weak, dirs) = (app.as_weak(), dirs.clone());
    p.on_forget_history(move || {
        to_player(Command::ClearHistory);
        recent::forget_pictures(&dirs);
        if let Some(app) = weak.upgrade() {
            app.global::<Player>().set_recent(ModelRc::default());
        }
    });
}

/// Sticks to the normal value when close to it.
fn snap(x: f32, to: f64, within: f64) -> f64 {
    let x = f64::from(x);
    if (x - to).abs() < within { to } else { x }
}

/// What the window does with dropped files. Subtitles belong to the film that is open.
fn dropped(app: &App, files: Vec<String>, over_queue: bool, send: &Sender<Command>) {
    let subtitles = |f: &String| {
        let end = f.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
        SUBTITLES.contains(&end.as_str())
    };
    let open = state().status != Status::Idle;
    if app.get_settings() {
        app.invoke_close_settings();
    }
    let (words, films): (Vec<_>, Vec<_>) = files.into_iter().partition(subtitles);
    if films.is_empty() && !open {
        return tell(app, "Subtitles need a film. Open that first, then drop them on it");
    }
    let alone = films.len() <= 1 && !over_queue;
    if !films.is_empty() {
        send.send(Command::Open { items: films, add: over_queue }).ok();
    }
    // With several films nobody knows whose they are, except mpv by the names.
    if alone {
        words.into_iter().for_each(|file| drop(send.send(Command::AddSubtitle { file })));
    }
}

fn drag(app: &App, what: Drag, send: &Sender<Command>) {
    thread_local!(static OVER_QUEUE: Cell<bool> = const { Cell::new(false) });
    match what {
        Drag::Over(x) => {
            let over_queue = app.get_side() == "queue" && x > app.get_stage_width();
            OVER_QUEUE.set(over_queue);
            app.set_dropping(if over_queue { "Add to the queue" } else { "Let go to watch" }.into());
        }
        Drag::Left => app.set_dropping("".into()),
        Drag::Dropped(files) => {
            app.set_dropping("".into());
            dropped(app, files, OVER_QUEUE.take(), send);
        }
    }
}

fn browse(app: &App, what: String, send: impl Fn(Command) + 'static) {
    let mut d = rfd::AsyncFileDialog::new().set_parent(&app.window().window_handle());
    d = match what.as_str() {
        "subtitle" => d.set_title("Add a subtitle file").add_filter("Subtitles", &SUBTITLES),
        "sound" => d.set_title("Add a sound file"),
        _ => d.set_title("Open"),
    };
    let opened = slint::spawn_local(async move {
        let file = |f: &rfd::FileHandle| f.path().to_string_lossy().into_owned();
        if matches!(what.as_str(), "subtitle" | "sound") {
            let Some(f) = d.pick_file().await else { return };
            send(if what == "sound" { Command::AddAudio { file: file(&f) } } else { Command::AddSubtitle { file: file(&f) } });
        } else if let Some(files) = d.pick_files().await {
            send(Command::Open { items: files.iter().map(file).collect(), add: what == "add" });
        }
    });
    if let Err(e) = opened {
        tracing::error!("no file dialog: {e}");
    }
}

/// Opens the window in the size it had last, and writes every new size down.
struct Size {
    database: PathBuf,
    known: Cell<(f32, f32)>,
    timer: Timer,
}

impl Size {
    const NAME: &'static str = "window";

    fn restore(app: &App, dirs: &Dirs) -> Size {
        let database = dirs.data.join("anuvox.db");
        let known = Library::open(&database).and_then(|l| l.recall(Self::NAME)).unwrap_or_default();
        if let Some((width, height)) = known {
            app.window().set_size(slint::LogicalSize::new(width, height));
        }
        Size { database, known: Cell::new(known.unwrap_or_default()), timer: Timer::default() }
    }

    fn look(&self, w: &slint::Window) {
        let size = w.size().to_logical(w.scale_factor());
        let size = (size.width.round(), size.height.round());
        // The size of the whole screen is none to come back to.
        if size == self.known.get() || w.is_fullscreen() || w.is_maximized() {
            return;
        }
        self.known.set(size);
        let database = self.database.clone();
        self.timer.start(TimerMode::SingleShot, Duration::from_secs(1), move || {
            let database = database.clone();
            std::thread::spawn(move || Library::open(&database).and_then(|l| l.keep(Self::NAME, &size)).unwrap_or_else(|e| tracing::warn!("window: {e:#}")));
        });
    }
}

/// Everything the drawing needs to tell others.
pub struct Signals {
    /// mpv can draw now, so a film may be opened.
    pub can_draw: Sender<()>,
    /// mpv draws no more, so it may end.
    pub freed: Sender<()>,
}

pub fn connect(app: &App, mpv: Handle, dirs: &Dirs, page: &Rc<Page>, send: &Sender<Command>, signals: Signals, check: Option<Check>) -> Result<StateSender> {
    let (to_player, weak, settings) = (send.clone(), app.as_weak(), page.clone());
    app.global::<Keys>().on_pressed(move |text, ctrl, alt, shift| {
        if state().status == Status::Idle && keys::writes(&text, ctrl, alt) {
            weak.upgrade().into_iter().for_each(|app| app.invoke_type(text.clone()));
            return "done".into();
        }
        match settings.action(&text, ctrl, alt, shift) {
            Some(keys::Action::Window(what)) => what.into(),
            // A failed send means the player is ending.
            // The usual jump is as long as the settings say.
            Some(keys::Action::Player(Command::Skip { by, rough })) if by.abs() == 5.0 => {
                let by = by.signum() * settings.config().player.skip.clamp(1.0, 600.0);
                to_player.send(Command::Skip { by, rough }).map_or("", |()| "done").into()
            }
            Some(keys::Action::Player(c)) => to_player.send(c).map_or("", |()| "done").into(),
            None => "".into(),
        }
    });
    connect_actions(app, dirs, page, send);
    let to_player = send.clone();
    drop::listen(app, move |app, what| drag(app, what, &to_player));
    #[cfg(target_os = "linux")]
    {
        let (weak, to_player) = (app.as_weak(), send.clone());
        drop::tell(move |what| {
            let to_player = to_player.clone();
            weak.upgrade_in_event_loop(move |app| drag(&app, what, &to_player)).ok();
        });
    }
    app.set_can_drop(true);
    SHOWN.with_borrow_mut(|s| s.dirs = Some(dirs.clone()));
    look_up_recent(app);

    let states = check.as_ref().map(Check::states);
    let check = Rc::new(RefCell::new(check));
    let (weak, mut picture, size) = (app.as_weak(), None::<Picture>, Size::restore(app, dirs));
    app.window()
        .set_rendering_notifier(move |step, api| {
            let Some(app) = weak.upgrade() else { return };
            match step {
                RenderingState::RenderingSetup => match set_up(&app, mpv, api) {
                    Ok(p) => {
                        picture = Some(p);
                        // Only now is there a window for the desktop to know.
                        if app.global::<Player>().get_on_top() {
                            let weak = app.as_weak();
                            Timer::single_shot(Duration::from_millis(500), move || weak.upgrade().iter().for_each(keep_on_top));
                        }
                        signals.can_draw.send(()).ok();
                    }
                    Err(e) => {
                        tracing::error!("{e:#}");
                        slint::quit_event_loop().ok();
                    }
                },
                RenderingState::BeforeRendering => {
                    let Some(p) = &mut picture else { return };
                    if !app.get_mini() {
                        size.look(app.window());
                    }
                    let scale = app.window().scale_factor();
                    let pixels = |length: f32| (length * scale).round() as u32;
                    match p.draw(pixels(app.get_stage_width()), pixels(app.get_stage_height()), app.get_glass()) {
                        Ok(drawn) => {
                            let film = app.global::<Film>();
                            drawn.picture.into_iter().for_each(|i| film.set_picture(i));
                            drawn.glass.into_iter().for_each(|i| film.set_blurred(i));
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
                    signals.freed.send(()).ok();
                }
                _ => {}
            }
        })
        .context("the window cannot show films")?;
    Ok(StateSender {
        newest: Arc::default(),
        flash: Arc::default(),
        on_the_way: Arc::default(),
        app: app.as_weak(),
        awake: awake::start(),
        check: states,
        #[cfg(target_os = "linux")]
        desktop: None,
    })
}

fn set_up(app: &App, mpv: Handle, api: &GraphicsAPI<'_>) -> Result<Picture> {
    let GraphicsAPI::NativeOpenGL { get_proc_address } = api else { anyhow::bail!("the window does not draw with OpenGL") };
    let weak = app.as_weak();
    let redraw = move || {
        weak.upgrade_in_event_loop(|app| app.window().request_redraw()).ok();
    };
    Picture::new(mpv, get_proc_address, wayland(app), Box::new(redraw))
}

/// Puts the window over all others, or no more, as the settings and the small player want it.
pub fn keep_on_top(app: &App) {
    let on = app.global::<Player>().get_on_top();
    // Failing is only worth a word when somebody has asked for it.
    pin::set(app, on || app.get_mini(), None, move |app, why| {
        if on {
            tell(app, &why);
        }
    });
}

/// The size of the small player for a picture: as wide as chosen, but not higher than that.
fn mini_size(width: f32, p: &anuvox_player::control::Picture) -> (f32, f32) {
    let shape = if p.width > 0 && p.height > 0 { p.height as f32 / p.width as f32 } else { 9.0 / 16.0 };
    let (w, h) = if shape > 1.0 { (width / shape, width) } else { (width, width * shape) };
    (w.max(160.0).round(), h.max(120.0).round())
}

pub fn on_wayland(app: &App) -> bool {
    wayland(app).is_some()
}

/// The connection to the desktop, where that is Wayland.
fn wayland(app: &App) -> Option<*mut std::ffi::c_void> {
    let window = app.window().window_handle();
    match window.display_handle().map(|h| h.as_raw()) {
        Ok(RawDisplayHandle::Wayland(h)) => Some(h.display.as_ptr()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_changes_only_where_it_differs() {
        let model = ModelRc::new(VecModel::from(vec![1, 2, 3]));
        let set = |_| panic!("the model is kept");
        for new in [vec![1, 2, 4, 5, 6], vec![1, 2], vec![1, 2, 3, 9, 9, 9], vec![7, 8, 9]] {
            fill(&model, new.clone(), set);
            assert_eq!(model.iter().collect::<Vec<_>>(), new);
        }
    }

    #[test]
    fn the_small_player_has_the_shape_of_the_picture() {
        let picture = |width, height| anuvox_player::control::Picture { width, height, ..Default::default() };
        assert_eq!(mini_size(480.0, &picture(1920, 1080)), (480.0, 270.0));
        assert_eq!(mini_size(480.0, &picture(1080, 1920)), (270.0, 480.0));
        assert_eq!(mini_size(480.0, &picture(0, 0)), (480.0, 270.0), "sound alone");
        assert_eq!(mini_size(320.0, &picture(2390, 600)), (320.0, 120.0));
    }

    #[test]
    fn sticks_to_normal_and_starts_sentences_large() {
        assert_eq!((snap(98.0, 100.0, 4.0), snap(50.5, 100.0, 4.0)), (100.0, 50.5));
        assert_eq!(sentence("nothing to play"), "Nothing to play");
    }
}
