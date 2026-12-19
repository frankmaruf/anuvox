//! The engines as the settings name them.

use anuvox_core::{
    config::{self, ClaudeProfile, Config, Dirs, Provider, ProviderKind, Voice},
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
use anuvox_llm::{api_translator::ApiTranslator, claude_code::ClaudeCode, local_server::LocalSpec};
use anyhow::{Context, Result, bail};
use std::path::Path;

/// Claude Code, to translate or to answer: refused while "local only" is on.
pub fn claude(config: &Config, profile: Option<&ClaudeProfile>) -> Result<ClaudeCode> {
    config.may_use(None)?;
    claude_code(config, profile)
}

/// Claude Code, for its login only: asking who is logged in sends nothing of a film.
pub fn claude_code(config: &Config, profile: Option<&ClaudeProfile>) -> Result<ClaudeCode> {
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
    if !p.base_url.starts_with("http://") || config::loopback(&p.base_url) {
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
    let p = config.service(&t.provider).with_context(|| format!("the provider '{}', which translates, is not in the settings", t.provider))?;
    config.may_use(Some(&p))?;
    if t.provider_model.trim().is_empty() {
        bail!("choose a model for {} to translate with", p.name);
    }
    if p.key {
        unencrypted(&p)?;
    }
    Ok(p)
}

/// The model on this computer with this model file, ready to be started when it is needed.
pub fn local_spec(dirs: &Dirs, config: &Config, model: &str) -> Result<LocalSpec> {
    let l = &config.local_model;
    if model.trim().is_empty() {
        bail!("choose a model on this computer: Settings, Models has some to download");
    }
    let own = dirs.data.join("bin").join(&l.program).with_extension(std::env::consts::EXE_EXTENSION);
    let program = config::program(&l.program)
        .or_else(|e| if own.is_file() { Ok(own) } else { Err(e) })
        .context("the model on this computer needs llama.cpp's server (llama-server, in the package llama.cpp-tools)")?;
    let file = config::model(dirs, Path::new(model.trim()))?;
    let mut spec = LocalSpec::new(program, l, file, dirs.cache.join("local-model.log"));
    spec.args.extend(anuvox_core::models::server_args(dirs, &spec.model));
    Ok(spec)
}

/// The provider that translates, with its key from the keyring.
pub fn api_translator(dirs: &Dirs, config: &Config, secrets: &dyn Secrets, target: Lang) -> Result<ApiTranslator> {
    let p = translating_provider(config)?;
    if p.kind == ProviderKind::Local {
        return Ok(ApiTranslator::local(local_spec(dirs, config, &config.translation.provider_model)?, &config.local_model, target));
    }
    let key = if p.key {
        let found = secrets.get(&provider_key(&p.name)).map_err(|e| NoKey(format!("{e:#}")))?;
        Some(found.ok_or_else(|| NoKey(format!("{} has no key yet: enter it in the settings", p.name)))?)
    } else {
        None
    };
    let t = &config.translation;
    Ok(ApiTranslator::new(p, key, t.provider_model.clone(), t.effort.clone(), target)?.with_costs(t.price_in, t.price_out, t.spend_cap, anuvox_llm::spending::session()))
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
