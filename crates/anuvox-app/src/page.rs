//! The settings page, and the one way by which the window changes settings: into the file
//! first, and from there to the player and the page.

use crate::{
    App, Cap, Choice, Player, Setting, Settings as Global,
    keys::{self, Action, Keys},
    settings::{self, About, Edit, Input, Kind},
    window::{fill, prefer, tell},
};
use anuvox_core::{
    config::{Config, Dirs},
    lang,
};
use anuvox_player::controller::Settings as ForPlayer;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{cell::RefCell, rc::Rc, sync::mpsc::Sender, time::Duration};

pub struct Page {
    app: slint::Weak<App>,
    dirs: Dirs,
    config: RefCell<Config>,
    keys: RefCell<Keys>,
    player: Sender<ForPlayer>,
    section: RefCell<usize>,
    /// Something that cannot be undone and was clicked once.
    sure: RefCell<String>,
    /// Changes of a slider on their way into the file: it is written when the slider rests.
    waiting: RefCell<Vec<Edit>>,
    timer: Timer,
    versions: String,
}

pub fn for_player(c: &Config) -> ForPlayer {
    ForPlayer { player: c.player.clone(), dub: c.dub.clone(), show_notices: false, silent: false }
}

impl Page {
    pub fn new(app: &App, dirs: &Dirs, config: Config, player: Sender<ForPlayer>, versions: String) -> (Rc<Page>, Vec<String>) {
        let (keys, mistakes) = Keys::new(&config.shortcuts);
        let page = Rc::new(Page {
            app: app.as_weak(),
            dirs: dirs.clone(),
            config: config.into(),
            keys: keys.into(),
            player,
            section: 0.into(),
            sure: RefCell::default(),
            waiting: RefCell::default(),
            timer: Timer::default(),
            versions,
        });
        prefer(&page.config().player.dub_language);
        page.connect(app);
        (page, mistakes)
    }

