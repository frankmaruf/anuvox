//! Settings and locations. Every path comes from the system's standard directories.

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug)]
pub struct Dirs {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Dirs {
    pub fn system() -> Result<Dirs> {
        let d = ProjectDirs::from("", "", "anuvox").context("no home directory")?;
        Ok(Dirs { config: d.config_dir().into(), data: d.data_dir().into(), cache: d.cache_dir().into() })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub schema: u32,
    pub asr: AsrConfig,
    pub translation: TranslationConfig,
    /// Claude Code profiles, added by the user. None is assumed.
    pub claude_profiles: Vec<ClaudeProfile>,
    pub omnivoice: OmniVoiceConfig,
    pub speakers: SpeakersConfig,
    pub online: OnlineConfig,
    /// The model on this computer that Anuvox runs itself (FR-FUT-002).
    pub local_model: LocalModelConfig,
    pub privacy: PrivacyConfig,
    /// Further voice engines by name: any program that speaks one line of text at a time.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub voice_engines: BTreeMap<String, VoiceEngine>,
    /// Voice per target language code. Languages that are not named keep their usual one.
    #[serde(deserialize_with = "voices")]
    pub voices: BTreeMap<String, Voice>,
    pub dub: DubConfig,
    pub player: PlayerConfig,
    pub assistant: AssistantConfig,
    /// Services with a key, added by the user (section 9.2). None is assumed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<Provider>,
    /// Keys and the commands they send, as described in the README. They are added to mpv's.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, toml::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AsrConfig {
    pub whisper_cli: PathBuf,
    pub vad_tool: PathBuf,
    /// File names are looked up in the models directory; full paths are used as they are.
    pub model: PathBuf,
    pub vad_model: PathBuf,
    pub gpu: bool,
}

/// Films from the internet: yt-dlp, and keeping it current (FR-SRC-006).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OnlineConfig {
    /// yt-dlp as the system has it; Anuvox's own copy in its `bin` folder goes first.
    pub ytdlp: PathBuf,
    /// Anuvox fetches yt-dlp itself and keeps it current: sites change every few weeks. Off
    /// until the user switches it on, since it fetches a program and runs it.
    pub keep_current: bool,
    /// Where yt-dlp's releases are, with their checksums.
    pub releases: String,
}

impl Default for OnlineConfig {
    fn default() -> Self {
        OnlineConfig { ytdlp: "yt-dlp".into(), keep_current: false, releases: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/".into() }
    }
}

/// What tells speakers apart (tools/speakers), so that each gets a voice of their own.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpeakersConfig {
    pub program: PathBuf,
    /// Looked up in the models directory, as the others.
    pub model: PathBuf,
}

impl Default for SpeakersConfig {
    fn default() -> Self {
        SpeakersConfig { program: "anuvox-speakers".into(), model: "speakers/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx".into() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TranslationConfig {
    /// Claude Code's model.
    pub model: String,
    pub effort: String,
    /// Name of a Claude profile; empty uses Claude Code's own default location.
    pub profile: String,
    /// Empty: Claude Code translates. Otherwise the name of a provider (FR-AI-006).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider: String,
    /// The provider's model, as the service names it; it must be chosen. Kept apart from
    /// Claude Code's, which a provider never changes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider_model: String,
    /// What the provider's model costs, in dollars per million tokens read and written, as the
    /// service lists it; 0 is not known. Prices change, so none is assumed (FR-ENG-005).
    #[serde(skip_serializing_if = "is_zero")]
    pub price_in: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub price_out: f64,
    /// The most translating may cost in one run of Anuvox, in dollars; reached, the dub waits.
    /// 0: no limit.
    #[serde(skip_serializing_if = "is_zero")]
    pub spend_cap: f64,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeProfile {
    pub name: String,
    pub config_dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OmniVoiceConfig {
    pub program: PathBuf,
    pub model: PathBuf,
    pub codec: PathBuf,
    /// Empty lets the engine choose the best device.
    pub device: String,
    pub steps: u32,
}

/// A program that stays open, reads one text per line and writes one WAV (mono, 16 bit) per
/// line to its output. `{voice}`, `{seed}`, `{lang}` (bn) and `{language}` (Bengali) are
/// replaced in the arguments, and `{models}` by the models folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceEngine {
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    /// "omnivoice", "espeak" or a name from `voice_engines`.
    #[serde(default = "omnivoice")]
    pub engine: String,
    /// OmniVoice: a description such as "female, young adult, moderate pitch".
    #[serde(default)]
    pub voice: String,
    #[serde(default = "seed")]
    pub seed: u32,
}

fn seed() -> u32 {
    42
}

fn omnivoice() -> String {
    "omnivoice".into()
}

fn usual_voices() -> BTreeMap<String, Voice> {
    let voice = Voice { engine: omnivoice(), voice: "female, young adult, moderate pitch".into(), seed: seed() };
    crate::lang::TARGETS.iter().map(|l| (l.code.to_string(), voice.clone())).collect()
}

fn voices<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Voice>, D::Error> {
    let own = BTreeMap::<String, Voice>::deserialize(d)?;
    Ok(usual_voices().into_iter().chain(own).collect())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DubConfig {
    /// Fastest a line may be spoken to fit its time.
    pub max_rate: f64,
    /// Loudness of the original while a dubbed line speaks, 0.0 to 1.0.
    pub duck_level: f32,
    /// Loudness of the original in "mixed" mode, where its voices stay audible.
    pub mixed_level: f32,
    /// Plays the dub earlier (negative) or later than the original.
    pub offset_ms: i32,
    /// The film waits while its next words are still being dubbed. Otherwise it goes on with
    /// the original sound there.
    pub wait: bool,
    /// A new dub reads the film's own subtitles when they fit it, instead of listening.
    pub subtitles: bool,
    /// Every speaker gets a voice of their own, where the voice engine can make one (FR-DUB-008).
    pub speakers: bool,
    /// Sound kept for dubs at most, in GB (FR-CACHE-002). The dubs heard longest ago give
    /// theirs up first; their words stay.
    pub limit_gb: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wheel {
    #[default]
    Volume,
    Seek,
    Nothing,
}

/// The most an online video may bring with it. Small pictures spare a slow connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    #[default]
    #[serde(rename = "best")]
    Best,
    #[serde(rename = "2160")]
    P2160,
    #[serde(rename = "1440")]
    P1440,
    #[serde(rename = "1080")]
    P1080,
    #[serde(rename = "720")]
    P720,
    #[serde(rename = "480")]
    P480,
    #[serde(rename = "360")]
    P360,
    #[serde(rename = "sound")]
    Sound,
}

impl Quality {
    /// The choice in yt-dlp's words. Each ends with something that every site has.
    pub fn formats(self) -> String {
        let at_most = |h: u32| format!("bestvideo[height<=?{h}]+bestaudio/best[height<=?{h}]/worst");
        match self.height() {
            Some(h) => at_most(h),
            None if self == Quality::Sound => "bestaudio/best".into(),
            None => "bestvideo+bestaudio/best".into(),
        }
    }

    /// The highest picture it allows, if it has a limit.
    pub fn height(self) -> Option<u32> {
        match self {
            Quality::P2160 => Some(2160),
            Quality::P1440 => Some(1440),
            Quality::P1080 => Some(1080),
            Quality::P720 => Some(720),
            Quality::P480 => Some(480),
            Quality::P360 => Some(360),
            Quality::Best | Quality::Sound => None,
        }
    }

    /// Every choice, best first.
    pub const ALL: [Quality; 8] = [Quality::Best, Quality::P2160, Quality::P1440, Quality::P1080, Quality::P720, Quality::P480, Quality::P360, Quality::Sound];

    /// As the settings write it: "best", "720", "sound".
    pub fn word(self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
    }

    pub fn from_word(word: &str) -> Option<Quality> {
        serde_json::from_value(serde_json::Value::String(word.into())).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerConfig {
    /// Preferred languages, best first, as codes such as "ja" or "en".
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    /// Continue where an item was left.
    pub resume: bool,
    /// Keep a history at all.
    pub remember: bool,
    /// Give each item its own playback speed.
    pub remember_speed: bool,
    /// Go on with the next file of the same folder, for series.
    pub continue_folder: bool,
    /// A film opened from elsewhere (the file manager, a link) while another plays takes its
    /// place, instead of opening a window of its own (FR-PLAY-035).
    pub one_window: bool,
    pub hardware_decoding: bool,
    /// Language to dub into whenever a finished dub exists and nothing else was chosen.
    /// Empty: the newest dub.
    pub dub_language: String,
    /// Folder for screenshots; empty uses the system's pictures folder.
    pub screenshots: PathBuf,
    /// 1.0 is normal.
    pub subtitle_size: f64,
    /// Percent of the height; 100 is the bottom.
    pub subtitle_position: f64,
    /// A dark box behind subtitles, for bright films.
    pub subtitle_box: bool,
    /// What the mouse wheel does over the film.
    pub wheel: Wheel,
    /// Right of the seek bar: the time that is left instead of the film's length. A click there changes it.
    pub time_left: bool,
    /// A thin line at the top of the film shows how far it is while the controls are hidden.
    pub progress_line: bool,
    /// The film waits while the settings are open.
    pub pause_in_settings: bool,
    /// Seconds the arrow keys and the wheel jump.
    pub skip: f64,
    /// Seconds until the controls go away.
    pub hide_after: f64,
    /// A film that is opened fills the screen.
    pub start_fullscreen: bool,
    /// Work on the picture while it plays: "off", "light" or "strong".
    pub enhance: Enhance,
    /// The picture, each from -100 to 100; 0 leaves it as it is.
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub gamma: f64,
    /// Black bars are filled by cutting off the picture's edges.
    pub fill: bool,
    /// Lines of old television recordings are smoothed.
    pub deinterlace: bool,
    /// Of saved pictures: "png", "jpg" or "webp".
    pub screenshot_format: PictureFormat,
    /// The film's sound, in dB from -12 to 12.
    pub bass: f64,
    pub treble: f64,
    /// Quiet scenes louder, loud ones calmer.
    pub even_loudness: bool,
    /// As "#RRGGBB".
    pub subtitle_color: String,
    /// A family of the system's fonts; "sans-serif" is the usual one.
    pub subtitle_font: String,
    /// Thickness of the dark edge around the letters; 1.0 is normal.
    pub subtitle_outline: f64,
    pub subtitle_bold: bool,
    /// The look above also counts for subtitles that bring their own.
    pub subtitle_own_look: bool,
    /// The window stays over all others.
    pub on_top: bool,
    /// The small player: how large it is, and where it goes.
    pub mini_size: MiniSize,
    pub mini_corner: Corner,
    /// For videos from sites, from the next one on.
    pub online_quality: Quality,
    /// Any further mpv options by name, used from the next start.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub mpv: BTreeMap<String, String>,
}

/// How much is done for a better picture, less first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Enhance {
    #[default]
    Off,
    /// Enlarged more sharply, and without stripes in skies and dark scenes.
    Light,
    /// Also without noise, and with crisper edges.
    Strong,
}

/// How pictures of a film are saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PictureFormat {
    #[default]
    Png,
    Jpg,
    Webp,
}

impl PictureFormat {
    pub fn extension(self) -> &'static str {
        match self {
            PictureFormat::Png => "png",
            PictureFormat::Jpg => "jpg",
            PictureFormat::Webp => "webp",
        }
    }
}

/// How wide the small player is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MiniSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl MiniSize {
    /// Width on the screen, before the desktop's scaling.
    pub fn width(self) -> f32 {
        match self {
            MiniSize::Small => 320.0,
            MiniSize::Medium => 480.0,
            MiniSize::Large => 640.0,
        }
    }
}

/// A corner of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl PlayerConfig {
    pub fn screenshot_folder(&self) -> Result<PathBuf> {
        if !self.screenshots.as_os_str().is_empty() {
            return Ok(self.screenshots.clone());
        }
        let dirs = directories::UserDirs::new().context("no home directory")?;
        Ok(dirs.picture_dir().map_or_else(|| dirs.home_dir().join("Pictures"), Into::into).join("Anuvox"))
    }
}

impl Default for PlayerConfig {
    fn default() -> Self {
        PlayerConfig {
            audio_languages: vec![],
            subtitle_languages: vec![],
            resume: true,
            remember: true,
            remember_speed: false,
            continue_folder: true,
            one_window: false,
            hardware_decoding: true,
            dub_language: String::new(),
            screenshots: PathBuf::new(),
            subtitle_size: 1.0,
            subtitle_position: 100.0,
            subtitle_box: false,
            wheel: Wheel::default(),
            time_left: false,
            progress_line: true,
            pause_in_settings: false,
            skip: 5.0,
            hide_after: 3.0,
            start_fullscreen: false,
            enhance: Enhance::default(),
            brightness: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            gamma: 0.0,
            fill: false,
            deinterlace: false,
            screenshot_format: PictureFormat::default(),
            bass: 0.0,
            treble: 0.0,
            even_loudness: false,
            subtitle_color: "#FFFFFF".into(),
            subtitle_font: "sans-serif".into(),
            subtitle_outline: 1.0,
            subtitle_bold: false,
            subtitle_own_look: false,
            on_top: false,
            mini_size: MiniSize::default(),
            mini_corner: Corner::default(),
            online_quality: Quality::default(),
            mpv: BTreeMap::new(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            schema: SCHEMA,
            asr: AsrConfig::default(),
            translation: TranslationConfig::default(),
            claude_profiles: vec![],
            omnivoice: OmniVoiceConfig::default(),
            speakers: SpeakersConfig::default(),
            online: OnlineConfig::default(),
            local_model: LocalModelConfig::default(),
            privacy: PrivacyConfig::default(),
            voice_engines: BTreeMap::new(),
            voices: usual_voices(),
            dub: DubConfig::default(),
            player: PlayerConfig::default(),
            assistant: AssistantConfig::default(),
            providers: vec![],
            shortcuts: BTreeMap::new(),
        }
    }
}

impl Default for AsrConfig {
    fn default() -> Self {
        AsrConfig {
            whisper_cli: "whisper-cli".into(),
            vad_tool: "whisper-vad-speech-segments".into(),
            model: "whisper/ggml-large-v3-turbo-q5_0.bin".into(),
            vad_model: "whisper/ggml-silero-v6.2.0.bin".into(),
            gpu: true,
        }
    }
}

/// The kind of interface a provider has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// OpenAI's chat API, which many providers copy (FR-LLM-002).
    #[default]
    Openai,
    /// Anthropic's Messages API.
    Anthropic,
    /// The model on this computer: a server that Anuvox starts itself, on this computer only, and
    /// reaches with OpenAI's chat API. Only `THIS_COMPUTER` is of this kind.
    Local,
}

/// A service reached with a key. The key itself is in the system's keyring, never here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    pub name: String,
    #[serde(default)]
    pub kind: ProviderKind,
    pub base_url: String,
    /// It needs a key; a server on this computer may not.
    #[serde(default = "yes")]
    pub key: bool,
}

/// The name of the model on this computer, which is always there: no key, no account, no
/// internet (FR-FUT-002). It is chosen like a provider, and its model is a file in the models
/// folder.
pub const THIS_COMPUTER: &str = "This computer";

impl Provider {
    pub fn this_computer() -> Provider {
        Provider { name: THIS_COMPUTER.into(), kind: ProviderKind::Local, base_url: String::new(), key: false }
    }

