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
    /// Further voice engines by name: any program that speaks one line of text at a time.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub voice_engines: BTreeMap<String, VoiceEngine>,
    /// Voice per target language code.
    pub voices: BTreeMap<String, Voice>,
    pub dub: DubConfig,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TranslationConfig {
    pub model: String,
    pub effort: String,
    /// Name of a Claude profile; empty uses Claude Code's own default location.
    pub profile: String,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DubConfig {
    /// Fastest a line may be spoken to fit its time.
    pub max_rate: f64,
    /// Loudness of the original while a dubbed line speaks, 0.0 to 1.0.
    pub duck_level: f32,
    /// Plays the dub earlier (negative) or later, for outputs with their own delay.
    pub offset_ms: i32,
}

impl Default for Config {
    fn default() -> Self {
        let voice = |v: &str| Voice { engine: "omnivoice".into(), voice: v.into(), seed: seed() };
        let female = "female, young adult, moderate pitch";
        Config {
            schema: SCHEMA,
            asr: AsrConfig::default(),
            translation: TranslationConfig::default(),
            claude_profiles: vec![],
            omnivoice: OmniVoiceConfig::default(),
            voice_engines: BTreeMap::new(),
            voices: crate::lang::TARGETS.iter().map(|l| (l.code.to_string(), voice(female))).collect(),
            dub: DubConfig::default(),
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

impl Default for TranslationConfig {
    fn default() -> Self {
        TranslationConfig { model: "sonnet".into(), effort: "low".into(), profile: String::new() }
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
        DubConfig { max_rate: 1.25, duck_level: 0.15, offset_ms: 0 }
    }
}

impl Config {
    pub fn path(dirs: &Dirs) -> PathBuf {
        dirs.config.join("config.toml")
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
        if !(1.0..=2.0).contains(&c.dub.max_rate) {
            bail!("dub.max_rate must be between 1.0 and 2.0");
        }
        if !(0.0..=1.0).contains(&c.dub.duck_level) {
            bail!("dub.duck_level must be between 0.0 and 1.0");
        }
        Ok(c)
    }

    pub fn save(&self, dirs: &Dirs) -> Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&dirs.config)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&dirs.config)?;
        tmp.write_all(toml::to_string_pretty(self)?.as_bytes())?;
        tmp.persist(Self::path(dirs))?;
        Ok(())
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

/// A model file: full paths as they are, names relative to the models directory.
pub fn model(dirs: &Dirs, file: &Path) -> Result<PathBuf> {
    let path = if file.is_absolute() { file.to_path_buf() } else { dirs.data.join("models").join(file) };
    if !path.is_file() {
        bail!("model file is missing: {}", path.display());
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
        .with_context(|| format!("program not found on the PATH: {}", file.display()))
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
}