    pub fn config(&self) -> std::cell::Ref<'_, Config> {
        self.config.borrow()
    }

    pub fn action(&self, text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Action> {
        self.keys.borrow().action(text, ctrl, alt, shift)
    }

    fn connect(self: &Rc<Self>, app: &App) {
        let g = app.global::<Global>();
        g.set_sections(ModelRc::new(VecModel::from(settings::SECTIONS.map(SharedString::from).to_vec())));
        macro_rules! on {
            ($set:ident, |$me:ident $(, $arg:ident)*| $do:expr) => {{
                let $me = self.clone();
                g.$set(move |$($arg),*| $do);
            }};
        }
        on!(on_show, |me, n| me.show(n as usize));
        on!(on_find, |me, _words| me.refresh());
        on!(on_switch, |me, id, on| me.input(&id, Input::On(on)));
        on!(on_pick, |me, id, n| me.input(&id, Input::Pick(n as usize)));
        on!(on_step, |me, id, n| me.input(&id, Input::Step(n)));
        on!(on_level, |me, id, x| me.later(&id, Input::Level(x)));
        on!(on_write, |me, id, text| me.input(&id, Input::Text(text.into())));
        on!(on_typing, |me, id, text| me.later(&id, Input::Text(text.into())));
        on!(on_press, |me, id| me.press(&id));
        on!(on_choose_in_list, |me, n| me.choose_language(n as usize));
        on!(on_remove_key, |me, key| me.set_key(&key, None));
        on!(on_take_key, |me, text, ctrl, alt, shift| me.take_key(&text, ctrl, alt, shift));
    }

    fn show(&self, section: usize) {
        *self.section.borrow_mut() = section;
        self.sure.borrow_mut().clear();
        let Some(app) = self.app.upgrade() else { return };
        app.global::<Global>().set_section(section as i32);
        app.global::<Global>().set_search("".into());
        self.refresh();
    }

    fn refresh(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let (g, c, section) = (app.global::<Global>(), self.config.borrow(), *self.section.borrow());
        let about = About { file: Config::path(&self.dirs), pictures: c.player.screenshot_folder().unwrap_or_default(), versions: self.versions.clone() };
        let all = settings::all(&c, &self.keys.borrow(), &about);
        let words = g.get_search();
        let found = if words.trim().is_empty() { all.into_iter().filter(|s| s.section == section).collect() } else { settings::find(all, &words) };
        let mut last = None;
        let rows = found.into_iter().map(|s| {
            let new = !words.trim().is_empty() && last.replace(s.section) != Some(s.section);
            self.row(s, new)
        });
        fill(&g.get_rows(), rows.collect(), |m| g.set_rows(m));
    }

    fn row(&self, s: settings::Setting, heading: bool) -> Setting {
        let words = |v: Vec<String>| ModelRc::new(VecModel::from_iter(v.into_iter().map(SharedString::from)));
        let sure = *self.sure.borrow() == s.id;
        let mut row = Setting {
            id: s.id.into(),
            name: s.name.into(),
            note: s.note.into(),
            heading: if heading { settings::SECTIONS[s.section].into() } else { "".into() },
            ..Default::default()
        };
        let mut kind = |k: &str| row.kind = k.into();
        match s.kind {
            Kind::Switch(on) => {
                kind("switch");
                row.on = on;
            }
            Kind::Pick(options, at) => {
                kind("pick");
                (row.options, row.at) = (words(options), at as i32);
            }
            Kind::Cards(cards, at) => {
                kind("cards");
                let (options, notes) = cards.into_iter().unzip();
                (row.options, row.notes, row.at) = (words(options), words(notes), i32::try_from(at).unwrap_or(-1));
            }
            Kind::Step(text) => {
                kind("step");
                row.text = text.into();
            }
            Kind::Level(x) => {
                kind("level");
                row.level = x;
            }
            Kind::Keys(keys) => {
                kind("keys");
                row.keys = ModelRc::new(VecModel::from_iter(keys.into_iter().map(|k| Cap { shown: keys::shown(&k).into(), key: k.into() })));
            }
            Kind::Text(text) => {
                kind("text");
                row.text = text.into();
            }
            Kind::Languages(codes) => {
                kind("languages");
                let names: Vec<_> = codes.iter().map(|c| lang::name(c).map_or_else(|| c.to_uppercase(), Into::into)).collect();
                row.text = if names.is_empty() { "Choose".into() } else { names.join(", then ").into() };
            }
            Kind::Button(text) => {
                kind("button");
                row.text = if sure { "Really?".into() } else { text.into() };
            }
            Kind::Fact => kind("fact"),
        }
        row
    }

    /// Writes changes into the file and hands the result to everybody. Nothing changes
    /// anywhere when the file cannot be written.
    fn save(&self, edits: Vec<Edit>) {
        if edits.is_empty() {
            return;
        }
        let places: Vec<Vec<&str>> = edits.iter().map(|(p, _)| p.iter().map(String::as_str).collect()).collect();
        let changes: Vec<_> = places.iter().map(Vec::as_slice).zip(edits.iter().map(|(_, v)| v.clone())).collect();
        match Config::change(&self.dirs, &changes) {
            Ok(c) => {
                self.keys.replace(Keys::new(&c.shortcuts).0);
                self.player.send(for_player(&c)).ok(); // fails only when the player has ended
                prefer(&c.player.dub_language);
                self.config.replace(c);
            }
            Err(e) => self.say(&format!("{e:#}")),
        }
        self.refresh();
    }

    fn say(&self, text: &str) {
        if let Some(app) = self.app.upgrade() {
            tell(&app, text);
        }
    }

    pub fn input(&self, id: &str, input: Input) {
        self.sure.borrow_mut().clear();
        let edits = settings::edit(&self.config.borrow(), id, input);
        self.save(edits);
    }

    /// For sliders, which send a value for every pixel.
    pub fn later(self: &Rc<Self>, id: &str, input: Input) {
        let new = settings::edit(&self.config.borrow(), id, input);
        let mut waiting = self.waiting.borrow_mut();
        waiting.retain(|(place, _)| !new.iter().any(|(p, _)| p == place));
        waiting.extend(new);
        let me = self.clone();
        self.timer.start(TimerMode::SingleShot, Duration::from_millis(300), move || me.write_waiting());
    }

    pub fn write_waiting(&self) {
        let waiting = self.waiting.take();
        self.save(waiting);
    }

    fn press(self: &Rc<Self>, id: &str) {
        let first_click = *self.sure.borrow() != id;
        match id {
            "forget" | "usual_keys" if first_click => {
                *self.sure.borrow_mut() = id.into();
                return self.refresh();
            }
            "forget" => {
                if let Some(app) = self.app.upgrade() {
                    app.global::<Player>().invoke_forget_history();
                }
                self.say("Everything played is forgotten");
            }
            "usual_keys" => {
                let edits = self.config.borrow().shortcuts.keys().map(|k| (vec!["shortcuts".to_string(), k.clone()], None)).collect();
                self.save(edits);
            }
            "screenshots" => self.choose_folder(),
            "file" => self.open_file(),
            "audio_languages" | "subtitle_languages" => self.open_list(id),
            _ => {}
        }
        self.sure.borrow_mut().clear();
        self.refresh();
    }

    fn choose_folder(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        let dialog = rfd::AsyncFileDialog::new().set_parent(&app.window().window_handle()).set_title("Folder for saved pictures");
        let me = self.clone();
        let opened = slint::spawn_local(async move {
            if let Some(f) = dialog.pick_folder().await {
                me.input("screenshots", Input::Text(f.path().to_string_lossy().into_owned()));
            }
        });
        if let Err(e) = opened {
            tracing::error!("no folder dialog: {e}");
        }
    }

    fn open_file(&self) {
        // The file may not exist yet; writing nothing new creates it with its head.
        if let Err(e) = Config::change(&self.dirs, &[(&["schema"], Some(i64::from(anuvox_core::config::SCHEMA).into()))]) {
            self.say(&format!("{e:#}")); // and open it all the same, to correct the mistake
        }
        let program = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(e) = std::process::Command::new(program).arg(Config::path(&self.dirs)).spawn() {
            self.say(&format!("{program}: {e}"));
        }
    }

    fn languages(&self, id: &str) -> Vec<String> {
        let p = &self.config.borrow().player;
        if id == "audio_languages" { p.audio_languages.clone() } else { p.subtitle_languages.clone() }
    }

    fn open_list(&self, id: &str) {
        let Some(app) = self.app.upgrade() else { return };
        let (g, chosen) = (app.global::<Global>(), self.languages(id));
        let row = |(i, (code, name)): (usize, (&str, &str))| {
            let at = chosen.iter().position(|c| lang::same(c, code));
            Choice { id: i as i32, name: name.into(), note: at.map(|n| (n + 1).to_string()).unwrap_or_default().into(), on: at.is_some(), voice: false }
        };
        fill(&g.get_list_rows(), lang::all().enumerate().map(row).collect(), |m| g.set_list_rows(m));
        g.set_list_name(if id == "audio_languages" { "Languages you want to hear" } else { "Languages you want to read" }.into());
        g.set_list(id.into());
    }

    fn choose_language(&self, n: usize) {
        let Some(app) = self.app.upgrade() else { return };
        let id = app.global::<Global>().get_list();
        let (Some((code, _)), mut chosen) = (lang::all().nth(n), self.languages(&id)) else { return };
        let before = chosen.len();
        chosen.retain(|c| !lang::same(c, code));
        if chosen.len() == before {
            chosen.push(code.into());
        }
        self.input(&id, Input::Languages(chosen));
        self.open_list(&id);
    }

    fn take_key(&self, text: &str, ctrl: bool, alt: bool, shift: bool) {
        let Some(key) = keys::name(text, ctrl, alt, shift) else { return }; // Ctrl alone: the rest follows
        let Some(app) = self.app.upgrade() else { return };
        let g = app.global::<Global>();
        let waiting = g.get_waiting();
        g.set_waiting("".into());
        let line = waiting.strip_prefix("key:").and_then(|n| n.parse::<usize>().ok()).and_then(|n| self.keys.borrow().lines().into_iter().nth(n));
        let Some(line) = line else { return };
        let before = self.keys.borrow().taken(&key).filter(|name| *name != line.name);
        self.set_key(&key, Some(&line.action));
        if let Some(name) = before {
            self.say(&format!("\"{name}\" was on {} before", keys::shown(&key)));
        }
    }

    fn set_key(&self, key: &str, action: Option<&Action>) {
        self.save(vec![(vec!["shortcuts".into(), key.into()], keys::entry(key, action))]);
    }
}
