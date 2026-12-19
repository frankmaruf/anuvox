//! The assistant panel (section 9): questions about the film, answers as they come, and a
//! tool's wish to be allowed. The assistant runs on its own thread (anuvox_studio::assistant);
//! this side stays on the window's thread and shows what it says.

use crate::{App, Chat, Turn, script, window::state};
use anuvox_core::{
    chat::{Role, Said},
    config::{Config, Dirs, Level},
    secrets::Secrets,
};
use anuvox_llm::chat::{Decision, End, Film, Risk};
use anuvox_studio::assistant::{Ask, Assistant, News};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{cell::RefCell, sync::Arc, time::Duration};

struct Talk {
    dirs: Dirs,
    secrets: Arc<dyn Secrets>,
    /// Started at the first question.
    assistant: Option<Assistant>,
    /// The film the panel shows the conversation of.
    key: String,
    turns: Vec<Turn>,
    answering: bool,
    /// Trusted, for this run only, after a second click.
    trusted: bool,
    sure: bool,
    /// The panel is seen.
    seen: bool,
    /// The film whose earlier conversation was asked for.
    loaded: String,
    timer: Timer,
}

thread_local! {
    static TALK: RefCell<Option<Talk>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Talk) -> T) -> Option<T> {
    TALK.with_borrow_mut(|t| t.as_mut().map(f))
}

fn turn(who: &str, text: &str, note: &str) -> Turn {
    Turn { who: who.into(), text: text.into(), note: note.into(), id: SharedString::new(), others: ModelRc::default() }
}

fn said(s: &Said) -> Turn {
    match s.role {
        Role::User => turn("you", &s.text, ""),
        Role::Assistant => turn("answer", &s.text, s.by.as_deref().unwrap_or_default()),
    }
}

/// How a wish is put to the user.
fn asking(tool: &str, risk: Risk) -> String {
    match risk {
        Risk::Read => format!("It wants to read outside the allowed folders ({tool})"),
        Risk::Write => format!("It wants to write a file ({tool})"),
        Risk::Command => "It wants to run a command".into(),
        Risk::Network => format!("It wants to go on the internet ({tool})"),
        Risk::Other => format!("It wants to use {tool}"),
    }
}

/// The settings' choices as the panel shows them.
fn show_choices(app: &App, dirs: &Dirs, trusted: bool) {
    let g = app.global::<Chat>();
    let Ok(c) = Config::load(dirs) else { return };
    let a = &c.assistant;
    let services = c.services();
    let backends: Vec<SharedString> = std::iter::once("Claude Code".into()).chain(services.iter().map(|p| p.name.as_str().into())).collect();
    let at = services.iter().position(|p| p.name == a.backend).map_or(0, |i| i + 1);
    let profiles: Vec<SharedString> = std::iter::once("As for translating".into()).chain(c.claude_profiles.iter().map(|p| p.name.as_str().into())).collect();
    let profile = c.claude_profiles.iter().position(|p| p.name == a.profile).map_or(0, |i| i + 1);
    let claude = a.backend.is_empty() || at == 0;
    g.set_backends(ModelRc::new(VecModel::from(backends)));
    g.set_backend(at as i32);
    g.set_model(a.model.as_str().into());
    g.set_claude(claude);
    g.set_profiles(ModelRc::new(VecModel::from(profiles)));
    g.set_profile(profile as i32);
    g.set_levels(ModelRc::new(VecModel::from(vec![SharedString::from("Ask first"), "Read only".into(), "Trusted for now".into()])));
    g.set_level(if trusted {
        2
    } else if a.level == Level::ReadOnly {
        1
    } else {
        0
    });
    let to = if claude { "Claude Code, with your Claude login".to_string() } else { a.backend.clone() };
    let tools = match (claude, a.guard_transcript) {
        (false, _) => " It can only read the transcript.",
        (true, true) => " Writing files, running commands and the internet always ask you first. Claude Code keeps its own copy of the conversation in the profile's folder.",
        (true, false) => {
            " Words from the film no longer keep it from acting: Trusted acts without asking. Claude Code keeps its own copy of the conversation in the profile's folder."
        }
    };
    g.set_about(
        format!("Questions go to {to}, with the film's title, the place it is at and the words said in it so far. Words from the film are only data for it.{tools}").into(),
    );
}