    /// What is sent to it stays on this computer.
    pub fn on_this_computer(&self) -> bool {
        self.kind == ProviderKind::Local || loopback(&self.base_url)
    }
}

/// An address on this computer itself, as `http://localhost:11434/v1` is.
pub fn loopback(url: &str) -> bool {
    // Read by the same parser that the connection uses, so that no address can look like one
    // place here and lead to another there.
    let Ok(parsed) = reqwest::Url::parse(url) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else { return false };
    host.eq_ignore_ascii_case("localhost") || host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The model on this computer: llama.cpp's server, started by Anuvox when something is to be
/// translated or asked, on this computer only, and ended when nothing needs it any more.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LocalModelConfig {
    /// A server that answers OpenAI's chat API. Looked up on the PATH, then in Anuvox's `bin`.
    pub program: PathBuf,
    /// `{model}` (the file), `{port}` and `{context}` are replaced. The server must listen on
    /// 127.0.0.1 only and answer `/health` once the model is loaded.
    pub args: Vec<String>,
    /// Tokens the model sees at once: the instructions, the earlier lines and the answer.
    pub context: u32,
    /// Lines of earlier batches sent along with each batch to translate, with their
    /// translations (FR-TR-003). A small model has room for few.
    pub context_lines: usize,
    /// A batch may take this long; a model on this computer shares it with the voice.
    pub answer_seconds: u64,
    /// It stays loaded so long after its last use: a jump in the film begins the dub anew.
    pub keep_loaded_seconds: u64,
}

impl Default for LocalModelConfig {
    fn default() -> Self {
        LocalModelConfig {
            program: "llama-server".into(),
            // No thinking before answering: a model that thinks (Qwen3.5) wrote 5000 tokens of it
            // for an answer of 200, four minutes of the graphics chip, with llama.cpp 1.1.0.
            args: ["--model", "{model}", "--host", "127.0.0.1", "--port", "{port}", "--ctx-size", "{context}", "--parallel", "1", "--n-gpu-layers", "99", "--reasoning", "off"]
                .map(String::from)
                .to_vec(),
            context: 8192,
            context_lines: 30,
            answer_seconds: 900,
            keep_loaded_seconds: 120,
        }
    }
}

/// What may leave this computer (FR-SEC-006).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrivacyConfig {
    /// No engine off this computer: no Claude Code, no provider whose address is elsewhere.
    /// Nothing a film says and nothing asked leaves it. Films from the internet, their
    /// subtitles and model downloads still use the internet: they send nothing of what is
    /// watched.
    pub local_only: bool,
}

fn yes() -> bool {
    true
}

/// Providers offered when one is added: `presets/providers.toml`.
pub fn provider_presets() -> Vec<Provider> {
    #[derive(Deserialize)]
    struct File {
        preset: Vec<Provider>,
    }
    toml::from_str::<File>(include_str!("../presets/providers.toml")).map(|f| f.preset).unwrap_or_default()
}

/// What the assistant may do on its own (FR-SEC-002). "Trusted" is chosen for one conversation
/// at a time in the panel, never kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// Reading the transcript and the allowed folders; anything else is asked.
    #[default]
    Ask,
    /// Reading the transcript and the allowed folders, nothing else at all.
    ReadOnly,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AssistantConfig {
    /// Empty: Claude Code. Otherwise the name of a provider.
    pub backend: String,
    /// Empty: the backend's own choice.
    pub model: String,
    pub effort: String,
    /// For Claude Code: a Claude profile's name; empty uses the translation's.
    pub profile: String,
    pub level: Level,
    /// Folders the assistant may read, besides the film's transcript (FR-SEC-001).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allowed_dirs: Vec<PathBuf>,
    /// While a transcript is in the conversation, writing files, running commands and the
    /// internet always ask, whatever the level (FR-SEC-003). Switched off only deliberately.
    pub guard_transcript: bool,
}

impl Default for AssistantConfig {
    fn default() -> Self {
        AssistantConfig {
            backend: String::new(),
            model: String::new(),
            effort: String::new(),
            profile: String::new(),
            level: Level::Ask,
            allowed_dirs: vec![],
            guard_transcript: true,
        }
    }
}

impl Default for TranslationConfig {
    fn default() -> Self {
        TranslationConfig {
            model: "sonnet".into(),
            effort: "low".into(),
            profile: String::new(),
            provider: String::new(),
            provider_model: String::new(),
            price_in: 0.0,
            price_out: 0.0,
            spend_cap: 0.0,
        }
    }
}

impl Default for OmniVoiceConfig {
    fn default() -> Self {
        OmniVoiceConfig {
            program: "omnivoice-tts".into(),
            model: "tts/omnivoice-gguf/omnivoice-base-Q8_0.gguf".into(),
            codec: "tts/omnivoice-gguf/omnivoice-tokenizer-Q8_0.gguf".into(),
            device: String::new(),
            steps: 16,
        }
    }
}

impl Default for DubConfig {
    fn default() -> Self {
        DubConfig { max_rate: 1.25, duck_level: 0.15, mixed_level: 0.45, offset_ms: 0, wait: true, subtitles: true, speakers: true, limit_gb: 5.0 }
    }
}

impl Config {
    pub fn path(dirs: &Dirs) -> PathBuf {
        dirs.config.join("config.toml")
    }

