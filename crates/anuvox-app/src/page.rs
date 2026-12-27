//! The settings page, and the one way by which the window changes settings: into the file
//! first, and from there to the player and the page.

use crate::{
    App, Cap, Choice, Guide, Player, Setting, Settings as Global,
    keys::{self, Action, Keys},
    settings::{self, About, ENHANCE, Edit, Held, Input, Kind, ModelAction, signed, tuning},
    window::{fill, prefer, state, tell},
};
use anuvox_core::{
    cache,
    config::{Config, Dirs, THIS_COMPUTER},
    lang, models,
    secrets::{Secrets, masked, provider_key},
    storage::{self, Amount, Kept, Open},
};
use anuvox_player::controller::Settings as ForPlayer;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

/// A model on its way: bytes so far and in all, and a way to stop it.
struct Coming {
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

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
    /// Logins by profile name; "" is Claude Code as installed. Asked for when they are shown.
    accounts: RefCell<BTreeMap<String, String>>,
    /// The voice that is being tried.
    speaking: RefCell<String>,
    /// Bytes of dub sound, counted when the dubbing settings are shown: the folder can be large.
    dub_bytes: RefCell<Option<u64>>,
    /// What is kept, and all of it together, counted when the storage settings are shown.
    kept: RefCell<BTreeMap<Kept, Amount>>,
    all_bytes: RefCell<Option<u64>>,
    /// Where keys of services are kept, and the end of each as far as it was looked up: the
    /// keyring is asked only when the assistant's settings are shown.
    secrets: Arc<dyn Secrets>,
    keys_seen: RefCell<BTreeMap<String, String>>,
    /// Models being downloaded, by their id. They go on while the page is closed.
    coming: RefCell<BTreeMap<String, Coming>>,
}

/// The section with everything about dubs.
const DUBBING: usize = 4;

thread_local! {
    /// For answers of other threads, which cannot hold the page itself.
    static HERE: RefCell<std::rc::Weak<Page>> = RefCell::default();
}

/// Does something with the page from any thread, as soon as the window comes to it.
fn later_on_page(app: &slint::Weak<App>, act: impl FnOnce(&Rc<Page>) + Send + 'static) {
    let found = move |_: App| {
        if let Some(page) = HERE.with_borrow(|p| p.upgrade()) {
            act(&page);
        }
    };
    app.upgrade_in_event_loop(found).ok();
}

fn account(config: &Config, name: &str) -> String {
    let profile = config.claude_profiles.iter().find(|p| p.name == name);
    match anuvox_studio::account(config, profile) {
        Ok(a) if a.logged_in => {
            let plan = a.subscription_type.map(|p| format!(", {p} plan")).unwrap_or_default();
            format!("{}{plan}", a.email.unwrap_or_else(|| "Logged in".into()))
        }
        Ok(_) => "Not logged in. Start Claude Code with this profile once".into(),
        Err(e) => format!("{e:#}"),
    }
}

pub fn for_player(dirs: &Dirs, c: &Config) -> ForPlayer {
    ForPlayer { player: c.player.clone(), dub: c.dub.clone(), show_notices: false, silent: false, ytdlp: anuvox_core::online::ytdlp(dirs, c) }
}

/// Opens a file or folder with the program the system has for it.
fn open(path: &std::path::Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let started = std::process::Command::new(program).arg(path).spawn();
    started.map(drop).map_err(|e| std::io::Error::new(e.kind(), format!("{program}: {e}")))
}

/// The settings that change how the window itself looks and behaves.
fn show_choices(app: &App, c: &Config) {
    let p = app.global::<Player>();
    p.set_show_left(c.player.time_left);
    p.set_progress_line(c.player.progress_line);
    p.set_pause_in_settings(c.player.pause_in_settings);
    p.set_hide_after((c.player.hide_after.clamp(1.0, 15.0) * 1000.0) as i64);
    p.set_start_fullscreen(c.player.start_fullscreen);
    p.set_enhance(ENHANCE.iter().position(|e| e.0 == c.player.enhance).unwrap_or(0) as i32);
    let tuned = |id| signed(tuning(&c.player, id)).into();
    p.set_brightness(tuned("brightness"));
    p.set_contrast(tuned("contrast"));
    p.set_saturation(tuned("saturation"));
    if p.get_on_top() != c.player.on_top {
        p.set_on_top(c.player.on_top);
        crate::window::keep_on_top(app);
    }
}

