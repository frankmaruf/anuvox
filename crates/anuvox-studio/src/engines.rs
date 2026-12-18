//! The engines as the settings name them.

use anuvox_core::{
    config::{self, ClaudeProfile, Config, Dirs, Voice},
    engine::Tts,
    lang::Lang,
};
use anuvox_engines::{
    espeak::Espeak,
    speakers::SpeakerPrints,
    voice::{OmniVoice, VoiceProgram},
    whisper::Whisper,
};
use anuvox_llm::claude_code::ClaudeCode;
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
