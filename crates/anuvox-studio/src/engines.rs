//! The engines as the settings name them.

use anuvox_core::{
    config::{self, ClaudeProfile, Config, Dirs, Provider, Voice},
    engine::Tts,
    lang::Lang,
    secrets::{Secrets, provider_key},
};
use anuvox_engines::{
    espeak::Espeak,
    speakers::SpeakerPrints,
    voice::{OmniVoice, VoiceProgram},
    whisper::Whisper,
};
use anuvox_llm::{api_translator::ApiTranslator, claude_code::ClaudeCode};
use anyhow::{Context, Result, bail};
use std::path::Path;

pub fn claude(config: &Config, profile: Option<&ClaudeProfile>) -> Result<ClaudeCode> {
    let binary = profile.and_then(|p| p.binary.clone()).unwrap_or_else(|| "claude".into());
    Ok(ClaudeCode {
        binary: config::program(&binary).context("translation needs Claude Code")?,
        config_dir: profile.map(|p| p.config_dir.clone()),
        model: config.translation.model.clone(),
        effort: config.translation.effort.clone(),
    })
}

/// A key is never sent unencrypted off this computer: only `https://`, or `http://` to this
/// computer itself.
pub(crate) fn unencrypted(p: &Provider) -> Result<()> {
    let Some(rest) = p.base_url.strip_prefix("http://") else { return Ok(()) };
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    let host = host.rsplit_once(':').filter(|(h, port)| !h.is_empty() && port.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
    if matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.starts_with("127.") {
        return Ok(());
    }
    bail!("{} would get the key without encryption ({}): its address must begin with https://", p.name, p.base_url)
}

/// A provider's key cannot be had now. Entering it does not change the settings file, so this
/// is no failure that only the settings can end.
#[derive(Debug)]
pub struct NoKey(pub String);

impl std::fmt::Display for NoKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoKey {}

/// The provider that translates, as the settings name it (FR-AI-006), without its key.
pub fn translating_provider(config: &Config) -> Result<Provider> {
    let t = &config.translation;
    let p = config.providers.iter().find(|p| p.name == t.provider).with_context(|| format!("the provider '{}', which translates, is not in the settings", t.provider))?;
    if t.provider_model.trim().is_empty() {
        bail!("choose a model for {} to translate with", p.name);
    }
    if p.key {
        unencrypted(p)?;
    }
    Ok(p.clone())
}

/// The provider that translates, with its key from the keyring.
pub fn api_translator(config: &Config, secrets: &dyn Secrets, target: Lang) -> Result<ApiTranslator> {
    let p = translating_provider(config)?;
    let key = if p.key {
        let found = secrets.get(&provider_key(&p.name)).map_err(|e| NoKey(format!("{e:#}")))?;
        Some(found.ok_or_else(|| NoKey(format!("{} has no key yet: enter it in the settings", p.name)))?)
    } else {
        None
    };
    ApiTranslator::new(p, key, config.translation.provider_model.clone(), config.translation.effort.clone(), target)
}

/// What tells speakers apart, if it is wanted and there.
/// What tells speakers apart, if it is there. Whether a dub uses it is for the dub to say:
/// one that was begun with it goes on with it, also when the setting is off now.
pub fn prints(dirs: &Dirs, config: &Config) -> Option<SpeakerPrints> {
    let s = &config.speakers;
    // Also where Anuvox keeps programs of its own, for a start without the user's PATH.
    let own = dirs.data.join("bin").join(&s.program).with_extension(std::env::consts::EXE_EXTENSION);
    let program = config::program(&s.program).or_else(|e| if own.is_file() { Ok(own) } else { Err(e) });
    let found = program.and_then(|program| Ok(SpeakerPrints { program, model: config::model(dirs, &s.model)? }));
    found.map_err(|e| tracing::info!("one voice speaks everybody: {e:#}")).ok()
}

pub fn recognizer(dirs: &Dirs, config: &Config) -> Result<Whisper> {
    let a = &config.asr;
    Ok(Whisper {
        cli: config::program(&a.whisper_cli).context("speech recognition needs whisper.cpp")?,
        vad_tool: config::program(&a.vad_tool).context("speech recognition needs whisper.cpp")?,
        model: config::model(dirs, &a.model)?,
        vad_model: config::model(dirs, &a.vad_model)?,
        gpu: a.gpu,
    })
}

pub fn voice(dirs: &Dirs, config: &Config, target: Lang) -> Result<Box<dyn Tts>> {
    let Voice { engine, voice, seed } = config.voices.get(target.code).with_context(|| format!("no voice is set for {}", target.name))?.clone();
    let o = &config.omnivoice;
    Ok(match engine.as_str() {
        "omnivoice" => Box::new(VoiceProgram::from(OmniVoice {
            program: config::program(&o.program).context("the OmniVoice engine is not set up (omnivoice.program in the settings)")?,
            model: config::model(dirs, &o.model)?,
            codec: config::model(dirs, &o.codec)?,
            device: o.device.clone(),
            steps: o.steps,
            voice,
            seed,
        })),
        "espeak" => Box::new(Espeak { program: config::program(Path::new("espeak-ng"))? }),
        other => {
            let Some(e) = config.voice_engines.get(other) else {
                let known: Vec<&str> = ["omnivoice", "espeak"].into_iter().chain(config.voice_engines.keys().map(String::as_str)).collect();
                bail!("unknown voice engine '{other}'. Available: {}", known.join(", "))
            };
            let models = dirs.data.join("models").to_string_lossy().into_owned();
            let fill = |a: &String| a.replace("{voice}", &voice).replace("{seed}", &seed.to_string()).replace("{models}", &models);
            let args: Vec<String> = e.args.iter().map(fill).collect();
            Box::new(VoiceProgram { program: config::program(&e.program)?, id: format!("{other}:{}", args.join(" ")), args, omnivoice: None })
        }
    })
}