fn show(app: &App) {
    let g = app.global::<Chat>();
    with(|t| {
        g.set_turns(ModelRc::new(VecModel::from(t.turns.clone())));
        g.set_answering(t.answering);
    });
    g.set_version(g.get_version() + 1);
}

fn change(dirs: &Dirs, place: &[&str], value: Option<String>) {
    if let Err(e) = Config::change(dirs, &[(place, value.map(Into::into))]) {
        tracing::warn!("the assistant's settings: {e:#}");
    }
}

fn assistant(t: &mut Talk) -> &Assistant {
    if t.assistant.is_none() {
        match Assistant::start(&t.dirs, t.secrets.clone()) {
            Ok(a) => t.assistant = Some(a),
            Err(e) => tracing::error!("the assistant cannot start: {e:#}"),
        }
    }
    t.assistant.as_ref().expect("started")
}

pub fn start(app: &App, dirs: &Dirs, secrets: Arc<dyn Secrets>) {
    TALK.with_borrow_mut(|t| {
        *t = Some(Talk {
            dirs: dirs.clone(),
            secrets,
            assistant: None,
            key: String::new(),
            turns: vec![],
            answering: false,
            trusted: false,
            sure: false,
            seen: false,
            loaded: String::new(),
            timer: Timer::default(),
        });
    });
    show_choices(app, dirs, false);
    let g = app.global::<Chat>();
    let weak = app.as_weak();
    g.on_send(move |text| {
        let Some(app) = weak.upgrade() else { return };
        let s = state();
        let text = text.trim().to_string();
        if text.is_empty() || s.key.is_empty() {
            return;
        }
        let film = Film { title: s.title.clone(), position: s.position, duration: s.duration, lines: script::film_lines() };
        with(|t| {
            t.turns.push(turn("you", &text, ""));
            t.turns.push(turn("working", "Thinking", ""));
            t.answering = true;
            assistant(t).ask(Ask::Question { key: s.key.clone(), text, film });
        });
        app.global::<Chat>().set_draft("".into());
        show(&app);
        awake(&app);
    });
    g.on_stop(|| {
        with(|t| assistant(t).ask(Ask::Stop));
    });
    let weak = app.as_weak();
    g.on_decide(move |id, yes| {
        with(|t| {
            for w in t.turns.iter_mut().filter(|w| w.id == id) {
                w.id = SharedString::new();
                w.note = format!("{} — {}", w.note, if yes { "allowed once" } else { "refused" }).into();
            }
            assistant(t).ask(Ask::Decide { id: id.to_string(), decision: if yes { Decision::Allow } else { Decision::Deny } });
        });
        weak.upgrade().iter().for_each(show);
    });
    let (weak, d) = (app.as_weak(), dirs.clone());
    g.on_choose_backend(move |i| {
        let Some(app) = weak.upgrade() else { return };
        let Ok(c) = Config::load(&d) else { return };
        let name = usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).and_then(|i| c.services().into_iter().nth(i)).map(|p| p.name);
        if name.as_deref().unwrap_or_default() != c.assistant.backend {
            change(&d, &["assistant", "backend"], name.clone());
            change(&d, &["assistant", "model"], None); // a model of one is no model of another
        }
        show_choices(&app, &d, with(|t| t.trusted).unwrap_or_default());
        models(&app, &d, name.unwrap_or_default());
    });
    let (weak, d) = (app.as_weak(), dirs.clone());
    g.on_choose_model(move |m| {
        let m = m.trim().to_string();
        change(&d, &["assistant", "model"], (!m.is_empty()).then_some(m));
        weak.upgrade().iter().for_each(|app| show_choices(app, &d, with(|t| t.trusted).unwrap_or_default()));
    });
    let (weak, d) = (app.as_weak(), dirs.clone());
    g.on_choose_profile(move |i| {
        let Ok(c) = Config::load(&d) else { return };
        let name = usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).and_then(|i| c.claude_profiles.get(i)).map(|p| p.name.clone());
        change(&d, &["assistant", "profile"], name);
        weak.upgrade().iter().for_each(|app| show_choices(app, &d, with(|t| t.trusted).unwrap_or_default()));
    });
    let (weak, d) = (app.as_weak(), dirs.clone());
    g.on_choose_level(move |i| {
        let Some(app) = weak.upgrade() else { return };
        let trusted = with(|t| {
            if i == 2 && !t.sure && !t.trusted {
                // Trust is given deliberately: a second click.
                t.sure = true;
                t.turns.push(turn(
                    "note",
                    "Trusted, for this run of Anuvox: Claude Code runs commands in a sandbox that reads only the allowed folders. While words from the film are in the conversation, \
                     writing, commands and the internet still ask you first, unless that is switched off in the settings. Choose it again to trust it.",
                    "",
                ));
                return t.trusted;
            }
            t.sure = false;
            t.trusted = i == 2;
            let trusted = t.trusted;
            assistant(t).ask(Ask::Trust(trusted));
            t.trusted
        })
        .unwrap_or_default();
        if i < 2 {
            change(&d, &["assistant", "level"], (i == 1).then(|| "read-only".to_string()));
        }
        show_choices(&app, &d, trusted);
        show(&app);
    });
    let (weak, d) = (app.as_weak(), dirs.clone());
    g.on_try_with(move |name| {
        let Some(app) = weak.upgrade() else { return };
        let Ok(c) = Config::load(&d) else { return };
        let to = if name == "Claude Code" { 0 } else { c.services().iter().position(|p| p.name == name.as_str()).map_or(0, |i| i + 1) };
        app.global::<Chat>().invoke_choose_backend(to as i32);
    });
    let weak = app.as_weak();
    g.on_forget(move || {
        with(|t| {
            if !t.key.is_empty() {
                let key = t.key.clone();
                assistant(t).ask(Ask::Forget { key });
            }
            t.turns.clear();
            t.answering = false;
        });
        weak.upgrade().iter().for_each(show);
    });
    let (weak, d) = (app.as_weak(), dirs.clone());
    g.on_shown(move |seen| {
        let Some(app) = weak.upgrade() else { return };
        with(|t| t.seen = seen);
        if seen {
            show_choices(&app, &d, with(|t| t.trusted).unwrap_or_default());
        }
        awake(&app);
    });
}