    /// Every provider there is to choose: the model on this computer, then the user's.
    pub fn services(&self) -> Vec<Provider> {
        std::iter::once(Provider::this_computer()).chain(self.providers.iter().cloned()).collect()
    }

    /// A provider by its name, the model on this computer included.
    pub fn service(&self, name: &str) -> Option<Provider> {
        self.services().into_iter().find(|p| p.name == name)
    }

    /// Refuses an engine that works off this computer while "local only" is on (FR-SEC-006).
    /// `None` is Claude Code.
    pub fn may_use(&self, provider: Option<&Provider>) -> Result<()> {
        if !self.privacy.local_only {
            return Ok(());
        }
        match provider {
            None => Err(LocalOnly("Claude Code works off this computer".into()).into()),
            Some(p) if !p.on_this_computer() => Err(LocalOnly(format!("{} is not on this computer", p.name)).into()),
            Some(_) => Ok(()),
        }
    }

    pub fn load(dirs: &Dirs) -> Result<Config> {
        let path = Self::path(dirs);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        Self::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    fn parse(text: &str) -> Result<Config> {
        let c: Config = toml::from_str(text)?;
        if c.schema > SCHEMA {
            bail!("settings were written by a newer Anuvox (schema {}, this version knows {SCHEMA})", c.schema);
        }
        if let Some(p) = c.providers.iter().find(|p| p.name == THIS_COMPUTER || p.kind == ProviderKind::Local) {
            bail!("the provider '{}': '{THIS_COMPUTER}' and the kind 'local' are Anuvox's own model on this computer, which is always there", p.name);
        }
        if !(1.0..=2.0).contains(&c.dub.max_rate) {
            bail!("dub.max_rate must be between 1.0 and 2.0");
        }
        if ![c.dub.duck_level, c.dub.mixed_level].iter().all(|l| (0.0..=1.0).contains(l)) {
            bail!("dub.duck_level and dub.mixed_level must be between 0.0 and 1.0");
        }
        Ok(c)
    }

    /// Changes single settings in the file and nothing else in it: comments, order and what
    /// another program has written meanwhile all stay. `None` returns a setting to its normal
    /// value. A file that cannot be read, or would not be valid afterwards, is left alone.
    pub fn change(dirs: &Dirs, changes: &[(&[&str], Option<toml_edit::Value>)]) -> Result<Config> {
        Self::edit(dirs, |file| changes.iter().try_for_each(|(place, value)| set(file.as_table_mut(), place, value.clone())))
    }

    /// Where the settings lie that were there before everything was reset.
    pub fn before_reset(dirs: &Dirs) -> PathBuf {
        dirs.config.join("config.toml.before-reset")
    }

    /// Every setting back to its normal value. What stays: the Claude profiles and which of
    /// them is used, so that no other plan pays than before, the providers
    /// (their keys are in the keyring) and voice programs the user has added, for those are no
    /// choices but things. The old file is kept beside the new one. This also helps with a file
    /// that has a mistake in it.
    pub fn reset(dirs: &Dirs) -> Result<Config> {
        const STAYS: [&str; 4] = ["schema", "claude_profiles", "providers", "voice_engines"];
        let path = Self::path(dirs);
        if !path.exists() {
            return Ok(Config::default());
        }
        std::fs::copy(&path, Self::before_reset(dirs)).context("the settings are not reset: the old ones cannot be kept")?;
        let Ok(known) = Self::load(dirs) else {
            write(dirs, &format!("schema = {SCHEMA}\n"))?;
            return Self::load(dirs);
        };
        Self::edit(dirs, |file| {
            let gone: Vec<String> = file.iter().map(|(k, _)| k.to_string()).filter(|k| !STAYS.contains(&k.as_str())).collect();
            gone.iter().for_each(|k| drop(file.remove(k)));
            for (group, name) in [("translation", &known.translation.profile), ("assistant", &known.assistant.profile)] {
                if !name.is_empty() {
                    set(file.as_table_mut(), &[group, "profile"], Some(name.as_str().into()))?;
                }
            }
            Ok(())
        })
    }

    /// Brings back the settings from before the last reset.
    pub fn undo_reset(dirs: &Dirs) -> Result<Config> {
        let old = Self::before_reset(dirs);
        let text = std::fs::read_to_string(&old).context("there are no settings from before")?;
        let config = Self::parse(&text).context("the settings from before have a mistake")?;
        write(dirs, &text)?;
        std::fs::remove_file(old)?;
        Ok(config)
    }

    /// Adds a Claude profile by its folder. The first one is also the one that is used.
    pub fn add_profile(dirs: &Dirs, name: &str, folder: &Path) -> Result<Config> {
        let name = name.trim();
        let folder = folder.canonicalize().with_context(|| format!("there is no folder {}", folder.display()))?;
        if !folder.is_dir() {
            bail!("{} is no folder", folder.display());
        }
        let known = Self::load(dirs)?;
        if name.is_empty() || name == "default" || known.claude_profiles.iter().any(|p| p.name == name) {
            bail!("a profile named '{name}' already exists");
        }
        if let Some(p) = known.claude_profiles.iter().find(|p| p.config_dir == folder) {
            bail!("this folder is already there as '{}'", p.name);
        }
        Self::edit(dirs, |file| {
            let list = file.entry("claude_profiles").or_insert(toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
            let list = list.as_array_of_tables_mut().context("'claude_profiles' is written in a way that cannot be added to")?;
            let mut new = toml_edit::Table::new();
            new.insert("name", toml_edit::value(name));
            new.insert("config_dir", toml_edit::value(folder.to_string_lossy().into_owned()));
            list.push(new);
            if known.claude_profiles.is_empty() && known.translation.profile.is_empty() {
                set(file.as_table_mut(), &["translation", "profile"], Some(name.into()))?;
            }
            Ok(())
        })
    }

    /// Takes a profile off the list. Its folder is not touched.
    /// Adds a provider as a preset describes it, under a name of its own: "OpenAI 2" when there
    /// is an "OpenAI" already. Its key goes into the keyring, never here.
    pub fn add_provider(dirs: &Dirs, preset: &Provider) -> Result<(Config, String)> {
        let known = Self::load(dirs)?;
        let base = preset.name.trim();
        let name = (1..).map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") }).find(|n| !known.services().iter().any(|p| p.name == *n)).unwrap_or_default();
        if preset.kind == ProviderKind::Local {
            bail!("the model on this computer is always there");
        }
        let c = Self::edit(dirs, |file| {
            let list = file.entry("providers").or_insert(toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
            let list = list.as_array_of_tables_mut().context("'providers' is written in a way that cannot be added to")?;
            let mut new = toml_edit::Table::new();
            new.insert("name", toml_edit::value(name.as_str()));
            new.insert("kind", toml_edit::value(if preset.kind == ProviderKind::Anthropic { "anthropic" } else { "openai" }));
            new.insert("base_url", toml_edit::value(preset.base_url.as_str()));
            if !preset.key {
                new.insert("key", toml_edit::value(false));
            }
            list.push(new);
            Ok(())
        })?;
        Ok((c, name))
    }

    /// Removes a provider; the assistant goes back to Claude Code if it used it. Its key is the
    /// caller's to delete from the keyring.
    pub fn remove_provider(dirs: &Dirs, name: &str) -> Result<Config> {
        let known = Self::load(dirs)?;
        Self::edit(dirs, |file| {
            let list = file.get_mut("providers").and_then(|i| i.as_array_of_tables_mut()).with_context(|| format!("no provider named '{name}'"))?;
            let at = list.iter().position(|t| t.get("name").and_then(|n| n.as_str()) == Some(name)).with_context(|| format!("no provider named '{name}'"))?;
            list.remove(at);
            if list.is_empty() {
                file.remove("providers");
            }
            if known.assistant.backend == name {
                set(file.as_table_mut(), &["assistant", "backend"], None)?;
                set(file.as_table_mut(), &["assistant", "model"], None)?;
            }
            // Claude Code translates again, with its own model as it was.
            if known.translation.provider == name {
                for key in ["provider", "provider_model", "price_in", "price_out"] {
                    set(file.as_table_mut(), &["translation", key], None)?;
                }
            }
            Ok(())
        })
    }

    /// Changes where a provider is reached.
    pub fn set_provider_address(dirs: &Dirs, name: &str, base_url: &str) -> Result<Config> {
        let url = base_url.trim();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            bail!("an address begins with https:// (or http:// for a server on this computer)");
        }
        Self::edit(dirs, |file| {
            let list = file.get_mut("providers").and_then(|i| i.as_array_of_tables_mut()).with_context(|| format!("no provider named '{name}'"))?;
            let t = list.iter_mut().find(|t| t.get("name").and_then(|n| n.as_str()) == Some(name)).with_context(|| format!("no provider named '{name}'"))?;
            t.insert("base_url", toml_edit::value(url));
            Ok(())
        })
    }

    pub fn remove_profile(dirs: &Dirs, name: &str) -> Result<Config> {
        let known = Self::load(dirs)?;
        Self::edit(dirs, |file| {
            let list = file.get_mut("claude_profiles").and_then(|i| i.as_array_of_tables_mut());
            let list = list.with_context(|| format!("no profile named '{name}'"))?;
            let at = list.iter().position(|t| t.get("name").and_then(|n| n.as_str()) == Some(name)).with_context(|| format!("no profile named '{name}'"))?;
            list.remove(at);
            if list.is_empty() {
                file.remove("claude_profiles");
            }
            if known.translation.profile == name {
                set(file.as_table_mut(), &["translation", "profile"], None)?;
            }
            Ok(())
        })
    }

    fn edit(dirs: &Dirs, change: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>) -> Result<Config> {
        let path = Self::path(dirs);
        let old = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!("schema = {SCHEMA}\n"),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let edit = || -> Result<(String, Config)> {
            let mut file: toml_edit::DocumentMut = old.parse()?;
            change(&mut file)?;
            let new = file.to_string();
            let config = Self::parse(&new)?;
            Ok((new, config))
        };
        // A mistake in the file is told as such; what is wrong with the change speaks for itself.
        Self::parse(&old).with_context(|| format!("the settings are not changed, {} has a mistake", path.display()))?;
        let (new, config) = edit()?;
        if new != old {
            write(dirs, &new)?;
        }
        Ok(config)
    }

    /// The profile used for translation, if one is selected.
    pub fn translation_profile(&self) -> Result<Option<&ClaudeProfile>> {
        let name = &self.translation.profile;
        if name.is_empty() {
            return Ok(None);
        }
        let found = self.claude_profiles.iter().find(|p| p.name == *name);
        found.map(Some).with_context(|| format!("Claude profile '{name}' is selected but not defined"))
    }
}

fn write(dirs: &Dirs, text: &str) -> Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(&dirs.config)?;
    // Written aside and then swapped, so that a crash never leaves half a file. A link, as
    // people who keep their settings elsewhere use, stays one.
    let path = Config::path(dirs);
    let path = path.canonicalize().unwrap_or(path);
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(&dirs.config))?;
    tmp.write_all(text.as_bytes())?;
    tmp.persist(path)?;
    Ok(())
}

fn set(table: &mut dyn toml_edit::TableLike, place: &[&str], value: Option<toml_edit::Value>) -> Result<()> {
    let (first, rest) = place.split_first().context("no setting named")?;
    if !rest.is_empty() {
        if table.get(first).is_none() {
            if value.is_none() {
                return Ok(());
            }
            table.insert(first, toml_edit::table());
        }
        let inner = table.get_mut(first).and_then(|i| i.as_table_like_mut()).with_context(|| format!("'{first}' is not a group of settings"))?;
        return set(inner, rest, value);
    }
    match (value, table.get_mut(first).and_then(|i| i.as_value_mut())) {
        (Some(mut new), Some(old)) => {
            // The remark behind a value belongs to it.
            *new.decor_mut() = old.decor().clone();
            *old = new;
        }
        (Some(new), None) => drop(table.insert(first, toml_edit::value(new))),
        (None, _) => drop(table.remove(first)),
    }
    Ok(())
}

/// The folder and the first part of the name of the sockets where open windows of Anuvox listen
/// for films opened elsewhere (FR-PLAY-035): named after the data folder, so that an Anuvox with
/// other data is never mistaken for one of them.
fn window_names(dirs: &Dirs) -> Option<(PathBuf, String)> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|d| d.is_dir())?;
    let name = blake3::hash(dirs.data.as_os_str().as_encoded_bytes()).to_hex();
    Some((runtime, format!("anuvox-{}", &name[..16])))
}

