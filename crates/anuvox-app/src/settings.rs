//! The settings as the window offers them: plain words for what stands in the settings file,
//! and what a click changes there. Only settings that do something are listed.

use crate::{
    keys::{self, Keys},
    view,
};
use anuvox_core::{
    config::{Config, Corner, Dirs, DubConfig, Enhance, Level, MiniSize, PictureFormat, PlayerConfig, Provider, Quality, THIS_COMPUTER, Wheel},
    lang::TARGETS,
    models::{self, Entry, Role},
    storage::{Amount, Kept},
};
use std::{collections::BTreeMap, path::PathBuf};
use toml_edit::Value;

pub const SECTIONS: [&str; 11] = ["Playback", "Picture", "Sound", "Subtitles", "Dubbing", "Assistant", "Shortcuts", "Privacy", "Models", "Advanced", "Storage"];
pub const ASSISTANT: usize = 5;
pub const MODELS: usize = 8;
pub const STORAGE: usize = 10;

/// The places in the settings file that belong to each section: what "Reset this section" sets
/// back. A group named alone is all of it.
const OWN: [&[&[&str]]; 11] = [
    &[
        &["player", "resume"],
        &["player", "continue_folder"],
        &["player", "one_window"],
        &["player", "remember_speed"],
        &["player", "wheel"],
        &["player", "online_quality"],
        &["player", "progress_line"],
        &["player", "pause_in_settings"],
        &["player", "time_left"],
        &["player", "skip"],
        &["player", "hide_after"],
        &["player", "start_fullscreen"],
        &["player", "on_top"],
        &["player", "mini_size"],
        &["player", "mini_corner"],
    ],
    &[
        &["player", "hardware_decoding"],
        &["player", "enhance"],
        &["player", "screenshots"],
        &["player", "brightness"],
        &["player", "contrast"],
        &["player", "saturation"],
        &["player", "gamma"],
        &["player", "fill"],
        &["player", "deinterlace"],
        &["player", "screenshot_format"],
    ],
    &[&["player", "audio_languages"], &["player", "bass"], &["player", "treble"], &["player", "even_loudness"]],
    &[
        &["player", "subtitle_languages"],
        &["player", "subtitle_size"],
        &["player", "subtitle_position"],
        &["player", "subtitle_box"],
        &["player", "subtitle_color"],
        &["player", "subtitle_font"],
        &["player", "subtitle_outline"],
        &["player", "subtitle_bold"],
        &["player", "subtitle_own_look"],
    ],
    &[
        &["player", "dub_language"],
        &["dub"],
        &["voices"],
        &["translation", "provider"],
        &["translation", "provider_model"],
        &["translation", "price_in"],
        &["translation", "price_out"],
        &["translation", "spend_cap"],
    ],
    &[&["assistant", "backend"], &["assistant", "model"], &["assistant", "level"], &["assistant", "allowed_dirs"], &["assistant", "guard_transcript"]],
    &[&["shortcuts"]],
    &[&["player", "remember"], &["privacy"]],
    &[&["asr"]],
    &[&["player", "mpv"], &["online"]],
    &[],
];

/// What stands in the settings of a section otherwise than at first.
pub fn changed(c: &Config, section: usize) -> Vec<Vec<String>> {
    let as_json = |c: &Config| serde_json::to_value(c).unwrap_or_default();
    let (now, usual) = (as_json(c), as_json(&Config::default()));
    let at = |v: &serde_json::Value, place: &[&str]| place.iter().fold(v.clone(), |v, k| v.get(k).cloned().unwrap_or_default());
    OWN[section].iter().filter(|p| at(&now, p) != at(&usual, p)).map(|p| p.iter().map(|k| k.to_string()).collect()).collect()
}

/// Bytes for people, also few of them.
pub fn size(bytes: u64) -> String {
    match bytes {
        0 => "nothing".into(),
        b if b < 1_000_000 => "Less than 1 MB".into(),
        b => models::gigabytes(b),
    }
}

fn many(n: usize, one: &str, more: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {more}") }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Switch(bool),
    /// One of several.
    Pick(Vec<String>, usize),
    /// The same, drawn large, with a second line each.
    Cards(Vec<(String, String)>, usize),
    /// Less, the value, more.
    Step(String),
    Level(f32),
    /// Keys by mpv's name.
    Keys(Vec<String>),
    Text(String),
    /// Languages in order of preference.
    Languages(Vec<String>),
    Button(String),
    /// Claude profiles or providers with what is known of them, which one is used, and how many
    /// of the first ones cannot be taken away.
    Profiles(Vec<(String, String)>, usize, usize),
    /// Buttons side by side; a press is a pick of one.
    Actions(Vec<String>),
    /// One of several, and a button to hear it.
    Voice(Vec<String>, Option<usize>),
    /// Nothing to change, only to know.
    Fact,
    /// A key for a service: entered, never shown again but by its end. It goes to the keyring.
    Secret(String),
    /// Folders, each one removable, and a way to add one.
    Folders(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub id: String,
    pub section: usize,
    pub name: String,
    pub note: String,
    pub kind: Kind,
}

/// What the user did with a setting.
#[derive(Clone, Debug)]
pub enum Input {
    On(bool),
    Pick(usize),
    /// One step down or up; 0 is back to normal.
    Step(i32),
    Level(f32),
    Text(String),
    Languages(Vec<String>),
}

/// A place in the settings file and its new value; `None` removes it, for the normal value.
pub type Edit = (Vec<String>, Option<Value>);

#[derive(Default)]
pub struct About {
    pub file: PathBuf,
    pub pictures: PathBuf,
    pub versions: String,
    /// Login by the name of the profile, as far as it has been asked for.
    pub accounts: BTreeMap<String, String>,
    /// What dubbing needs and does not find.
    pub missing: Vec<String>,
    /// Bytes of sound kept for dubs, where it was counted.
    pub dub_bytes: Option<u64>,
    /// What tells speakers apart is there.
    pub speakers: bool,
    /// The end of each provider's key as the keyring has it, or what is known of it.
    pub keys: BTreeMap<String, String>,
    /// The models that can be downloaded, with what is known of each, where it was looked.
    pub models: Vec<(Entry, Held)>,
    /// The language models in the models folder, for the model on this computer.
    pub local_models: Vec<String>,
    /// The models folder and the free room on its disk.
    pub models_folder: PathBuf,
    pub free: Option<u64>,
    /// The first click of a removal, waiting for the second: "model:ID".
    pub sure: String,
    /// What paid translating has cost in this run of Anuvox, in words.
    pub spent: String,
    /// What is kept on this computer, as far as it was counted, and all of it together.
    pub kept: BTreeMap<Kept, Amount>,
    pub all_bytes: Option<u64>,
    pub dirs: Option<Dirs>,
    /// The settings from before the last reset are there.
    pub undo: bool,
}

/// Where a model stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    Missing,
    /// Begun, so much still to download.
    Partly(u64),
    /// Coming: bytes so far and in all.
    Coming(u64, u64),
    There,
}

/// What a model's buttons do, in their order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelAction {
    Download,
    Stop,
    Use,
    Remove,
}

/// The setting a model of this role fills, and whether it names this model.
pub fn model_in_use(c: &Config, e: &Entry) -> bool {
    let file = std::path::Path::new(e.main_file());
    match e.role {
        Role::Recognition => c.asr.model == file,
        Role::Voice => c.omnivoice.model == file,
        Role::Speakers => c.speakers.model == file,
        Role::Translation => c.translation.provider == THIS_COMPUTER && std::path::Path::new(&c.translation.provider_model) == file,
    }
}

/// The buttons of a model, with their words.
pub fn model_actions(c: &Config, e: &Entry, held: &Held, sure: bool) -> Vec<(ModelAction, String)> {
    let remove = (ModelAction::Remove, if sure { "Really remove?".to_string() } else { "Remove".to_string() });
    let choosable = matches!(e.role, Role::Recognition | Role::Translation);
    match held {
        Held::Missing => vec![(ModelAction::Download, format!("Download {}", models::gigabytes(e.size())))],
        Held::Partly(left) => vec![(ModelAction::Download, format!("Go on, {} left", models::gigabytes(*left))), remove],
        Held::Coming(..) => vec![(ModelAction::Stop, "Stop".into())],
        Held::There if choosable && !model_in_use(c, e) => vec![(ModelAction::Use, "Use".into()), remove],
        Held::There => vec![remove],
    }
}