/// Follows the assistant while its panel is seen or it answers; otherwise costs nothing.
fn awake(app: &App) {
    let weak = app.as_weak();
    with(|t| {
        let wanted = t.seen || t.answering;
        if wanted && !t.timer.running() {
            t.timer.start(TimerMode::Repeated, Duration::from_millis(80), move || weak.upgrade().iter().for_each(follow));
        } else if !wanted {
            t.timer.stop();
        }
    });
}

/// The settings changed elsewhere: the panel shows them as they are now.
pub fn settings_changed(app: &App) {
    let Some((dirs, trusted)) = with(|t| (t.dirs.clone(), t.trusted)) else { return };
    show_choices(app, &dirs, trusted);
}

/// The models a provider offers, fetched beside the window (FR-AI-005).
fn models(app: &App, dirs: &Dirs, backend: String) {
    app.global::<Chat>().set_models(ModelRc::default());
    let Some(secrets) = with(|t| t.secrets.clone()) else { return };
    if backend.is_empty() {
        return;
    }
    let (weak, dirs) = (app.as_weak(), dirs.clone());
    std::thread::spawn(move || {
        let Ok(config) = Config::load(&dirs) else { return };
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        let found = runtime.block_on(anuvox_studio::assistant::models(&dirs, &config, secrets.as_ref(), &backend));
        weak.upgrade_in_event_loop(move |app| match found {
            Ok(list) => app.global::<Chat>().set_models(ModelRc::new(VecModel::from(list.into_iter().map(SharedString::from).collect::<Vec<_>>()))),
            Err(e) => tracing::info!("no model list for {backend}: {e:#}"),
        })
        .ok();
    });
}