/// Where the window of this process listens.
pub fn window_socket(dirs: &Dirs) -> Option<PathBuf> {
    window_names(dirs).map(|(folder, name)| folder.join(format!("{name}-{}.sock", std::process::id())))
}

/// The sockets of all windows with this data, the newest first. One can be left over from an
/// Anuvox that was killed. Up to version 0.1.11 the name had no number of the process.
pub fn window_sockets(dirs: &Dirs) -> Vec<PathBuf> {
    let Some((folder, name)) = window_names(dirs) else { return vec![] };
    let ours = |f: &std::fs::DirEntry| f.file_name().to_str().is_some_and(|f| f.starts_with(&name) && f.ends_with(".sock"));
    let mut found: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(ours).collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.metadata().and_then(|m| m.modified()).ok()));
    found.into_iter().map(|f| f.path()).collect()
}

/// Whether a window of Anuvox with this data is open.
pub fn window_open(dirs: &Dirs) -> bool {
    #[cfg(unix)]
    {
        window_sockets(dirs).iter().any(|s| std::os::unix::net::UnixStream::connect(s).is_ok())
    }
    #[cfg(not(unix))]
    {
        let _ = dirs;
        false
    }
}

/// "Local only" is on, and an engine off this computer was wanted. Only the settings end it.
#[derive(Debug)]
pub struct LocalOnly(pub String);