impl Page {
    pub fn new(app: &App, dirs: &Dirs, config: Config, player: Sender<ForPlayer>, versions: String, secrets: Arc<dyn Secrets>) -> (Rc<Page>, Vec<String>) {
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
            accounts: RefCell::default(),
            speaking: RefCell::default(),
            dub_bytes: RefCell::default(),
            kept: RefCell::default(),
            all_bytes: RefCell::default(),
            secrets,
            keys_seen: RefCell::default(),
            coming: RefCell::default(),
        });
        HERE.set(Rc::downgrade(&page));
        prefer(&page.config().player.dub_language);
        show_choices(app, &page.config());
        page.connect(app);
        page.know_speakers();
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
        on!(on_remove, |me, id, n| me.remove_from(&id, n as usize));
        on!(on_secret, |me, id, text| me.take_secret(&id, &text));
        on!(on_choose_in_list, |me, n| me.choose_in_list(n as usize));
        on!(on_remove_key, |me, key| me.set_key(&key, None));
        on!(on_take_key, |me, text, ctrl, alt, shift| me.take_key(&text, ctrl, alt, shift));
        let guide = app.global::<Guide>();
        let me = self.clone();
        guide.on_choose(move |n| me.guide_language(n));
        let me = self.clone();
        guide.on_listen(move || {
            let Some(app) = me.app.upgrade() else { return };
            if let Some(l) = usize::try_from(app.global::<Guide>().get_chosen()).ok().and_then(|n| lang::TARGETS.iter().rev().nth(n)) {
                me.try_voice(&format!("voice:{}", l.code));
            }
        });
        let me = self.clone();
        guide.on_start(move || me.guide_start());
        let weak = app.as_weak();
        guide.on_close(move || {
            if let Some(app) = weak.upgrade() {
                app.global::<Guide>().set_shown(false);
            }
        });
    }

    /// The guide at the first dub: no language is chosen yet.
    pub fn open_guide(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let g = app.global::<Guide>();
        let names = lang::TARGETS.iter().rev().map(|l| SharedString::from(l.name)).collect::<Vec<_>>();
        let own = lang::TARGETS.iter().rev().map(|l| SharedString::from(crate::view::own_name(l.code))).collect::<Vec<_>>();
        g.set_languages(ModelRc::new(VecModel::from(names)));
        g.set_own(ModelRc::new(VecModel::from(own)));
        g.set_chosen(-1);
        g.set_needs("".into());
        g.set_shown(true);
        self.look_around();
        self.show_guide_account();
    }

    fn guide_language(&self, n: i32) {
        let Some(app) = self.app.upgrade() else { return };
        let Some(l) = usize::try_from(n).ok().and_then(|n| lang::TARGETS.iter().rev().nth(n)) else { return };
        let g = app.global::<Guide>();
        g.set_chosen(n);
        g.set_needs(anuvox_studio::missing(&self.dirs, &self.config.borrow(), l.code).join("\n").into());
    }

    fn guide_start(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let g = app.global::<Guide>();
        let Some(n) = usize::try_from(g.get_chosen()).ok().filter(|n| *n < lang::TARGETS.len()) else { return };
        g.set_shown(false);
        self.input("dub_language", Input::Pick(n));
        app.global::<Player>().invoke_choose_language(n as i32);
    }

    /// Whose plan translates, as far as it is known yet.
    fn show_guide_account(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let c = self.config.borrow();
        let g = app.global::<Guide>();
        if c.translation.provider.is_empty() {
            let name = c.translation.profile.clone();
            let login = self.accounts.borrow().get(&name).cloned().unwrap_or_else(|| "One moment".into());
            let who = if name.is_empty() { "Claude Code as it is installed".to_string() } else { format!("The Claude profile \"{name}\"") };
            g.set_account(format!("{who}: {login}. Only the words are sent, to be translated").into());
        } else if c.translation.provider == THIS_COMPUTER {
            let t = &c.translation;
            let model = if t.provider_model.trim().is_empty() { "no model chosen yet (Settings, Models)".to_string() } else { settings::model_title(&t.provider_model) };
            g.set_account(format!("A model on this computer: {model}. No account, and nothing leaves this computer").into());
        } else {
            let t = &c.translation;
            let model = if t.provider_model.trim().is_empty() { "no model chosen yet".to_string() } else { format!("the model {}", t.provider_model) };
            g.set_account(format!("{}, with {model}, paid by its account. Only the words are sent, to be translated", t.provider).into());
        }
        g.set_speaking(!self.speaking.borrow().is_empty());
    }

    fn show(&self, section: usize) {
        // The panel may have changed the file meanwhile.
        self.take_in(Config::load(&self.dirs));
        *self.section.borrow_mut() = section;
        self.sure.borrow_mut().clear();
        let Some(app) = self.app.upgrade() else { return };
        app.global::<Global>().set_section(section as i32);
        app.global::<Global>().set_search("".into());
        if section == DUBBING {
            self.look_around();
            self.count_dub_sound();
        }
        if section == settings::STORAGE {
            self.count_kept();
        }
        // Both show the providers with the end of their key: the assistant's and the translator's.
        if section == settings::ASSISTANT || section == DUBBING {
            self.look_up_keys();
        }
        self.refresh();
    }

    /// The end of every provider's key, from the keyring, beside the window.
    fn look_up_keys(&self) {
        let providers: Vec<String> = self.config.borrow().providers.iter().filter(|p| p.key).map(|p| p.name.clone()).collect();
        let (secrets, app) = (self.secrets.clone(), self.app.clone());
        std::thread::spawn(move || {
            let seen: BTreeMap<String, String> = providers
                .into_iter()
                .map(|name| {
                    let shown = match secrets.get(&provider_key(&name)) {
                        Ok(Some(key)) => masked(&key),
                        Ok(None) => "none yet".into(),
                        Err(e) => format!("{e:#}"),
                    };
                    (name, shown)
                })
                .collect();
            later_on_page(&app, move |page| {
                page.keys_seen.replace(seen);
                page.refresh();
            });
        });
    }

    /// A key entered for the chosen provider: into the keyring, nowhere else, not even the
    /// settings page's memory.
    fn take_secret(&self, id: &str, key: &str) {
        let key = key.trim().to_string();
        let name = match id {
            "assistant_key" => self.config.borrow().assistant.backend.clone(),
            "translation_key" => self.config.borrow().translation.provider.clone(),
            _ => return,
        };
        if key.is_empty() || name.is_empty() {
            return;
        }
        let (secrets, app) = (self.secrets.clone(), self.app.clone());
        std::thread::spawn(move || {
            let done = secrets.set(&provider_key(&name), &key).map(|()| masked(&key));
            later_on_page(&app, move |page| match done {
                Ok(shown) => {
                    // A dub waiting for this key goes on now, not when its wait is over.
                    if page.config.borrow().translation.provider == name
                        && let Some(app) = page.app.upgrade()
                    {
                        app.global::<Player>().invoke_dub_again();
                    }
                    page.keys_seen.borrow_mut().insert(name, shown);
                    page.say("The key is kept in the system's keyring");
                    page.refresh();
                }
                Err(e) => page.say(&format!("{e:#}")),
            });
        });
    }

    /// A row of a list taken away: a Claude profile, a provider (and its key), a folder.
    fn remove_from(&self, id: &str, n: usize) {
        match id {
            "profile" => self.remove_profile(n),
            "assistant_with" | "translate_with" => {
                let Some(name) = n.checked_sub(settings::FIXED).and_then(|i| self.config.borrow().providers.get(i).map(|p| p.name.clone())) else { return };
                self.take_in(Config::remove_provider(&self.dirs, &name));
                let secrets = self.secrets.clone();
                std::thread::spawn(move || {
                    if let Err(e) = secrets.delete(&provider_key(&name)) {
                        tracing::warn!("the key of {name} stays in the keyring: {e:#}");
                    }
                });
                self.refresh();
            }
            "assistant_folders" => {
                let mut folders = self.config.borrow().assistant.allowed_dirs.clone();
                if n < folders.len() {
                    folders.remove(n);
                    self.set_folders(&folders);
                }
            }
            _ => {}
        }
    }

    fn set_folders(&self, folders: &[std::path::PathBuf]) {
        let list: toml_edit::Array = folders.iter().map(|f| f.display().to_string()).collect();
        self.take_in(Config::change(&self.dirs, &[(&["assistant", "allowed_dirs"], (!folders.is_empty()).then(|| list.into()))]));
        self.refresh();
    }

    fn add_folder(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        let dialog = rfd::AsyncFileDialog::new().set_parent(&app.window().window_handle()).set_title("A folder the assistant may read");
        let me = self.clone();
        let opened = slint::spawn_local(async move {
            let Some(f) = dialog.pick_folder().await else { return };
            let folder = f.path().to_path_buf();
            if !anuvox_llm::claude_assistant::plain_folder(&folder) {
                me.say("A folder whose name has a comma or bracket cannot be given to Claude Code safely yet");
                return;
            }
            let mut folders = me.config.borrow().assistant.allowed_dirs.clone();
            if !folders.contains(&folder) {
                folders.push(folder);
                me.set_folders(&folders);
            }
        });
        if let Err(e) = opened {
            tracing::error!("no folder dialog: {e}");
        }
    }

    /// The providers one can add, as presets/providers.toml lists them.
    /// The providers that can be added, for the assistant or for translating (`list`).
    fn open_presets(&self, list: &str) {
        let Some(app) = self.app.upgrade() else { return };
        let g = app.global::<Global>();
        let rows = anuvox_core::config::provider_presets()
            .into_iter()
            .enumerate()
            .map(|(i, p)| Choice { id: i as i32, name: p.name.into(), note: p.base_url.into(), on: false, voice: false })
            .collect();
        fill(&g.get_list_rows(), rows, |m| g.set_list_rows(m));
        g.set_list_name("Add a provider".into());
        g.set_list(list.into());
    }

    fn choose_in_list(&self, n: usize) {
        let Some(app) = self.app.upgrade() else { return };
        let list = app.global::<Global>().get_list().to_string();
        if !matches!(list.as_str(), "assistant_with" | "translate_with") {
            return self.choose_language(n);
        }
        app.global::<Global>().set_list("".into());
        let Some(preset) = anuvox_core::config::provider_presets().into_iter().nth(n) else { return };
        match Config::add_provider(&self.dirs, &preset) {
            Ok((c, name)) => {
                self.take_in(Ok(c));
                // Chosen at once: its key is asked for next.
                let at = self.config.borrow().services().iter().position(|p| p.name == name).map_or(0, |i| i + 1);
                self.input(&list, Input::Pick(at));
                self.look_up_keys();
            }
            Err(e) => self.say(&format!("{e:#}")),
        }
        self.refresh();
    }

    /// What is not there for dubbing into the user's language, or into any one.
    fn missing(&self, c: &Config) -> Vec<String> {
        let language = Some(c.player.dub_language.as_str()).filter(|l| !l.is_empty()).unwrap_or(lang::TARGETS[0].code);
        anuvox_studio::missing(&self.dirs, c, language)
    }

    /// Asks every profile for its login. That takes a second, so the page shows them as they
    /// come.
    fn look_around(&self) {
        let config = self.config.borrow().clone();
        for name in std::iter::once(String::new()).chain(config.claude_profiles.iter().map(|p| p.name.clone())) {
            self.accounts.borrow_mut().entry(name.clone()).or_insert("One moment".into());
            let (config, app) = (config.clone(), self.app.clone());
            std::thread::spawn(move || {
                let login = account(&config, &name);
                later_on_page(&app, move |page| {
                    page.accounts.borrow_mut().insert(name, login);
                    page.refresh();
                });
            });
        }
    }

    fn add_profile(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        let mut dialog = rfd::AsyncFileDialog::new().set_parent(&app.window().window_handle()).set_title("The folder of a Claude profile, for example .claude-work");
        if let Some(home) = directories::UserDirs::new() {
            dialog = dialog.set_directory(home.home_dir());
        }
        let me = self.clone();
        let opened = slint::spawn_local(async move {
            if let Some(f) = dialog.pick_folder().await {
                me.take_profile(f.path());
            }
        });
        if let Err(e) = opened {
            tracing::error!("no folder dialog: {e}");
        }
    }

    /// The profile is called like its folder, without the dot that hides it.
    pub fn take_profile(&self, folder: &std::path::Path) {
        let name = folder.file_name().unwrap_or_default().to_string_lossy().trim_start_matches('.').to_string();
        self.take_in(Config::add_profile(&self.dirs, &name, folder));
        self.look_around();
        self.refresh();
    }

    fn remove_profile(&self, row: usize) {
        let name = row.checked_sub(1).and_then(|i| self.config.borrow().claude_profiles.get(i).map(|p| p.name.clone()));
        if let Some(name) = name {
            self.take_in(Config::remove_profile(&self.dirs, &name));
            self.refresh();
        }
    }

    /// Speaks a sentence with the voice of this language.
    pub fn try_voice(&self, id: &str) {
        if !self.speaking.borrow().is_empty() {
            return;
        }
        *self.speaking.borrow_mut() = id.into();
        let (config, dirs, app, code) = (self.config.borrow().clone(), self.dirs.clone(), self.app.clone(), id.trim_start_matches("voice:").to_string());
        let output = state().output;
        std::thread::spawn(move || {
            let device = (output != "auto").then(|| output.split_once('/').map_or(output.clone(), |(_, n)| n.to_string()));
            let result = anuvox_studio::sample(&dirs, &config, &code).and_then(|a| anuvox_player::play_once(&a, device.as_deref()));
            later_on_page(&app, move |page| {
                page.speaking.borrow_mut().clear();
                if let Err(e) = result {
                    page.say(&format!("The voice cannot be tried: {e:#}"));
                }
                page.refresh();
            });
        });
        self.refresh();
    }

    fn refresh(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let (g, c, section) = (app.global::<Global>(), self.config.borrow(), *self.section.borrow());
        let words = g.get_search();
        // Looks into some folders, so only where it is seen.
        let missing = if section == DUBBING || !words.is_empty() { self.missing(&c) } else { vec![] };
        let about = About {
            file: Config::path(&self.dirs),
            pictures: c.player.screenshot_folder().unwrap_or_default(),
            versions: self.versions.clone(),
            accounts: self.accounts.borrow().clone(),
            missing,
            dub_bytes: *self.dub_bytes.borrow(),
            keys: self.keys_seen.borrow().clone(),
            speakers: (section == DUBBING || !words.is_empty()) && anuvox_studio::tells_speakers(&self.dirs, &c),
            models: if section == settings::MODELS || !words.is_empty() {
                models::catalogue()
                    .into_iter()
                    .map(|e| {
                        let h = self.held(&e);
                        (e, h)
                    })
                    .collect()
            } else {
                vec![]
            },
            local_models: if matches!(section, DUBBING | settings::ASSISTANT) || !words.is_empty() { models::local_models(&self.dirs) } else { vec![] },
            models_folder: models::folder(&self.dirs),
            free: if section == settings::MODELS { models::free_space(&models::folder(&self.dirs)) } else { None },
            sure: self.sure.borrow().clone(),
            spent: anuvox_llm::spending::session().now().words(),
            kept: self.kept.borrow().clone(),
            all_bytes: *self.all_bytes.borrow(),
            dirs: Some(self.dirs.clone()),
            undo: Config::before_reset(&self.dirs).is_file(),
        };
        drop(c);
        self.show_guide_account();
        let c = self.config.borrow();
        let all = settings::all(&c, &self.keys.borrow(), &about);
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
            Kind::Profiles(list, at, fixed) => {
                kind("profiles");
                let (names, logins) = list.into_iter().unzip();
                (row.options, row.notes, row.at, row.fixed) = (words(names), words(logins), at as i32, fixed as i32);
            }
            Kind::Actions(labels) => {
                kind("actions");
                row.options = words(labels);
            }
            Kind::Voice(options, at) => {
                kind("voice");
                (row.options, row.at) = (words(options), at.map_or(-1, |n| n as i32));
                row.text = if *self.speaking.borrow() == row.id.as_str() { "One moment".into() } else { "Listen".into() };
            }
            Kind::Fact => kind("fact"),
            Kind::Secret(now) => {
                kind("secret");
                row.text = now.into();
            }
            Kind::Folders(list) => {
                kind("folders");
                row.options = words(list);
            }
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
        self.take_in(Config::change(&self.dirs, &changes));
        self.refresh();
    }

    /// Goes on with changed settings, or says why they could not be changed.
    fn take_in(&self, new: anyhow::Result<Config>) {
        match new {
            Ok(c) => {
                self.keys.replace(Keys::new(&c.shortcuts).0);
                self.player.send(for_player(&self.dirs, &c)).ok(); // fails only when the player has ended
                prefer(&c.player.dub_language);
                if let Some(app) = self.app.upgrade() {
                    show_choices(&app, &c);
                }
                self.config.replace(c);
                self.know_speakers();
                if let Some(app) = self.app.upgrade() {
                    crate::chat::settings_changed(&app);
                }
            }
            Err(e) => self.say(&format!("{e:#}")),
        }
    }

    fn say(&self, text: &str) {
        if let Some(app) = self.app.upgrade() {
            tell(&app, text);
        }
    }

    pub fn input(&self, id: &str, input: Input) {
        if let Some((kind, Input::Pick(n))) = id.strip_prefix("store:").and_then(Kept::from_name).map(|k| (k, &input)) {
            return self.store_action(kind, id, *n);
        }
        self.sure.borrow_mut().clear();
        if let ("assistant_address", Input::Text(url)) = (id, &input) {
            let name = self.config.borrow().assistant.backend.clone();
            self.take_in(Config::set_provider_address(&self.dirs, &name, url));
            return self.refresh();
        }
        if let Some(model) = id.strip_prefix("model:") {
            if let Input::Pick(n) = input {
                self.model_action(model, n);
            }
            return;
        }
        if let ("translation_local" | "assistant_local", Input::Pick(n)) = (id, &input) {
            let Some(file) = models::local_models(&self.dirs).into_iter().nth(*n) else { return };
            let place = if id == "translation_local" { ["translation", "provider_model"] } else { ["assistant", "model"] };
            return self.save(vec![(place.map(String::from).to_vec(), Some(file.into()))]);
        }
        let edits = settings::edit(&self.config.borrow(), id, input);
        self.save(edits);
        // The model on this computer chosen: with one model there, that one; with more, the
        // one the user picks.
        let c = self.config.borrow().clone();
        let local = models::local_models(&self.dirs);
        if local.len() == 1 {
            if id == "translate_with" && c.translation.provider == THIS_COMPUTER && c.translation.provider_model.is_empty() {
                self.save(vec![(vec!["translation".into(), "provider_model".into()], Some(local[0].as_str().into()))]);
            }
            if id == "assistant_with" && c.assistant.backend == THIS_COMPUTER && c.assistant.model.is_empty() {
                self.save(vec![(vec!["assistant".into(), "model".into()], Some(local[0].as_str().into()))]);
            }
        }
    }

    /// A model's button: download, stop, use or remove it.
    fn model_action(&self, id: &str, n: usize) {
        let Some(entry) = models::catalogue().into_iter().find(|e| e.id == id) else { return };
        let row = format!("model:{id}");
        let sure = std::mem::take(&mut *self.sure.borrow_mut()) == row;
        let held = self.held(&entry);
        let Some((action, _)) = settings::model_actions(&self.config.borrow(), &entry, &held, sure).into_iter().nth(n) else { return };
        match action {
            ModelAction::Download => self.download(entry),
            ModelAction::Stop => {
                if let Some(c) = self.coming.borrow().get(id) {
                    c.stop.store(true, Ordering::Relaxed);
                }
            }
            ModelAction::Use => {
                let file = entry.main_file().to_string();
                let edits: Vec<Edit> = match entry.role {
                    models::Role::Recognition => vec![(vec!["asr".into(), "model".into()], Some(file.into()))],
                    models::Role::Translation => {
                        vec![(vec!["translation".into(), "provider".into()], Some(THIS_COMPUTER.into())), (vec!["translation".into(), "provider_model".into()], Some(file.into()))]
                    }
                    models::Role::Voice | models::Role::Speakers => vec![],
                };
                self.save(edits);
                self.say(&format!("{} is used from now on", entry.title));
            }
            ModelAction::Remove if !sure => *self.sure.borrow_mut() = row,
            ModelAction::Remove => match models::remove(&self.dirs, &entry) {
                Ok(freed) => self.say(&format!("{} removed, {} freed", entry.title, models::gigabytes(freed))),
                Err(e) => self.say(&format!("{e:#}")),
            },
        }
        self.refresh();
    }

    /// Where a model stands now.
    fn held(&self, e: &models::Entry) -> Held {
        if let Some(c) = self.coming.borrow().get(&e.id) {
            return Held::Coming(c.done.load(Ordering::Relaxed), c.total.load(Ordering::Relaxed));
        }
        let missing = e.missing(&self.dirs);
        if missing == 0 {
            Held::There
        } else if missing < e.size() || models::folder(&self.dirs).join(format!("{}.part", e.main_file())).exists() {
            Held::Partly(missing)
        } else {
            Held::Missing
        }
    }

    /// Downloads a model beside the window; the page shows how far it is twice a second.
    fn download(&self, entry: models::Entry) {
        let coming = Coming { done: Arc::default(), total: Arc::new(AtomicU64::new(entry.missing(&self.dirs))), stop: Arc::default() };
        let (done, total, stop) = (coming.done.clone(), coming.total.clone(), coming.stop.clone());
        if self.coming.borrow_mut().insert(entry.id.clone(), coming).is_some() {
            return;
        }
        let (app, dirs) = (self.app.clone(), self.dirs.clone());
        std::thread::spawn(move || {
            let shown = std::sync::Mutex::new(Instant::now());
            let progress = |so_far: u64, all: u64| {
                done.store(so_far, Ordering::Relaxed);
                total.store(all, Ordering::Relaxed);
                let mut last = shown.lock().unwrap_or_else(|e| e.into_inner());
                if last.elapsed() > Duration::from_millis(500) {
                    *last = Instant::now();
                    later_on_page(&app, |page| page.refresh_models());
                }
            };
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(anyhow::Error::from)
                .and_then(|r| r.block_on(models::download(&dirs, &entry, &progress, &stop)));
            later_on_page(&app, move |page| {
                page.coming.borrow_mut().remove(&entry.id);
                match result {
                    Ok(()) => {
                        page.say(&format!("{} is downloaded", entry.title));
                        // The first model on this computer, where one is wanted: that one.
                        let c = page.config.borrow().clone();
                        if entry.role == models::Role::Translation && c.translation.provider == THIS_COMPUTER && c.translation.provider_model.is_empty() {
                            page.save(vec![(vec!["translation".into(), "provider_model".into()], Some(entry.main_file().into()))]);
                        }
                    }
                    Err(e) if e.is::<models::Stopped>() => page.say(&format!("{} stopped; it goes on from there next time", entry.title)),
                    Err(e) => page.say(&format!("{e:#}")),
                }
                page.refresh();
            });
        });
        self.refresh();
    }

    /// The models' rows, while they are seen.
    fn refresh_models(&self) {
        if *self.section.borrow() == settings::MODELS {
            self.refresh();
        }
    }

    /// For sliders, which send a value for every pixel, and fields as they are typed in.
    pub fn later(self: &Rc<Self>, id: &str, input: Input) {
        // A model's name half typed can be the name of another, dearer one: it counts on Enter.
        if matches!(id, "translation_model" | "assistant_model" | "translation_price" | "spend_cap") {
            return;
        }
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
            "forget" | "usual_keys" | "clear_dubs" | "forget_here" | "store_all" | "reset_all" if first_click => {
                *self.sure.borrow_mut() = id.into();
                return self.refresh();
            }
            section if section.starts_with("reset:") && first_click => {
                *self.sure.borrow_mut() = id.into();
                return self.refresh();
            }
            section if section.starts_with("reset:") => {
                let n = section.trim_start_matches("reset:").parse::<usize>().unwrap_or_default();
                let edits = settings::changed(&self.config.borrow(), n).into_iter().map(|place| (place, None)).collect();
                self.save(edits);
                self.say(&format!("{} is as it was at first", settings::SECTIONS[n]));
            }
            "reset_all" => {
                self.take_in(Config::reset(&self.dirs));
                self.say("All settings are as they were at first. They can be brought back here");
            }
            "reset_undo" => {
                self.take_in(Config::undo_reset(&self.dirs));
                self.say("The settings from before are back");
            }
            "store_all" => {
                self.forget_played();
                self.clear_kept(Kept::ALL.to_vec());
            }
            "forget" | "forget_here" => {
                self.forget_played();
                self.say("Everything played is forgotten");
            }
            "usual_keys" => {
                let edits = self.config.borrow().shortcuts.keys().map(|k| (vec!["shortcuts".to_string(), k.clone()], None)).collect();
                self.save(edits);
            }
            "clear_dubs" => self.clear_dubs(),
            "screenshots" => self.choose_folder(),
            "profile" => self.add_profile(),
            "assistant_with" | "translate_with" => self.open_presets(id),
            "assistant_folders" => self.add_folder(),
            "translation_local" | "assistant_local" => return self.show(settings::MODELS),
            "models_folder" => {
                let folder = models::folder(&self.dirs);
                if let Err(e) = std::fs::create_dir_all(&folder).and_then(|()| open(&folder)) {
                    self.say(&format!("{e}"));
                }
            }
            voice if voice.starts_with("voice:") => self.try_voice(voice),
            "file" => self.open_file(),
            "backup" => self.back_up(),
            "audio_languages" | "subtitle_languages" => self.open_list(id),
            _ => {}
        }
        self.sure.borrow_mut().clear();
        self.refresh();
    }

    /// Whether speakers can be told apart now: the dub menu offers it only then.
    fn know_speakers(&self) {
        if let Some(app) = self.app.upgrade() {
            app.global::<Player>().set_can_tell_speakers(anuvox_studio::tells_speakers(&self.dirs, &self.config.borrow()));
        }
    }

    fn count_dub_sound(&self) {
        *self.dub_bytes.borrow_mut() = Some(cache::sound_bytes(&self.dirs.data.join("clips")));
    }

    /// Removes the sound of every dub but the open film's and what is being made.
    fn clear_dubs(&self) {
        self.clear_kept(vec![Kept::DubSound]);
    }

    fn forget_played(&self) {
        if let Some(app) = self.app.upgrade() {
            app.global::<Player>().invoke_forget_history();
        }
    }

    /// Counts what is kept, beside the window: the folders can be large.
    fn count_kept(&self) {
        let (dirs, app) = (self.dirs.clone(), self.app.clone());
        std::thread::spawn(move || {
            let kept: BTreeMap<Kept, Amount> = Kept::ALL.into_iter().filter_map(|k| Some((k, storage::amount(&dirs, k).ok()?))).collect();
            let all = storage::all_bytes(&dirs);
            later_on_page(&app, move |page| {
                page.dub_bytes.replace(kept.get(&Kept::DubSound).map(|a| a.bytes));
                page.kept.replace(kept);
                page.all_bytes.replace(Some(all));
                page.refresh();
            });
        });
    }

    /// A button of something that is kept: its folder, or away with it, asked twice.
    fn store_action(&self, kind: Kept, id: &str, n: usize) {
        let sure = std::mem::take(&mut *self.sure.borrow_mut()) == id;
        if n == 0 {
            let folder = kind.folder(&self.dirs);
            if let Err(e) = std::fs::create_dir_all(&folder).and_then(|()| open(&folder)) {
                self.say(&format!("{e}"));
            }
        } else if sure {
            self.clear_kept(vec![kind]);
        } else {
            *self.sure.borrow_mut() = id.into();
        }
        self.refresh();
    }

    /// Removes these kinds, beside the window, and says how much room that gave.
    fn clear_kept(&self, mut kinds: Vec<Kept>) {
        let s = state();
        // The words are what a dub is being made from at this moment.
        let making = s.making.as_ref().is_some_and(|m| m.problem.is_none());
        let kept_back = making && kinds.contains(&Kept::Words);
        if kept_back {
            kinds.retain(|k| *k != Kept::Words);
        }
        let (dirs, app, film) = (self.dirs.clone(), self.app.clone(), Open { key: s.key });
        std::thread::spawn(move || {
            let results: Vec<_> = kinds.iter().map(|k| storage::clear(&dirs, *k, &film)).collect();
            later_on_page(&app, move |page| {
                let freed: u64 = results.iter().flatten().sum();
                let wrong: Vec<String> = results.iter().filter_map(|r| r.as_ref().err()).map(|e| format!("{e:#}")).collect();
                let mut said = if results.is_empty() { String::new() } else { format!("Cleared: {}", settings::size(freed)) };
                if kept_back {
                    let why = "The words stay while something is being made from them. Stop that first";
                    said = if said.is_empty() { why.into() } else { format!("{said}. {why}") };
                }
                page.say(&if wrong.is_empty() { said } else { wrong.join(". ") });
                page.count_dub_sound();
                page.count_kept();
            });
        });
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

    /// Everything into one file, chosen in a dialog, written beside the window.
    fn back_up(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        let dialog = rfd::AsyncFileDialog::new().set_parent(&app.window().window_handle()).set_title("Back up Anuvox").set_file_name("anuvox-backup.tar");
        let me = self.clone();
        let opened = slint::spawn_local(async move {
            let Some(f) = dialog.save_file().await else { return };
            let (dirs, app, to) = (me.dirs.clone(), me.app.clone(), f.path().to_path_buf());
            me.say("Backing up…");
            std::thread::spawn(move || {
                // A file chosen in the dialog may be overwritten, as the dialog asked; the old one
                // is replaced only once the new one is whole.
                let fresh = to.with_extension("new.tar");
                std::fs::remove_file(&fresh).ok();
                let done = anuvox_core::backup::backup(&dirs, &fresh, anuvox_core::backup::Parts { dub_sound: true, models: false })
                    .and_then(|size| std::fs::rename(&fresh, &to).map(|()| size).map_err(Into::into));
                later_on_page(&app, move |page| match done {
                    Ok(size) => page.say(&format!("Everything is in {} ({}). Keys are not", to.display(), models::gigabytes(size))),
                    Err(e) => page.say(&format!("{e:#}")),
                });
            });
        });
        if let Err(e) = opened {
            tracing::error!("no file dialog: {e}");
        }
    }

    fn open_file(&self) {
        // The file may not exist yet; writing nothing new creates it with its head.
        if let Err(e) = Config::change(&self.dirs, &[(&["schema"], Some(i64::from(anuvox_core::config::SCHEMA).into()))]) {
            self.say(&format!("{e:#}")); // and open it all the same, to correct the mistake
        }
        if let Err(e) = open(&Config::path(&self.dirs)) {
            self.say(&format!("{e}"));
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