/// The name a model file is shown by: its title in the catalogue, else the file's name.
pub fn model_title(file: &str) -> String {
    models::catalogue()
        .into_iter()
        .find(|e| e.main_file() == file)
        .map(|e| e.title)
        .unwrap_or_else(|| std::path::Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
}

/// The services in the lists of who translates and who answers: Claude Code, then the model on
/// this computer, then the user's providers. Neither of the first two can be taken away.
pub const FIXED: usize = 2;

/// The service at a place in those lists; `None` is Claude Code.
pub fn service_at(c: &Config, n: usize) -> Option<Provider> {
    n.checked_sub(1).and_then(|i| c.services().into_iter().nth(i))
}

fn place_of(c: &Config, name: &str) -> usize {
    c.services().iter().position(|p| p.name == name).map_or(0, |i| i + 1)
}

/// How OmniVoice is told what kind of voice to make up.
const VOICES: [(&str, &str); 4] = [
    ("female, young adult, moderate pitch", "Young woman"),
    ("female, middle-aged, moderate pitch", "Woman"),
    ("male, young adult, moderate pitch", "Young man"),
    ("male, middle-aged, low pitch", "Man"),
];

const WHEEL: [(Wheel, &str, &str); 3] = [(Wheel::Volume, "volume", "Volume"), (Wheel::Seek, "seek", "Jump"), (Wheel::Nothing, "nothing", "Nothing")];

const FORMATS: [(PictureFormat, &str, &str); 3] = [(PictureFormat::Png, "png", "PNG"), (PictureFormat::Jpg, "jpg", "JPEG"), (PictureFormat::Webp, "webp", "WebP")];

const COLORS: [(&str, &str); 5] = [("#FFFFFF", "White"), ("#FFE45C", "Yellow"), ("#C8C8C8", "Grey"), ("#9BE8FF", "Light blue"), ("#B8F5A0", "Light green")];

const FONTS: [(&str, &str); 3] = [("sans-serif", "Plain"), ("serif", "Serif"), ("monospace", "Even width")];

/// The numbers for the picture and the sound, with their names, words and range.
const TUNING: [(&str, &str, &str, usize); 6] = [
    ("brightness", "Brightness", "For films that are too dark or too bright", 1),
    ("contrast", "Contrast", "The distance between dark and bright", 1),
    ("saturation", "Colour", "Down to black and white", 1),
    ("gamma", "Shadows", "Brighter shows more in dark scenes, and leaves the bright parts", 1),
    ("bass", "Bass", "Of the film's own sound, not of the dub", 2),
    ("treble", "Treble", "Of the film's own sound, not of the dub", 2),
];

pub fn tuning(p: &PlayerConfig, id: &str) -> f64 {
    match id {
        "brightness" => p.brightness,
        "contrast" => p.contrast,
        "saturation" => p.saturation,
        "gamma" => p.gamma,
        "bass" => p.bass,
        _ => p.treble,
    }
}

/// "+10", "0", "-5".
pub fn signed(x: f64) -> String {
    if x == 0.0 { "0".into() } else { format!("{x:+.0}") }
}

/// The levels of enhancing, with the word for the settings file.
pub const ENHANCE: [(Enhance, &str, &str); 3] = [(Enhance::Off, "off", "Off"), (Enhance::Light, "light", "Light"), (Enhance::Strong, "strong", "Strong")];

const MINI_SIZES: [(MiniSize, &str, &str); 3] = [(MiniSize::Small, "small", "Small"), (MiniSize::Medium, "medium", "Medium"), (MiniSize::Large, "large", "Large")];

const CORNERS: [(Corner, &str, &str); 4] = [
    (Corner::TopLeft, "top-left", "Top left"),
    (Corner::TopRight, "top-right", "Top right"),
    (Corner::BottomLeft, "bottom-left", "Bottom left"),
    (Corner::BottomRight, "bottom-right", "Bottom right"),
];

const QUALITY: [(Quality, &str, &str); 5] =
    [(Quality::Best, "best", "Best"), (Quality::P1080, "1080", "1080p"), (Quality::P720, "720", "720p"), (Quality::P480, "480", "480p"), (Quality::Sound, "sound", "Sound only")];

pub fn all(c: &Config, keys: &Keys, about: &About) -> Vec<Setting> {
    let (p, d) = (&c.player, &c.dub);
    let mut list: Vec<Setting> = Vec::new();
    let mut section = 0;
    let mut add = |section: usize, id: &str, name: &str, note: String, kind| list.push(Setting { id: id.into(), section, name: name.into(), note, kind });

    add(section, "resume", "Continue where you stopped", "Films go on at the place you left them".into(), Kind::Switch(p.resume));
    add(section, "continue_folder", "Go on with the next episode", "When a film ends, the next file of its folder starts by itself".into(), Kind::Switch(p.continue_folder));
    add(
        section,
        "one_window",
        "Films opened elsewhere play here",
        "From the file manager or a link, while Anuvox is open. Otherwise each opens a window of its own".into(),
        Kind::Switch(p.one_window),
    );
    add(section, "remember_speed", "Every film keeps its own speed", "Otherwise the speed stays as it is when the next film starts".into(), Kind::Switch(p.remember_speed));
    let wheel = WHEEL.iter().position(|w| w.0 == p.wheel).unwrap_or(0);
    add(section, "wheel", "Mouse wheel over the film", "Volume, or five seconds back and forward".into(), Kind::Pick(WHEEL.map(|w| w.2.to_string()).into(), wheel));

    let quality = QUALITY.iter().position(|q| q.0 == p.online_quality).unwrap_or(0);
    add(
        section,
        "online_quality",
        "Videos from the internet",
        "At most this sharp, from the next one on. Less spares a slow connection".into(),
        Kind::Pick(QUALITY.map(|q| q.2.to_string()).into(), quality),
    );
    add(
        section,
        "progress_line",
        "Line at the top of the film",
        "Shows how much is played and how much is left while the buttons are hidden".into(),
        Kind::Switch(p.progress_line),
    );
    add(section, "pause_in_settings", "Pause while the settings are open", "Otherwise the film plays on behind them".into(), Kind::Switch(p.pause_in_settings));
    add(section, "skip", "Jump of the arrow keys", "Left and right, and the wheel where it jumps".into(), Kind::Step(format!("{:.0} s", p.skip)));
    add(section, "hide_after", "Hide the buttons after", "When the mouse rests over a film".into(), Kind::Step(format!("{:.0} s", p.hide_after)));
    add(section, "start_fullscreen", "Open films in full screen", "Otherwise they open in the window".into(), Kind::Switch(p.start_fullscreen));
    add(section, "on_top", "Keep the window on top", "Over all other windows, also while you work in them. The pin over the film does the same".into(), Kind::Switch(p.on_top));
    let at = MINI_SIZES.iter().position(|s| s.0 == p.mini_size).unwrap_or(0);
    let note = "Only the picture, in a corner and always on top. In the film's menu, or by its key";
    add(section, "mini_size", "Small player", note.into(), Kind::Pick(MINI_SIZES.map(|s| s.2.to_string()).into(), at));
    let at = CORNERS.iter().position(|s| s.0 == p.mini_corner).unwrap_or(0);
    add(section, "mini_corner", "Its corner of the screen", "It can be dragged elsewhere".into(), Kind::Pick(CORNERS.map(|s| s.2.to_string()).into(), at));

    section += 1;
    add(
        section,
        "hardware_decoding",
        "Let the graphics chip decode",
        "Saves power. Switch it off when a film shows blocks or wrong colours".into(),
        Kind::Switch(p.hardware_decoding),
    );
    let at = ENHANCE.iter().position(|e| e.0 == p.enhance).unwrap_or(0);
    let note = "Small and old films look sharper and cleaner. Uses more power. Also over the film, where it can be compared";
    add(section, "enhance", "Enhance the picture", note.into(), Kind::Pick(ENHANCE.map(|e| e.2.to_string()).into(), at));
    add(section, "screenshots", "Folder for saved pictures", about.pictures.display().to_string(), Kind::Button("Change".into()));
    let at = FORMATS.iter().position(|f| f.0 == p.screenshot_format).unwrap_or(0);
    let note = "PNG keeps every detail, JPEG and WebP are smaller";
    add(section, "screenshot_format", "Saved pictures are", note.into(), Kind::Pick(FORMATS.map(|f| f.2.to_string()).into(), at));
    for (id, name, note, _) in TUNING.iter().filter(|t| t.3 == section) {
        add(section, id, name, note.to_string(), Kind::Step(signed(tuning(p, id))));
    }
    add(section, "fill", "Fill the window", "No black bars; the edges of the picture are cut off instead".into(), Kind::Switch(p.fill));
    add(section, "deinterlace", "Smooth old recordings", "For fine lines at moving edges, as television and tapes have them".into(), Kind::Switch(p.deinterlace));

    section += 1;
    add(
        section,
        "audio_languages",
        "Languages you want to hear",
        "For films with several sound tracks. The first one found is taken".into(),
        Kind::Languages(p.audio_languages.clone()),
    );
    for (id, name, note, _) in TUNING.iter().filter(|t| t.3 == section) {
        add(section, id, name, note.to_string(), Kind::Step(format!("{} dB", signed(tuning(p, id)))));
    }
    let note = "Whispers louder, explosions calmer: for late evenings and small speakers";
    add(section, "even_loudness", "Even loudness", note.into(), Kind::Switch(p.even_loudness));

    section += 1;
    add(
        section,
        "subtitle_languages",
        "Languages you want to read",
        "For films with several subtitles. The first one found is taken".into(),
        Kind::Languages(p.subtitle_languages.clone()),
    );
    add(section, "subtitle_size", "Size", "Of subtitles that bring no look of their own".into(), Kind::Step(format!("{:.0} %", p.subtitle_size * 100.0)));
    let place = if p.subtitle_position >= 100.0 { "At the bottom".into() } else { format!("{:.0} % higher", 100.0 - p.subtitle_position) };
    add(section, "subtitle_position", "Height", "Higher leaves room for controls, or for a picture that ends early".into(), Kind::Step(place));
    add(section, "subtitle_box", "Dark box behind the words", "Easier to read over bright films".into(), Kind::Switch(p.subtitle_box));
    let at = COLORS.iter().position(|x| x.0.eq_ignore_ascii_case(&p.subtitle_color)).unwrap_or(COLORS.len());
    add(section, "subtitle_color", "Colour", "Of the letters".into(), Kind::Pick(COLORS.map(|x| x.1.to_string()).into(), at));
    let at = FONTS.iter().position(|x| x.0 == p.subtitle_font).unwrap_or(FONTS.len());
    add(section, "subtitle_font", "Letters", "Bengali and Hindi take the fitting font by themselves".into(), Kind::Pick(FONTS.map(|x| x.1.to_string()).into(), at));
    add(section, "subtitle_outline", "Dark edge", "Around the letters".into(), Kind::Step(format!("{:.0} %", p.subtitle_outline * 100.0)));
    add(section, "subtitle_bold", "Bold letters", "Thicker, for reading from afar".into(), Kind::Switch(p.subtitle_bold));
    let note = "Also for subtitles that bring a look of their own. Signs and songs may lose their place";
    add(section, "subtitle_own_look", "This look for all subtitles", note.into(), Kind::Switch(p.subtitle_own_look));

    section += 1;
    let voice = |code: &str| c.voices.get(code).map(|v| voice(&v.voice)).unwrap_or_default();
    let cards = TARGETS.iter().rev().map(|l| (view::own_name(l.code), voice(l.code))).collect();
    let at = TARGETS.iter().rev().position(|l| l.code == p.dub_language).unwrap_or(usize::MAX);
    add(section, "dub_language", "Your language", "A film that has a dub in it starts with that one. Click again for: the newest dub".into(), Kind::Cards(cards, at));
    add(section, "duck_level", "Original under the voice", "How loud the film stays while a dubbed line is spoken".into(), Kind::Level(d.duck_level));
    add(section, "mixed_level", "Original under the voice, mixed", "The same for \"dub with the original\", where the actors stay audible".into(), Kind::Level(d.mixed_level));
    add(section, "wait", "Let the film wait for the voice", "When the next words are not dubbed yet. Otherwise the original is heard there".into(), Kind::Switch(d.wait));
    add(
        section,
        "subtitles",
        "Read the film's own subtitles",
        "A new dub takes its words from them when they fit the film, instead of listening. Faster, and nothing is misheard".into(),
        Kind::Switch(d.subtitles),
    );
    let note = if about.speakers {
        "Men, women and children, each with a voice of their own, kept for the whole film. For dubs made from now on"
    } else {
        "Needs the program anuvox-speakers and its model, which are not there. Until then one voice speaks everybody"
    };
    add(section, "speakers", "A voice for each speaker", note.into(), Kind::Switch(d.speakers));
    for l in TARGETS.iter().rev() {
        let Some(v) = c.voices.get(l.code) else { continue };
        let (options, at, note) = if v.engine == "omnivoice" {
            (VOICES.map(|v| v.1.to_string()).into(), VOICES.iter().position(|k| k.0 == v.voice), "For dubs made from now on")
        } else {
            (vec![], None, "Chosen in the settings file")
        };
        add(section, &format!("voice:{}", l.code), &format!("Voice for {}", l.name), note.into(), Kind::Voice(options, at));
    }
    // Who translates (FR-AI-006): Claude Code on a Claude plan, or a service added under
    // Assistant, paid by its account.
    let t = &c.translation;
    let key_of = |name: &str| about.keys.get(name).cloned().unwrap_or_else(|| "One moment".into());
    let mut with = vec![
        ("Claude Code".to_string(), "A Claude plan pays: the profile chosen below".to_string()),
        (THIS_COMPUTER.to_string(), "No account, no internet, nothing leaves this computer · slower · the model chosen below".to_string()),
    ];
    with.extend(c.providers.iter().map(|p| {
        let key = if p.key { format!("key {}", key_of(&p.name)) } else { "needs no key".into() };
        (p.name.clone(), format!("{} · its account pays · {key}", p.base_url))
    }));
    let at = place_of(c, &t.provider);
    let note = "Claude Code, a model on this computer, or a service reached with a key, also the assistant's. Another one makes another version of a dub";
    add(section, "translate_with", "Who translates", note.into(), Kind::Profiles(with, at, FIXED));
    if t.provider == THIS_COMPUTER {
        local_model_row(&mut add, section, "translation_local", "Model for translating", &t.provider_model, about);
    } else if let Some(p) = c.providers.iter().find(|p| p.name == t.provider) {
        let note = if t.provider_model.trim().is_empty() {
            "Choose one: the name the service gives it, then Enter. Until then nothing is translated"
        } else {
            "The name the service gives it, then Enter. Another one makes another version of a dub"
        };
        add(section, "translation_model", &format!("Model of {} for translating", p.name), note.into(), Kind::Text(t.provider_model.clone()));
        if p.key {
            let note = format!("Its account pays for what it translates. Kept in the system's keyring, never in the settings file. Now: {}", key_of(&p.name));
            add(section, "translation_key", &format!("Key for {}", p.name), note, Kind::Secret(key_of(&p.name)));
        }
        // What it costs (FR-ENG-005): prices as the service lists them, none assumed.
        let price = if t.price_in > 0.0 || t.price_out > 0.0 { format!("{} / {}", t.price_in, t.price_out) } else { String::new() };
        let note = "Dollars per million tokens read / written, as the service lists them for this model, then Enter. For an estimate of what dubs cost";
        add(section, "translation_price", "Price of the model", note.into(), Kind::Text(price));
        let cap = if t.spend_cap > 0.0 { format!("{}", t.spend_cap) } else { String::new() };
        let note = "Dollars in one run of Anuvox, then Enter. When it is reached the dub waits, until it is raised. Empty: no limit";
        add(section, "spend_cap", "Spend at most", note.into(), Kind::Text(cap));
        add(section, "spent", "Spent in this run of Anuvox", about.spent.clone(), Kind::Fact);
    } else {
        let account = |name: &str| about.accounts.get(name).cloned().unwrap_or_default();
        let usual = ("Claude Code as it is installed".to_string(), account(""));
        let profiles = std::iter::once(usual).chain(c.claude_profiles.iter().map(|p| (p.name.clone(), account(&p.name)))).collect();
        let used = c.claude_profiles.iter().position(|p| p.name == t.profile).map_or(0, |i| i + 1);
        add(section, "profile", "Claude profile", "Whose plan translates. A change counts from the next lines on".into(), Kind::Profiles(profiles, used, 1));
    }
    let found = if about.missing.is_empty() { "Everything is there".into() } else { about.missing.join("\n") };
    add(section, "needs", "Programs that dubbing needs", found, Kind::Fact);
    let used = about.dub_bytes.map(|b| format!("{:.1} GB in use. ", b as f64 / 1e9)).unwrap_or_default();
    let note = format!("{used}The dubs heard longest ago give theirs up first. Their words stay, so making them again needs no translating");
    add(section, "limit_gb", "Sound kept for dubs, at most", note, Kind::Step(format!("{} GB", d.limit_gb)));
    add(
        section,
        "clear_dubs",
        "Remove the sound of all dubs",
        "Except the open film's and what was heard or made in the last ten minutes. Their words stay".into(),
        Kind::Button("Remove".into()),
    );
    add(
        section,
        "offset_ms",
        "Dub later or earlier",
        "Normally not needed. It moves every dubbed line against the film".into(),
        Kind::Step(view::delay(f64::from(d.offset_ms) / 1000.0)),
    );

    section += 1;
    let a = &c.assistant;
    let key_of = |name: &str| about.keys.get(name).cloned().unwrap_or_else(|| "One moment".into());
    let mut who = vec![
        ("Claude Code".to_string(), "Your Claude login, with its own tools".to_string()),
        (THIS_COMPUTER.to_string(), "No account, no internet · slower, and a small model knows less".to_string()),
    ];
    who.extend(c.providers.iter().map(|p| (p.name.clone(), if p.key { format!("{} · key {}", p.base_url, key_of(&p.name)) } else { format!("{} · needs no key", p.base_url) })));
    let at = place_of(c, &a.backend);
    add(
        section,
        "assistant_with",
        "Who answers",
        "Claude Code, a model on this computer, or a service reached with a key. The panel can change it too".into(),
        Kind::Profiles(who, at, FIXED),
    );
    if a.backend == THIS_COMPUTER {
        local_model_row(&mut add, section, "assistant_local", "Model", &a.model, about);
    } else if let Some(p) = c.providers.iter().find(|p| p.name == a.backend) {
        add(section, "assistant_address", &format!("Address of {}", p.name), "Where its OpenAI-like or Anthropic interface is".into(), Kind::Text(p.base_url.clone()));
        if p.key {
            let note = format!("Kept in the system's keyring, never in the settings file. Now: {}", key_of(&p.name));
            add(section, "assistant_key", &format!("Key for {}", p.name), note, Kind::Secret(key_of(&p.name)));
        }
    }
    let model_note = if a.backend.is_empty() {
        "Empty: Claude Code's own choice, for example sonnet or haiku. Then Enter"
    } else {
        "The name the service gives it, then Enter; the panel lists them"
    };
    if a.backend != THIS_COMPUTER {
        add(section, "assistant_model", "Model", model_note.into(), Kind::Text(a.model.clone()));
    }
    if a.backend.is_empty() && !c.claude_profiles.is_empty() {
        let names: Vec<String> = std::iter::once("As for translating".to_string()).chain(c.claude_profiles.iter().map(|p| p.name.clone())).collect();
        let at = c.claude_profiles.iter().position(|p| p.name == a.profile).map_or(0, |i| i + 1);
        add(section, "assistant_profile", "Claude profile for questions", "Whose plan answers".into(), Kind::Pick(names, at));
    }
    let level = usize::from(a.level == Level::ReadOnly);
    let level_note = "What Claude Code may do without asking. Trusted is chosen in the panel, for one run of Anuvox only";
    add(section, "assistant_level", "Claude Code may", level_note.into(), Kind::Pick(vec!["Ask first".into(), "Only read".into()], level));
    let folders = a.allowed_dirs.iter().map(|d| d.display().to_string()).collect();
    let folders_note = "Besides the film's transcript, these folders may be read. Nothing else, unless you allow it when asked";
    add(section, "assistant_folders", "Folders the assistant may read", folders_note.into(), Kind::Folders(folders));
    let guard = "While words from a film are in the conversation, writing files, running commands and the internet always ask you first. \
        Switched off, a sentence spoken in a film could steer the assistant without your yes";
    add(section, "guard_transcript", "Words from a film always ask", guard.into(), Kind::Switch(a.guard_transcript));

    section += 1;
    for (n, line) in keys.lines().into_iter().enumerate() {
        add(section, &format!("key:{n}"), &line.name, String::new(), Kind::Keys(line.keys));
    }
    add(section, "usual_keys", "Back to the usual keys", "Forgets every change made to the keys".into(), Kind::Button("Reset".into()));

    section += 1;
    add(section, "remember", "Remember what you played", "Places, chosen tracks and the films on the start screen. Kept only on this computer".into(), Kind::Switch(p.remember));
    add(section, "forget", "Forget everything played", "Places, chosen tracks, the queue and the pictures on the start screen. Dubs stay".into(), Kind::Button("Forget".into()));
    let local = "Only engines on this computer: no Claude Code, and no provider whose address is elsewhere, for translating or for questions. \
        Nothing a film says and nothing you ask leaves it. A dub or a question that would need one waits until you choose one on this computer";
    add(section, "local_only", "Only on this computer", local.into(), Kind::Switch(c.privacy.local_only));
    let translator = match c.service(&c.translation.provider) {
        _ if c.translation.provider.is_empty() => "Claude".to_string(),
        Some(p) if p.name == THIS_COMPUTER => String::new(),
        Some(p) => format!("{} ({})", p.name, p.base_url),
        None => c.translation.provider.clone(),
    };
    let words = if translator.is_empty() {
        "Films, sound and pictures never do, nor the words of a dub: the model on this computer translates them.".to_string()
    } else {
        format!("Films, sound and pictures never do. Only when a film is dubbed, the spoken words go to {translator} as text, to be translated.")
    };
    let cloud = format!(
        "{words} A question to the assistant goes to the backend chosen for it, with the film's title, the place it is at and the words said in it so far; \
        Claude Code also keeps a copy of each conversation in the profile's folder, which forgetting it here does not remove. \
        Films from the internet are fetched from their site by yt-dlp, and with \"Keep yt-dlp current\" yt-dlp itself from its makers. \
        Models are downloaded only when you ask, from where Models names them"
    );
    add(section, "leaves", "What leaves this computer", cloud, Kind::Fact);

    section += 1;
    let free = about.free.map(|f| format!(" · {} free on its disk", models::gigabytes(f))).unwrap_or_default();
    add(section, "models_folder", "Where models are kept", format!("{}{free}", about.models_folder.display()), Kind::Button("Open".into()));
    for (e, held) in &about.models {
        let role = match e.role {
            Role::Recognition => "Hears what is said",
            Role::Voice => "Speaks the dub",
            Role::Speakers => "Tells speakers apart",
            Role::Translation => "Translates on this computer",
        };
        let state = match held {
            Held::There if model_in_use(c, e) => "Downloaded, in use".to_string(),
            Held::There => "Downloaded".to_string(),
            Held::Missing if model_in_use(c, e) => "Not downloaded, and the settings use it".to_string(),
            Held::Missing => "Not downloaded".to_string(),
            Held::Partly(left) => format!("Partly downloaded, {} left", models::gigabytes(*left)),
            Held::Coming(done, total) => format!("Downloading: {} of {}", models::gigabytes(*done), models::gigabytes(*total)),
        };
        let note = format!("{role}. {} {} · {}. {state}", e.about, models::gigabytes(e.size()), e.license);
        let id = format!("model:{}", e.id);
        let actions = model_actions(c, e, held, about.sure == id).into_iter().map(|a| a.1).collect();
        add(section, &id, &e.title, note, Kind::Actions(actions));
    }

    section += 1;
    let options = p.mpv.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
    add(section, "mpv", "Options for mpv", "Anything mpv can do, as name=value with ; between. Used from the next start".into(), Kind::Text(options));
    let ytdlp = "Fetches yt-dlp from its makers (their releases on GitHub, as the settings file names them), checked against the checksums they publish, and lets it update itself once a day. Sites change every few weeks, and an old yt-dlp stops working with them";
    add(section, "keep_current", "Keep yt-dlp current", ytdlp.into(), Kind::Switch(c.online.keep_current));
    add(section, "file", "Settings file", about.file.display().to_string(), Kind::Button("Open".into()));
    let backup = "Settings, history, transcripts, translations, dubs and their sound, in one file. On another computer, with Anuvox closed: anuvox restore FILE. \
        Keys stay in the system's keyring and are not in it; models can be downloaded again";
    add(section, "backup", "Back up everything", backup.into(), Kind::Button("Back up".into()));
    add(section, "about", "Anuvox", about.versions.clone(), Kind::Fact);

    section += 1;
    let used = about.all_bytes.map_or("One moment".into(), |b| format!("{} in all, with the models. Films are never copied or changed", size(b)));
    add(section, "store", "Room Anuvox uses", used, Kind::Fact);
    for kind in Kept::ALL {
        let (name, note) = match kind {
            Kept::DubSound => (
                "Sound of dubs",
                "A dub is played beside the film and is never in the film's file; \"Save a copy with this dub\" in the film's menu puts it into one. \
                 Cleared, the words stay, and making the sound again costs no translating. The open film's dub stays",
            ),
            Kept::Subtitles => ("Subtitles made by Anuvox", "They are in the film's subtitle menu. Cleared, they have to be made again; copies saved beside a film stay"),
            Kept::Words => (
                "Words heard and translated",
                "What dubs and subtitles are made from. Whole dubs stay as they are. Anything new has to be heard and translated again, which your plan or account pays for",
            ),
            Kept::Cache => ("Cache", "Pictures of the start screen, sound and subtitles fetched for films from the internet. All of it comes back by itself"),
            Kept::Conversations => ("Questions and answers", "What was said with the assistant about films. The open film's stays; its own panel can forget it"),
        };
        let amount = about.kept.get(&kind).copied();
        let there = match (amount, kind) {
            (None, _) => "Counting".to_string(),
            (Some(a), _) if a == Amount::default() => "Nothing".into(),
            (Some(a), Kept::DubSound) => format!("{}, {}", size(a.bytes), many(a.count, "dub", "dubs")),
            (Some(a), Kept::Words) => format!("{}, {}", size(a.bytes), many(a.count, "film", "films")),
            (Some(a), Kept::Conversations) => format!("{}, {}", size(a.bytes), many(a.count, "film", "films")),
            (Some(a), _) => format!("{}, {}", size(a.bytes), many(a.count, "file", "files")),
        };
        let place = about.dirs.as_ref().map(|d| format!("\n{}", kind.folder(d).display())).unwrap_or_default();
        let id = format!("store:{}", kind.name());
        let clear = if about.sure == id { "Really clear?" } else { "Clear" };
        add(section, &id, name, format!("{there}. {note}{place}"), Kind::Actions(vec!["Open".into(), clear.into()]));
    }
    add(section, "forget_here", "History", "Places in films, the queue and the start screen's films, also under Privacy".into(), Kind::Button("Clear".into()));
    add(section, "store_all", "Clear all of this at once", "Everything above. Settings, keys and models stay, and so do your films".into(), Kind::Button("Clear all".into()));
    let note = "Every section back to how it was at first, the shortcuts and \"Only on this computer\" too; Claude Code translates and answers again. Your Claude profiles, providers and their keys stay. The old settings are kept until the next reset";
    add(section, "reset_all", "Reset all settings", note.into(), Kind::Button("Reset all".into()));
    if about.undo {
        add(section, "reset_undo", "Bring back the settings from before", "As they were before the last reset of all settings".into(), Kind::Button("Bring back".into()));
    }

    // Under everything else of its section, and only where there is something to reset. The keys
    // have a button of their own, and which model is used is chosen among the models.
    for (n, name) in SECTIONS.iter().enumerate().filter(|(n, s)| **s != "Shortcuts" && *n != MODELS) {
        if !changed(c, n).is_empty() {
            let row = Setting {
                id: format!("reset:{n}"),
                section: n,
                name: "Reset this section".into(),
                note: format!("Everything under {name} back to how it was at first"),
                kind: Kind::Button("Reset".into()),
            };
            let at = list.iter().rposition(|s| s.section == n).map_or(list.len(), |i| i + 1);
            list.insert(at, row);
        }
    }
    list
}

/// The model on this computer: one of the language models in the models folder.
fn local_model_row(add: &mut impl FnMut(usize, &str, &str, String, Kind), section: usize, id: &str, name: &str, now: &str, about: &About) {
    if about.local_models.is_empty() {
        let note = "No model on this computer yet: Models has some to download, from 3 GB. It needs llama.cpp's server too (the package llama.cpp-tools)";
        add(section, id, name, note.into(), Kind::Button("Models".into()));
        return;
    }
    let names = about.local_models.iter().map(|f| model_title(f)).collect();
    let at = about.local_models.iter().position(|f| f == now);
    let note =
        if at.is_some() { "From the models folder. Another one makes another version of a dub" } else { "Choose one from the models folder; until then nothing is done with it" };
    add(section, id, name, note.into(), Kind::Pick(names, at.unwrap_or(usize::MAX)));
}

/// "female, young adult, moderate pitch" in the words of the window.
fn voice(description: &str) -> String {
    let has = |w: &str| description.split(", ").any(|p| p == w);
    let who = match (has("female"), has("male")) {
        (true, _) => "woman",
        (_, true) => "man",
        _ => return description.into(),
    };
    let age = if has("young adult") {
        "Young "
    } else if has("elderly") {
        "Old "
    } else {
        ""
    };
    let mut text = format!("{age}{who}");
    text[..1].make_ascii_uppercase();
    text
}

/// The settings that fit all words of a search.
pub fn find(all: Vec<Setting>, words: &str) -> Vec<Setting> {
    let words = words.to_lowercase();
    let fits = |s: &Setting| {
        let keys = if let Kind::Keys(k) = &s.kind { k.iter().map(|k| keys::shown(k)).collect::<Vec<_>>().join(" ") } else { String::new() };
        let text = format!("{} {} {} {keys}", SECTIONS[s.section], s.name, s.note).to_lowercase();
        words.split_whitespace().all(|w| text.contains(w))
    };
    all.into_iter().filter(fits).collect()
}

/// What an input changes in the settings file.
pub fn edit(c: &Config, id: &str, input: Input) -> Vec<Edit> {
    let (p, d, usual) = (&c.player, &c.dub, (PlayerConfig::default(), DubConfig::default()));
    let put = |group: &str, value: Value, normal: bool| vec![(vec![group.to_string(), id.to_string()], (!normal).then_some(value))];
    let switch = |on: bool, normal: bool| put("player", on.into(), on == normal);
    // Rounded, or 0.15 is written as 0.15000000596046448.
    let level = |x: f32, normal: f32| {
        let x = (f64::from(x.clamp(0.0, 1.0)) * 100.0).round() / 100.0;
        put("dub", x.into(), (x - f64::from(normal)).abs() < 1e-3)
    };
    let step = |now: f64, n: i32, by: f64, range: (f64, f64), normal: f64| {
        let x = if n == 0 { normal } else { (now / by + f64::from(n)).round() * by };
        (x.clamp(range.0, range.1) * 1000.0).round() / 1000.0
    };
    match (id, input) {
        ("resume", Input::On(on)) => switch(on, usual.0.resume),
        ("remember", Input::On(on)) => switch(on, usual.0.remember),
        ("remember_speed", Input::On(on)) => switch(on, usual.0.remember_speed),
        ("continue_folder", Input::On(on)) => switch(on, usual.0.continue_folder),
        ("one_window", Input::On(on)) => switch(on, usual.0.one_window),
        ("hardware_decoding", Input::On(on)) => switch(on, usual.0.hardware_decoding),
        ("local_only", Input::On(on)) => put("privacy", on.into(), !on),
        ("translate_with", Input::Pick(n)) => {
            let name = service_at(c, n).map(|p| p.name);
            if name.as_deref().unwrap_or_default() == c.translation.provider {
                return vec![];
            }
            // A model of one service is no model of another, nor its price; Claude Code's own stays as it is.
            let at = |k: &str| vec!["translation".to_string(), k.to_string()];
            vec![(at("provider"), name.map(Into::into)), (at("provider_model"), None), (at("price_in"), None), (at("price_out"), None)]
        }
        ("translation_model", Input::Text(m)) => vec![(vec!["translation".to_string(), "provider_model".into()], (!m.trim().is_empty()).then(|| m.trim().into()))],
        ("translation_price", Input::Text(text)) => {
            // "0.40 / 2.00", "0.4 2", "0,4; 2": two numbers, read and written.
            let numbers: Vec<f64> = text.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter(|n| !n.is_empty()).filter_map(|n| n.parse().ok()).collect();
            let (i, o) = match numbers[..] {
                [i, o, ..] => (i, o),
                [both] => (both, both),
                [] => (0.0, 0.0),
            };
            let at = |k: &str| vec!["translation".to_string(), k.to_string()];
            vec![(at("price_in"), (i > 0.0).then(|| i.into())), (at("price_out"), (o > 0.0).then(|| o.into()))]
        }
        ("spend_cap", Input::Text(text)) => {
            let cap = text.trim().trim_start_matches('$').trim().parse::<f64>().unwrap_or(0.0);
            vec![(vec!["translation".to_string(), "spend_cap".into()], (cap > 0.0).then(|| cap.into()))]
        }
        ("profile", Input::Pick(n)) => {
            let name = n.checked_sub(1).and_then(|i| c.claude_profiles.get(i)).map(|p| p.name.as_str());
            vec![(vec!["translation".to_string(), "profile".into()], name.map(Into::into))]
        }
        (id, Input::Pick(n)) if id.starts_with("voice:") => {
            let code = id.trim_start_matches("voice:").to_string();
            VOICES.get(n).map(|v| (vec!["voices".to_string(), code, "voice".into()], Some(v.0.into()))).into_iter().collect()
        }
        ("wait", Input::On(on)) => put("dub", on.into(), on == usual.1.wait),
        ("subtitles", Input::On(on)) => put("dub", on.into(), on == usual.1.subtitles),
        ("keep_current", Input::On(on)) => put("online", on.into(), !on),
        ("speakers", Input::On(on)) => put("dub", on.into(), on == usual.1.speakers),
        ("subtitle_box", Input::On(on)) => switch(on, usual.0.subtitle_box),
        ("time_left", Input::On(on)) => switch(on, usual.0.time_left),
        ("progress_line", Input::On(on)) => switch(on, usual.0.progress_line),
        ("pause_in_settings", Input::On(on)) => switch(on, usual.0.pause_in_settings),
        ("start_fullscreen", Input::On(on)) => switch(on, usual.0.start_fullscreen),
        ("fill", Input::On(on)) => switch(on, usual.0.fill),
        ("deinterlace", Input::On(on)) => switch(on, usual.0.deinterlace),
        ("even_loudness", Input::On(on)) => switch(on, usual.0.even_loudness),
        ("subtitle_bold", Input::On(on)) => switch(on, usual.0.subtitle_bold),
        ("subtitle_own_look", Input::On(on)) => switch(on, usual.0.subtitle_own_look),
        ("enhance", Input::Pick(n)) => ENHANCE.get(n).map(|e| put("player", e.1.into(), e.0 == usual.0.enhance)).unwrap_or_default(),
        ("screenshot_format", Input::Pick(n)) => FORMATS.get(n).map(|f| put("player", f.1.into(), f.0 == usual.0.screenshot_format)).unwrap_or_default(),
        ("subtitle_color", Input::Pick(n)) => COLORS.get(n).map(|x| put("player", x.0.into(), n == 0)).unwrap_or_default(),
        ("subtitle_font", Input::Pick(n)) => FONTS.get(n).map(|x| put("player", x.0.into(), n == 0)).unwrap_or_default(),
        ("subtitle_outline", Input::Step(n)) => {
            let x = step(p.subtitle_outline, n, 0.25, (0.0, 3.0), 1.0);
            put("player", x.into(), x == 1.0)
        }
        ("skip", Input::Step(n)) => {
            let x = step(p.skip, n, if p.skip + f64::from(n) > 10.0 { 5.0 } else { 1.0 }, (1.0, 60.0), 5.0);
            put("player", x.into(), x == 5.0)
        }
        ("hide_after", Input::Step(n)) => {
            let x = step(p.hide_after, n, 1.0, (1.0, 15.0), 3.0);
            put("player", x.into(), x == 3.0)
        }
        ("brightness" | "contrast" | "saturation" | "gamma", Input::Step(n)) => {
            let x = step(tuning(p, id), n, 5.0, (-100.0, 100.0), 0.0);
            put("player", x.into(), x == 0.0)
        }
        ("bass" | "treble", Input::Step(n)) => {
            let x = step(tuning(p, id), n, 2.0, (-12.0, 12.0), 0.0);
            put("player", x.into(), x == 0.0)
        }
        ("on_top", Input::On(on)) => switch(on, usual.0.on_top),
        ("mini_size", Input::Pick(n)) => MINI_SIZES.get(n).map(|s| put("player", s.1.into(), s.0 == usual.0.mini_size)).unwrap_or_default(),
        ("mini_corner", Input::Pick(n)) => CORNERS.get(n).map(|s| put("player", s.1.into(), s.0 == usual.0.mini_corner)).unwrap_or_default(),
        ("wheel", Input::Pick(n)) => WHEEL.get(n).map(|w| put("player", w.1.into(), w.0 == usual.0.wheel)).unwrap_or_default(),
        ("online_quality", Input::Pick(n)) => QUALITY.get(n).map(|q| put("player", q.1.into(), q.0 == usual.0.online_quality)).unwrap_or_default(),
        ("dub_language", Input::Pick(n)) => {
            let code = TARGETS.iter().rev().nth(n).map(|l| l.code).filter(|l| *l != p.dub_language);
            put("player", code.unwrap_or_default().into(), code.is_none())
        }
        ("audio_languages" | "subtitle_languages", Input::Languages(codes)) => put("player", codes.iter().collect::<toml_edit::Array>().into(), codes.is_empty()),
        ("limit_gb", Input::Step(n)) => {
            let x = step(d.limit_gb, n, 1.0, (1.0, 500.0), 5.0);
            put("dub", x.into(), x == 5.0)
        }
        ("subtitle_size", Input::Step(n)) => {
            let x = step(p.subtitle_size, n, 0.1, (0.3, 3.0), 1.0);
            put("player", x.into(), x == 1.0)
        }
        ("subtitle_position", Input::Step(n)) => {
            // "Higher" is a smaller number for mpv, and more for the user.
            let x = step(p.subtitle_position, -n, 5.0, (0.0, 100.0), 100.0);
            put("player", x.into(), x == 100.0)
        }
        ("offset_ms", Input::Step(n)) => {
            let x = step(f64::from(d.offset_ms), n, 10.0, (-2000.0, 2000.0), 0.0) as i64;
            put("dub", x.into(), x == 0)
        }
        ("duck_level", Input::Level(x)) => level(x, usual.1.duck_level),
        ("mixed_level", Input::Level(x)) => level(x, usual.1.mixed_level),
        ("screenshots", Input::Text(folder)) => put("player", folder.as_str().into(), folder.is_empty()),
        ("assistant_with", Input::Pick(n)) => {
            let name = service_at(c, n).map(|p| p.name);
            if name.as_deref().unwrap_or_default() == c.assistant.backend {
                return vec![];
            }
            // A model of one service is no model of another.
            vec![(vec!["assistant".to_string(), "backend".into()], name.map(Into::into)), (vec!["assistant".to_string(), "model".into()], None)]
        }
        ("assistant_model", Input::Text(m)) => vec![(vec!["assistant".to_string(), "model".into()], (!m.trim().is_empty()).then(|| m.trim().into()))],
        ("assistant_profile", Input::Pick(n)) => {
            let name = n.checked_sub(1).and_then(|i| c.claude_profiles.get(i)).map(|p| p.name.as_str());
            vec![(vec!["assistant".to_string(), "profile".into()], name.map(Into::into))]
        }
        ("assistant_level", Input::Pick(n)) => vec![(vec!["assistant".to_string(), "level".into()], (n == 1).then(|| "read-only".into()))],
        ("guard_transcript", Input::On(on)) => vec![(vec!["assistant".to_string(), "guard_transcript".into()], (!on).then(|| false.into()))],
        ("mpv", Input::Text(text)) => {
            let new: Vec<(&str, &str)> =
                text.split(';').filter_map(|o| o.trim().trim_start_matches('-').split_once('=')).map(|(k, v)| (k.trim(), v.trim())).filter(|(k, _)| !k.is_empty()).collect();
            let at = |k: &str| vec!["player".to_string(), "mpv".to_string(), k.to_string()];
            let gone = p.mpv.keys().filter(|k| !new.iter().any(|(n, _)| n == k)).map(|k| (at(k), None));
            gone.chain(new.iter().map(|(k, v)| (at(k), Some((*v).into())))).collect()
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anuvox_core::config::Dirs;

    struct Place {
        _dir: tempfile::TempDir,
        dirs: Dirs,
        config: Config,
    }

    impl Place {
        fn new() -> Place {
            let dir = tempfile::tempdir().unwrap();
            let dirs = Dirs { config: dir.path().join("c"), data: dir.path().join("d"), cache: dir.path().join("k") };
            Place { _dir: dir, dirs, config: Config::default() }
        }
        /// Does what the window does: changes the file and goes on with what it says.
        fn change(&mut self, id: &str, input: Input) -> String {
            for (place, value) in edit(&self.config, id, input) {
                let place: Vec<&str> = place.iter().map(String::as_str).collect();
                self.config = Config::change(&self.dirs, &[(&place, value)]).unwrap();
            }
            std::fs::read_to_string(Config::path(&self.dirs)).unwrap_or_default()
        }
        fn kind(&self, id: &str) -> Kind {
            let about = About { file: "/f".into(), pictures: "/p".into(), versions: "1".into(), ..Default::default() };
            all(&self.config, &Keys::new(&self.config.shortcuts).0, &about).into_iter().find(|s| s.id == id).unwrap().kind
        }
    }

    #[test]
    fn every_setting_can_be_changed_and_brought_back() {
        let mut p = Place::new();
        let about = About { file: "/f".into(), pictures: "/p".into(), versions: "1".into(), ..Default::default() };
        let list = all(&p.config, &Keys::new(&p.config.shortcuts).0, &about);
        let mut tried = 0;
        for s in list {
            let inputs = match &s.kind {
                Kind::Switch(on) => [Input::On(!on), Input::On(*on)],
                Kind::Pick(all, at) => [Input::Pick((at + 1) % all.len()), Input::Pick(*at)],
                Kind::Cards(..) => [Input::Pick(0), Input::Pick(0)],
                Kind::Step(_) => [Input::Step(1), Input::Step(0)],
                Kind::Level(x) => [Input::Level(x + 0.2), Input::Level(*x)],
                Kind::Languages(_) => [Input::Languages(vec!["ja".into(), "en".into()]), Input::Languages(vec![])],
                Kind::Text(_) => [Input::Text("sub-font=Noto Sans; --deband=yes".into()), Input::Text(String::new())],
                Kind::Voice(_, at) => [Input::Pick(2), Input::Pick(at.unwrap())],
                Kind::Button(_) | Kind::Fact | Kind::Keys(_) | Kind::Profiles(..) | Kind::Secret(_) | Kind::Folders(_) | Kind::Actions(_) => continue,
            };
            let [there, back] = inputs;
            for (place, _) in edit(&p.config, &s.id, there.clone()) {
                assert!(OWN[s.section].iter().any(|own| place.iter().zip(own.iter()).all(|(a, b)| a == b)), "{} is not reset with its section", s.id);
            }
            p.change(&s.id, there);
            assert_ne!(p.kind(&s.id), s.kind, "{} does nothing", s.id);
            p.change(&s.id, back);
            assert_eq!(p.kind(&s.id), s.kind, "{} does not come back", s.id);
            tried += 1;
        }
        assert!(tried >= 20, "only {tried} settings tried");
        assert_eq!(p.config.player, PlayerConfig::default());
    }

    #[test]
    fn a_section_is_reset_alone_and_only_when_something_differs() {
        let mut p = Place::new();
        let rows = |p: &Place| all(&p.config, &Keys::new(&p.config.shortcuts).0, &About::default()).into_iter().map(|s| (s.id, s.section)).collect::<Vec<_>>();
        assert!(rows(&p).iter().all(|(id, _)| !id.starts_with("reset:")), "nothing is changed yet");
        p.change("resume", Input::On(false));
        p.change("subtitle_size", Input::Step(2));
        p.change("local_only", Input::On(true));
        assert_eq!((0..SECTIONS.len()).filter(|n| !changed(&p.config, *n).is_empty()).collect::<Vec<_>>(), [0, 3, 7]);
        let list = rows(&p);
        let at = list.iter().position(|(id, _)| id == "reset:3").unwrap();
        assert!(list[at].1 == 3 && list[at + 1].1 == 4, "the last row of its section");
        for place in changed(&p.config, 3) {
            let place: Vec<&str> = place.iter().map(String::as_str).collect();
            p.config = Config::change(&p.dirs, &[(&place, None)]).unwrap();
        }
        assert_eq!((p.config.player.subtitle_size, p.config.player.resume, p.config.privacy.local_only), (1.0, false, true));
    }

    #[test]
    fn storage_says_how_much_there_is_and_asks_twice() {
        let p = Place::new();
        let kept = BTreeMap::from([(Kept::DubSound, Amount { bytes: 1_200_000_000, count: 1 }), (Kept::Cache, Amount::default())]);
        let about = About { kept, sure: "store:dubs".into(), dirs: Some(p.dirs.clone()), ..Default::default() };
        let rows = all(&p.config, &Keys::new(&p.config.shortcuts).0, &about);
        let row = |id: &str| rows.iter().find(|s| s.id == id).unwrap();
        assert!(row("store:dubs").note.starts_with("1.2 GB, 1 dub. ") && row("store:dubs").note.ends_with("clips"), "{}", row("store:dubs").note);
        assert_eq!(row("store:dubs").kind, Kind::Actions(vec!["Open".into(), "Really clear?".into()]));
        assert!(row("store:cache").note.starts_with("Nothing. ") && row("store:words").note.starts_with("Counting. "));
        assert!(rows.iter().all(|s| s.id != "reset_undo"));
    }

    #[test]
    fn the_profile_is_chosen_by_its_place_in_the_list() {
        let mut p = Place::new();
        for n in ["work", "home"] {
            let folder = p.dirs.config.join(n);
            std::fs::create_dir_all(&folder).unwrap();
            p.config = Config::add_profile(&p.dirs, n, &folder).unwrap();
        }
        let used = |p: &Place| if let Kind::Profiles(list, at, 1) = p.kind("profile") { (list.len(), at) } else { panic!() };
        assert_eq!(used(&p), (3, 1), "the first one added is used");
        p.change("profile", Input::Pick(2));
        assert_eq!((used(&p), p.config.translation.profile.as_str()), ((3, 2), "home"));
        p.change("profile", Input::Pick(0));
        assert_eq!((used(&p), p.config.translation.profile.as_str()), ((3, 0), ""));
    }

    #[test]
    fn a_provider_translates_apart_from_the_assistant() {
        let mut p = Place::new();
        let (c, name) = Config::add_provider(&p.dirs, &anuvox_core::config::provider_presets()[1]).unwrap();
        p.config = c;
        let has = |p: &Place, id: &str| {
            let about = About { file: "/f".into(), pictures: "/p".into(), versions: "1".into(), ..Default::default() };
            all(&p.config, &Keys::new(&p.config.shortcuts).0, &about).into_iter().find(|s| s.id == id).map(|s| s.kind)
        };
        let at = |p: &Place| if let Kind::Profiles(list, at, FIXED) = p.kind("translate_with") { (list.len(), at) } else { panic!() };
        assert_eq!(at(&p), (3, 0), "Claude Code, the model on this computer and the provider");
        p.config = Config::change(&p.dirs, &[(&["translation", "model"], Some("mine".into()))]).unwrap();
        let text = p.change("translate_with", Input::Pick(2));
        assert!(text.contains(&format!("provider = \"{name}\"")) && !text.contains("provider_model"), "a model is chosen, not Claude Code's taken: {text}");
        assert_eq!((at(&p), p.config.assistant.backend.as_str()), ((3, 2), ""), "the assistant keeps Claude Code");
        assert!(matches!(has(&p, "translation_model"), Some(Kind::Text(m)) if m.is_empty()));
        assert!(matches!(has(&p, "translation_key"), Some(Kind::Secret(_))) && has(&p, "profile").is_none());
        assert!(matches!(has(&p, "leaves"), Some(Kind::Fact)));
        let leaves = all(&p.config, &Keys::new(&p.config.shortcuts).0, &About::default()).into_iter().find(|s| s.id == "leaves").unwrap().note;
        assert!(leaves.contains(&format!("go to {name} (")), "{leaves}");
        p.change("translation_model", Input::Text(" m-1 ".into()));
        assert_eq!((p.config.translation.provider_model.as_str(), p.config.translation.model.as_str()), ("m-1", "mine"));
        p.change("translate_with", Input::Pick(0));
        let t = &p.config.translation;
        assert_eq!((t.provider.as_str(), t.provider_model.as_str(), t.model.as_str()), ("", "", "mine"), "Claude Code's own model, as it was");
        assert!(matches!(has(&p, "profile"), Some(Kind::Profiles(..))) && has(&p, "translation_model").is_none());
    }

    #[test]
    fn writes_plain_values() {
        let mut p = Place::new();
        assert!(p.change("duck_level", Input::Level(0.234)).contains("duck_level = 0.23\n"));
        assert!(p.change("subtitle_position", Input::Step(1)).contains("subtitle_position = 95.0\n"));
        assert!(p.change("audio_languages", Input::Languages(vec!["ja".into(), "en".into()])).contains("audio_languages = [\"ja\", \"en\"]\n"));
        let text = p.change("mpv", Input::Text("sub-font=Noto Sans; nonsense; --deband=yes".into()));
        assert!(text.contains("[player.mpv]\nsub-font = \"Noto Sans\"\ndeband = \"yes\"\n"), "{text}");
        assert!(!p.change("mpv", Input::Text("deband=no".into())).contains("sub-font"));
    }

    #[test]
    fn finds_by_words_in_any_order_and_by_key() {
        let p = Place::new();
        let about = About { file: "/f".into(), pictures: "/p".into(), versions: "1".into(), ..Default::default() };
        let found = |w: &str| find(all(&p.config, &Keys::new(&p.config.shortcuts).0, &about), w).into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(found("chip graphics"), ["Let the graphics chip decode"]);
        assert_eq!(found("page up"), ["Next chapter"]);
        assert!(found("subtitles size").contains(&"Size".to_string()));
        assert!(found("zebra").is_empty());
    }

    #[test]
    fn describes_voices_in_plain_words() {
        assert_eq!(voice("female, young adult, moderate pitch"), "Young woman");
        assert_eq!((voice("male, low pitch"), voice("ria")), ("Man".into(), "ria".into()));
    }

    #[test]
    fn the_model_on_this_computer_is_chosen_like_a_provider_and_its_model_from_the_folder() {
        let mut p = Place::new();
        let rows = |p: &Place, local: Vec<String>| {
            let about = About { file: "/f".into(), pictures: "/p".into(), versions: "1".into(), local_models: local, ..Default::default() };
            all(&p.config, &Keys::new(&p.config.shortcuts).0, &about)
        };
        let kind = |list: &[Setting], id: &str| list.iter().find(|s| s.id == id).map(|s| s.kind.clone());
        let text = p.change("translate_with", Input::Pick(1));
        assert!(text.contains("provider = \"This computer\"") && !text.contains("provider_model"), "{text}");
        // No model downloaded: the row leads to Models.
        assert!(matches!(kind(&rows(&p, vec![]), "translation_local"), Some(Kind::Button(_))));
        let there = vec!["llm/Qwen3.5-4B-Q4_K_M.gguf".to_string(), "llm/mine.gguf".to_string()];
        let Some(Kind::Pick(names, at)) = kind(&rows(&p, there.clone()), "translation_local") else { panic!() };
        assert_eq!((names, at), (vec!["Qwen3.5 4B".to_string(), "mine".to_string()], usize::MAX), "named by the catalogue, else by the file; none chosen yet");
        assert!(kind(&rows(&p, there.clone()), "translation_key").is_none() && kind(&rows(&p, there.clone()), "profile").is_none(), "no key, no Claude profile");
        p.config = Config::change(&p.dirs, &[(&["translation", "provider_model"], Some("llm/mine.gguf".into()))]).unwrap();
        assert!(matches!(kind(&rows(&p, there.clone()), "translation_local"), Some(Kind::Pick(_, 1))));
        let leaves = rows(&p, vec![]).into_iter().find(|s| s.id == "leaves").unwrap().note;
        assert!(leaves.contains("nor the words of a dub"), "{leaves}");
        // The same for the assistant, which keeps a model of its own.
        p.change("assistant_with", Input::Pick(1));
        assert_eq!(p.config.assistant.backend, THIS_COMPUTER);
        assert!(matches!(kind(&rows(&p, there.clone()), "assistant_local"), Some(Kind::Pick(_, usize::MAX))) && kind(&rows(&p, there), "assistant_model").is_none());
        // Neither can be taken away: two fixed rows.
        assert!(matches!(p.kind("assistant_with"), Kind::Profiles(_, 1, FIXED)));
        // Local only, in the privacy section.
        assert!(p.change("local_only", Input::On(true)).contains("[privacy]\nlocal_only = true"));
        assert!(!p.change("local_only", Input::On(false)).contains("local_only"));
    }

    #[test]
    fn a_model_offers_what_can_be_done_with_it_now() {
        let c = Config::default();
        let all = models::catalogue();
        let large = all.iter().find(|e| e.id == "whisper-large-v3-turbo").unwrap();
        let small = all.iter().find(|e| e.id == "whisper-small").unwrap();
        let voice = all.iter().find(|e| e.role == Role::Voice).unwrap();
        let words = |e: &Entry, h: Held, sure: bool| model_actions(&c, e, &h, sure).into_iter().map(|a| a.1).collect::<Vec<_>>();
        assert_eq!(words(small, Held::Missing, false), ["Download 191 MB"]);
        assert_eq!(words(small, Held::Partly(100_000_000), false), ["Go on, 100 MB left", "Remove"]);
        assert_eq!(words(small, Held::Coming(1, 2), false), ["Stop"]);
        assert_eq!(words(small, Held::There, false), ["Use", "Remove"], "another recogniser is in use");
        assert_eq!(words(large, Held::There, true), ["Really remove?"], "in use: only removed, after asking twice");
        assert_eq!(words(voice, Held::There, false), ["Remove"], "there is only one voice to use");
    }

    #[test]
    fn a_paid_translator_has_a_price_and_a_limit_and_shows_what_it_spent() {
        let mut p = Place::new();
        let (c, _) = Config::add_provider(&p.dirs, &anuvox_core::config::provider_presets()[1]).unwrap();
        p.config = c;
        p.change("translate_with", Input::Pick(2));
        let about = About { spent: "52,300 tokens in, 10,000 out · about $0.04".into(), ..Default::default() };
        let rows = all(&p.config, &Keys::new(&p.config.shortcuts).0, &about);
        assert!(rows.iter().any(|s| s.id == "spent" && s.note.contains("about $0.04")));
        let text = p.change("translation_price", Input::Text("0.40 / 2.00".into()));
        assert!(text.contains("price_in = 0.4\n") && text.contains("price_out = 2.0\n"), "{text}");
        assert!(matches!(p.kind("translation_price"), Kind::Text(t) if t == "0.4 / 2"));
        assert!(p.change("spend_cap", Input::Text("$5".into())).contains("spend_cap = 5.0\n"));
        assert!(!p.change("spend_cap", Input::Text(String::new())).contains("spend_cap"));
        // Another translator: another price.
        let text = p.change("translate_with", Input::Pick(0));
        assert!(!text.contains("price_"), "{text}");
        // Claude Code and the model on this computer have none to give.
        p.change("translate_with", Input::Pick(1));
        let rows = all(&p.config, &Keys::new(&p.config.shortcuts).0, &About::default());
        assert!(!rows.iter().any(|s| s.id == "translation_price" || s.id == "spend_cap"));
    }
}