impl std::fmt::Display for LocalOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}, and \"local only\" is on in the settings", self.0)
    }
}

impl std::error::Error for LocalOnly {}

/// A model file: full paths as they are, names relative to the models directory.
pub fn model(dirs: &Dirs, file: &Path) -> Result<PathBuf> {
    let path = if file.is_absolute() { file.to_path_buf() } else { dirs.data.join("models").join(file) };
    if !path.is_file() {
        bail!("model file is missing: {} (Settings, Models downloads it, or `anuvox models`)", path.display());
    }
    Ok(path)
}

/// Finds a program as a real file on the PATH. Shell aliases do not exist for us.
pub fn program(name: &Path) -> Result<PathBuf> {
    if name.components().count() > 1 {
        return if name.is_file() { Ok(name.into()) } else { bail!("program not found: {}", name.display()) };
    }
    let file = name.with_extension(std::env::consts::EXE_EXTENSION);
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
        .or_else(|| beside_anuvox(&file))
        .with_context(|| format!("program not found on the PATH: {}", file.display()))
}

/// Programs that come with Anuvox are kept in `lib/anuvox` beside the folder of Anuvox's own
/// programs, wherever it is installed (`/usr/bin` and `/usr/lib/anuvox`, say).
fn beside_anuvox(file: &Path) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    // On Windows everything lies in one folder.
    let beside = exe.parent()?.join(file);
    if cfg!(windows) && beside.is_file() {
        return Some(beside);
    }
    let found = exe.parent()?.parent()?.join("lib").join("anuvox").join(file);
    found.is_file().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_survive_a_round_trip_and_partial_files_work() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert_eq!(Config::parse(&text).unwrap().omnivoice.steps, 16);
        let c = Config::parse("[dub]\noffset_ms = -80\n").unwrap();
        assert_eq!((c.dub.offset_ms, c.dub.max_rate), (-80, 1.25));
    }

    #[test]
    fn a_new_voice_engine_needs_only_settings() {
        let c =
            Config::parse("[voice_engines.next]\nprogram = \"next-tts\"\nargs = [\"--lang\", \"{lang}\", \"{voice}\"]\n[voices.bn]\nengine = \"next\"\nvoice = \"ria\"").unwrap();
        assert_eq!(c.voice_engines["next"].args.len(), 3);
        assert_eq!(c.voices["bn"].engine, "next");
    }

    #[test]
    fn settings_from_m1_still_open() {
        let c = Config::parse(include_str!("../tests/config-m1.toml")).unwrap();
        assert_eq!((c.translation.profile.as_str(), c.voices.len(), c.player.resume), ("work", 3, true));
    }

    #[test]
    fn changes_one_setting_and_leaves_the_rest_alone() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        let dirs = Dirs { config: at("c"), data: at("d"), cache: at("k") };
        // Without a file: only what was changed is written.
        let c = Config::change(&dirs, &[(&["player", "resume"], Some(false.into()))]).unwrap();
        assert!(!c.player.resume);
        assert_eq!(std::fs::read_to_string(Config::path(&dirs)).unwrap(), "schema = 1\n\n[player]\nresume = false\n");

        let m1 = include_str!("../tests/config-m1.toml");
        let text = format!("# my own notes\n{m1}\n[player]\nwheel = \"seek\" # like my old player\n");
        std::fs::write(Config::path(&dirs), &text).unwrap();
        let c = Config::change(&dirs, &[(&["player", "wheel"], Some("nothing".into())), (&["shortcuts", "b"], Some("none".into()))]).unwrap();
        assert_eq!((c.player.wheel, c.translation.profile.as_str(), c.shortcuts.len()), (Wheel::Nothing, "work", 1));
        let expected = text.replace("\"seek\" #", "\"nothing\" #") + "\n[shortcuts]\nb = \"none\"\n";
        assert_eq!(std::fs::read_to_string(Config::path(&dirs)).unwrap(), expected);
        // Back to normal, and for something that was never set nothing happens at all.
        let c = Config::change(&dirs, &[(&["player", "wheel"], None), (&["nowhere", "x"], None)]).unwrap();
        assert_eq!(c.player.wheel, Wheel::Volume);
        assert!(std::fs::read_to_string(Config::path(&dirs)).unwrap().contains("[player]\n\n[shortcuts]"));
    }

    #[test]
    fn profiles_come_and_go_and_the_rest_of_the_file_stays() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        let dirs = Dirs { config: at("c"), data: at("d"), cache: at("k") };
        let folders = ["one", "two"].map(|n| {
            std::fs::create_dir(at(n)).unwrap();
            at(n).canonicalize().unwrap()
        });
        std::fs::create_dir(&dirs.config).unwrap();
        let before = "# mine\nschema = 1\n\n[translation]\nmodel = \"opus\" # better\n";
        std::fs::write(Config::path(&dirs), before).unwrap();
        let c = Config::add_profile(&dirs, "work", &folders[0]).unwrap();
        assert_eq!((c.translation.profile.as_str(), &c.claude_profiles[0].config_dir), ("work", &folders[0]), "the first one is used");
        let c = Config::add_profile(&dirs, "home", &folders[1]).unwrap();
        assert_eq!((c.translation.profile.as_str(), c.claude_profiles.len()), ("work", 2));
        for (name, folder, why) in [("work", &at("k"), "no folder"), ("home", &at("."), "already exists"), ("again", &folders[1], "already there as 'home'")] {
            let e = format!("{:#}", Config::add_profile(&dirs, name, folder).unwrap_err());
            assert!(e.contains(why), "{e}");
        }
        assert!(Config::remove_profile(&dirs, "nobody").unwrap_err().to_string().contains("nobody"));
        let c = Config::remove_profile(&dirs, "work").unwrap();
        assert_eq!((c.translation.profile.as_str(), c.claude_profiles[0].name.as_str()), ("", "home"));
        Config::remove_profile(&dirs, "home").unwrap();
        assert_eq!(std::fs::read_to_string(Config::path(&dirs)).unwrap(), before);
    }

    #[test]
    fn one_own_voice_leaves_the_others_as_they_are() {
        let c = Config::parse("[voices.bn]\nvoice = \"male, middle-aged, low pitch\"\n").unwrap();
        assert_eq!((c.voices.len(), c.voices["bn"].engine.as_str(), c.voices["hi"].voice.as_str()), (3, "omnivoice", "female, young adult, moderate pitch"));
    }

    #[test]
    fn a_file_with_a_mistake_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        let dirs = Dirs { config: at("c"), data: at("d"), cache: at("k") };
        std::fs::create_dir_all(&dirs.config).unwrap();
        for broken in ["[player\nresume = true", "typo = 1\n"] {
            std::fs::write(Config::path(&dirs), broken).unwrap();
            let why = Config::change(&dirs, &[(&["player", "resume"], Some(false.into()))]).unwrap_err();
            assert!(why.to_string().contains("not changed"), "{why}");
            assert_eq!(std::fs::read_to_string(Config::path(&dirs)).unwrap(), broken);
        }
        std::fs::write(Config::path(&dirs), "schema = 1\n").unwrap();
        assert!(Config::change(&dirs, &[(&["dub", "max_rate"], Some(9.0.into()))]).is_err(), "nor is a wrong value accepted");
        assert_eq!(std::fs::read_to_string(Config::path(&dirs)).unwrap(), "schema = 1\n");
    }

    #[test]
    fn bad_settings_are_refused_with_a_reason() {
        assert!(Config::parse("schema = 99").unwrap_err().to_string().contains("newer"));
        assert!(Config::parse("[dub]\nmax_rate = 9.0").is_err());
        assert!(Config::parse("typo = 1").is_err());
    }

    #[test]
    fn a_selected_profile_must_exist() {
        let mut c = Config::default();
        assert!(c.translation_profile().unwrap().is_none());
        c.translation.profile = "work".into();
        assert!(c.translation_profile().is_err());
        c.claude_profiles.push(ClaudeProfile { name: "work".into(), config_dir: "/x".into(), binary: None });
        assert_eq!(c.translation_profile().unwrap().unwrap().config_dir, PathBuf::from("/x"));
    }

    #[test]
    fn providers_are_added_named_moved_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        let dirs = Dirs { config: at("c"), data: at("d"), cache: at("k") };
        let (c, first) = Config::add_provider(&dirs, &provider_presets()[1]).unwrap();
        let (c2, second) = Config::add_provider(&dirs, &provider_presets()[1]).unwrap();
        assert_eq!((first.as_str(), second.as_str(), c.providers.len(), c2.providers.len()), ("OpenAI", "OpenAI 2", 1, 2));
        Config::change(&dirs, &[(&["assistant", "backend"], Some("OpenAI 2".into())), (&["assistant", "model"], Some("m".into()))]).unwrap();
        // The same provider translates, with a model of its own; Claude Code's stays as chosen.
        Config::change(&dirs, &[(&["translation", "model"], Some("mine".into()))]).unwrap();
        Config::change(&dirs, &[(&["translation", "provider"], Some("OpenAI 2".into())), (&["translation", "provider_model"], Some("t".into()))]).unwrap();
        let c = Config::set_provider_address(&dirs, "OpenAI 2", "http://127.0.0.1:9/v1").unwrap();
        assert_eq!(c.providers[1].base_url, "http://127.0.0.1:9/v1");
        assert!(Config::set_provider_address(&dirs, "OpenAI 2", "file:///etc").is_err());
        let c = Config::remove_provider(&dirs, "OpenAI 2").unwrap();
        assert_eq!((c.providers.len(), c.assistant.backend.as_str(), c.assistant.model.as_str()), (1, "", ""), "back to Claude Code");
        assert_eq!(
            (c.translation.provider.as_str(), c.translation.provider_model.as_str(), c.translation.model.as_str()),
            ("", "", "mine"),
            "Claude Code translates, with its own model as it was"
        );
        assert!(!std::fs::read_to_string(Config::path(&dirs)).unwrap().contains("sk-"), "no key in the file");
        let presets = provider_presets();
        assert!(presets.len() >= 6 && presets.iter().any(|p| p.kind == ProviderKind::Anthropic) && presets.iter().any(|p| !p.key), "{presets:?}");
    }

    #[test]
    fn the_model_on_this_computer_is_always_there_and_local_only_allows_nothing_else() {
        let c = Config::parse("schema = 1\n[[providers]]\nname = \"Ollama\"\nbase_url = \"http://localhost:11434/v1\"\nkey = false\n[[providers]]\nname = \"OpenAI\"\nbase_url = \"https://api.openai.com/v1\"\n").unwrap();
        let names: Vec<String> = c.services().into_iter().map(|p| p.name).collect();
        assert_eq!(names, [THIS_COMPUTER, "Ollama", "OpenAI"]);
        assert_eq!(c.service(THIS_COMPUTER).map(|p| p.kind), Some(ProviderKind::Local));
        // Off, anything may be used.
        assert!(c.may_use(None).is_ok() && c.may_use(c.service("OpenAI").as_ref()).is_ok());
        let mut c = c;
        c.privacy.local_only = true;
        let e = c.may_use(None).unwrap_err();
        assert!(e.is::<LocalOnly>() && e.to_string().contains("Claude Code") && e.to_string().contains("local only"), "{e}");
        assert!(c.may_use(c.service("OpenAI").as_ref()).unwrap_err().is::<LocalOnly>());
        assert!(c.may_use(c.service("Ollama").as_ref()).is_ok() && c.may_use(c.service(THIS_COMPUTER).as_ref()).is_ok());
        // Nobody else may take its name or kind.
        for bad in ["name = \"This computer\"\nbase_url = \"https://x\"", "name = \"Mine\"\nkind = \"local\"\nbase_url = \"\""] {
            let e = Config::parse(&format!("schema = 1\n[[providers]]\n{bad}\n")).unwrap_err();
            assert!(e.to_string().contains("always there"), "{e}");
        }
        assert_eq!(Config::default().local_model.context, 8192);
    }

    #[test]
    fn an_address_on_this_computer_is_told_apart_from_one_that_only_looks_like_it() {
        for yes in ["http://localhost:11434/v1", "http://127.0.0.1/v1", "http://127.1.2.3:8080", "http://[::1]:8080/v1", "https://localhost/v1"] {
            assert!(loopback(yes), "{yes}");
        }
        for no in [
            "http://localhost.example.com/v1",
            "http://127.0.0.1.example.com",
            "http://user@evil.com",
            "https://api.openai.com/v1",
            "http://10.0.0.1",
            "localhost:80",
            "http://127.0.0.1@evil.com",
            "http://far\\@localhost/v1",
            "file://localhost/etc",
        ] {
            assert!(!loopback(no), "{no}");
        }
        assert!(loopback("http://evil.com@127.0.0.1/"), "the host is what comes after the @");
    }

    #[test]
    fn a_reset_keeps_accounts_and_can_be_undone() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = Dirs { config: dir.path().join("c"), data: dir.path().join("d"), cache: dir.path().join("k") };
        assert!(Config::reset(&dirs).is_ok() && !Config::path(&dirs).exists(), "nothing to reset");
        let folder = dir.path().join("work");
        std::fs::create_dir_all(&folder).unwrap();
        Config::add_profile(&dirs, "work", &folder).unwrap();
        Config::add_provider(&dirs, &provider_presets()[0]).unwrap();
        Config::change(&dirs, &[(&["player", "resume"], Some(false.into())), (&["dub", "duck_level"], Some(0.5.into())), (&["shortcuts", "m"], Some("none".into()))]).unwrap();
        let before = std::fs::read_to_string(Config::path(&dirs)).unwrap();
        let c = Config::reset(&dirs).unwrap();
        assert_eq!((c.player == PlayerConfig::default(), c.dub == DubConfig::default(), c.shortcuts.len()), (true, true, 0));
        assert_eq!((c.claude_profiles.len(), c.providers.len(), c.translation.profile.as_str()), (1, 1, "work"), "accounts are no choices");
        assert!(!Config::undo_reset(&dirs).unwrap().player.resume);
        assert_eq!(std::fs::read_to_string(Config::path(&dirs)).unwrap(), before);
        assert!(Config::undo_reset(&dirs).is_err(), "only once");
        // A file with a mistake is made good again, and kept to be looked at.
        std::fs::write(Config::path(&dirs), "player = 3").unwrap();
        assert!(Config::reset(&dirs).unwrap().player.resume);
        assert_eq!(std::fs::read_to_string(Config::before_reset(&dirs)).unwrap(), "player = 3");
    }
}