/// Takes in what the assistant said since the last time, and follows the film.
fn follow(app: &App) {
    let s = state();
    let changed = with(|t| {
        let mut changed = false;
        if t.key != s.key {
            // An answer about the film that went is not waited for: a wish of it could not be seen.
            if t.answering {
                assistant(t).ask(Ask::Stop);
            }
            t.key.clone_from(&s.key);
            t.turns.clear();
            t.answering = false;
            changed = true;
        }
        if t.seen && !t.key.is_empty() && t.loaded != t.key {
            t.loaded.clone_from(&t.key);
            let key = t.key.clone();
            assistant(t).ask(Ask::History { key });
        }
        let mut news = vec![];
        if let Some(a) = &t.assistant {
            while let Some(n) = a.news() {
                news.push(n);
            }
        }
        for n in news {
            changed = true;
            take(t, n, app);
        }
        changed
    })
    .unwrap_or_default();
    if changed {
        show(app);
    }
    awake(app);
}

fn take(t: &mut Talk, n: News, app: &App) {
    let here = |key: &str| key == t.key;
    // While an answer comes, its turn is the last one.
    let answer = |t: &mut Talk| -> usize {
        if t.turns.last().is_none_or(|w| w.who != "answer") {
            t.turns.retain(|w| !(w.who == "working" && w.text == "Thinking"));
            t.turns.push(turn("answer", "", ""));
        }
        t.turns.len() - 1
    };
    match n {
        News::History { key, said: all } if here(&key) => t.turns = all.iter().map(said).collect(),
        News::Piece { key, text } if here(&key) => {
            let i = answer(t);
            t.turns[i].text = format!("{}{text}", t.turns[i].text).into();
        }
        News::Working { key, what } if here(&key) => {
            t.turns.retain(|w| !(w.who == "working" && w.text == "Thinking"));
            t.turns.push(turn("working", &what, ""));
        }
        News::Wish { key, wish } if here(&key) => {
            t.turns.retain(|w| !(w.who == "working" && w.text == "Thinking"));
            t.turns.push(Turn { id: wish.id.as_str().into(), ..turn("wish", &wish.what, &asking(&wish.tool, wish.risk)) });
            let g = app.global::<Chat>();
            g.set_attention(g.get_attention() + 1);
        }
        News::Answered { key, said: s, end } if here(&key) => {
            t.answering = false;
            let note = match &end {
                End::Answered => s.by.clone().unwrap_or_default(),
                End::Refused(why) => format!("Declined{}", why.as_ref().map_or(String::new(), |w| format!(": {w}"))),
                End::CutOff => "The answer was cut off by its length".into(),
            };
            if s.text.is_empty() && matches!(end, End::Refused(_)) {
                // An empty refusal is no turn of its own, only a note.
                t.turns.retain(|w| !(w.who == "answer" && w.text.is_empty()) && !(w.who == "working" && w.text == "Thinking"));
                t.turns.push(turn("note", &note, ""));
            } else {
                let i = answer(t);
                // The whole answer as it was given, not the pieces as they came.
                t.turns[i] = turn("answer", &s.text, &note);
            }
        }
        News::Failed { key, question, why, others } if here(&key) => {
            t.answering = false;
            t.turns.retain(|w| !(w.who == "working" && w.text == "Thinking") && !(w.who == "answer" && w.text.is_empty()));
            // The question goes back into the field, to be asked again.
            if t.turns.last().is_some_and(|w| w.who == "you" && w.text == question.as_str()) {
                t.turns.pop();
            }
            app.global::<Chat>().set_draft(question.into());
            let others: Vec<SharedString> = if why == "stopped" { vec![] } else { others.into_iter().map(Into::into).collect() };
            t.turns.push(Turn { others: ModelRc::new(VecModel::from(others)), ..turn("failed", if why == "stopped" { "Stopped" } else { &why }, "") });
        }
        _ => {} // about another film
    }
}
