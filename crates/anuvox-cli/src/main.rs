//! The command line: prepare a dub, play it, export it.

use anuvox_core::{
    cache::Cache,
    config::{self, ClaudeProfile, Config, Dirs, Voice},
    engine::Tts,
    lang::{self, Lang},
    library::Library,
    media::Media,
    mix::{Clip, Mixer},
    prepare::{Dub, Engines, Options, prepare, transcript},
    srt,
};
use anuvox_engines::{
    espeak::Espeak,
    voice::{OmniVoice, VoiceProgram},
    whisper::Whisper,
};
use anuvox_llm::claude_code::{ClaudeCode, ClaudeTranslator};
use anuvox_player::{
    control::{Command, Sound, Status, default_shortcuts, read_shortcuts},
    controller::{Controller, Settings},
    ipc::MpvProcess,
    transport::Transport,
};
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    time::Instant,
};

/// Listen to a video in your own language.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Make a dub of a local file, to watch later without waiting
    Prepare {
        file: PathBuf,
        /// Language to dub into: en, hi or bn
        #[arg(long)]
        to: String,
        /// Spoken language of the file (detected when not given)
        #[arg(long)]
        from: Option<String>,
        /// Also write a copy of the file with the dub as a second audio track
        #[arg(long)]
        mux: bool,
        /// Where to write that copy (default: next to the original, as .anuvox.mkv)
        #[arg(long, requires = "mux")]
        output: Option<PathBuf>,
    },
    /// Only recognize the speech, and print it as SRT
    Transcribe {
        file: PathBuf,
        /// Spoken language of the file (detected when not given)
        #[arg(long)]
        from: Option<String>,
    },
    /// Play files, folders or links, with their dub if there is one. Without a name: go on
    /// with what was open last time
    Play {
        items: Vec<String>,
        /// Start with this dub (a language, or "original")
        #[arg(long)]
        to: Option<String>,
        /// A dub by its number from `anuvox dubs`
        #[arg(long)]
        dub: Option<i64>,
        /// Audio output, as named by mpv
        #[arg(long)]
        audio_device: Option<String>,
        /// Extra option for mpv, for example --mpv=--fullscreen
        #[arg(long = "mpv", allow_hyphen_values = true)]
        mpv: Vec<String>,
    },
    /// Show what was played, newest first
    History {
        /// Forget it, with the open queue and all positions
        #[arg(long)]
        clear: bool,
    },
    /// Write the transcript and its translation as SRT files
    Export {
        file: PathBuf,
        #[arg(long)]
        to: Option<String>,
        /// A dub by its number from `anuvox dubs`
        #[arg(long)]
        dub: Option<i64>,
        /// Folder for the files (default: next to the original)
        #[arg(long)]
        folder: Option<PathBuf>,
    },
    /// List the dubs made for a file
    Dubs { file: PathBuf },
    /// Manage Claude Code profiles
    Profile {
        #[command(subcommand)]
        command: ProfileCmd,
    },
}

#[derive(Subcommand)]
enum ProfileCmd {
    /// Show all profiles and the account each one uses
    List,
    /// Add a profile by the location of its config folder
    Add { name: String, config_dir: PathBuf },
    /// Remove a profile from Anuvox (its folder is not touched)
    Remove { name: String },
    /// Choose the profile for translation; "default" uses Claude Code's own location
    Use { name: String },
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    // The sound library reports its own normal shutdown as an error.
    let filter = tracing_subscriber::EnvFilter::try_from_env("ANUVOX_LOG").unwrap_or_else(|_| "warn,pulseaudio=off".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).without_time().with_target(false).init();
    match run(Cli::parse().command).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("anuvox: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run(command: Cmd) -> Result<()> {
    let dirs = Dirs::system()?;
    let config = Config::load(&dirs)?;
    match command {
        Cmd::Prepare { file, to, from, mux, output } => prepare_file(&dirs, &config, &file, lang::target(&to)?, from, mux, output).await,
        Cmd::Transcribe { file, from } => {
            let mut progress = Progress::new();
            let (lang, lines) = transcript(&Media::open(&file)?, &open_cache(&dirs)?, &recognizer(&dirs, &config)?, from.as_deref(), &mut |s, d, t| progress.show(s, d, t)).await?;
            progress.close();
            eprintln!("Language: {lang}");
            print!("{}", srt::write(&lines));
            Ok(())
        }
        Cmd::Play { items, to, dub, audio_device, mpv } => play(&dirs, &config, items, to, dub, audio_device, mpv),
        Cmd::History { clear } => {
            let library = Library::open(&dirs.data.join("anuvox.db"))?;
            if clear {
                return library.clear_history();
            }
            for i in library.recent(30)? {
                let place = match i.resume_at() {
                    Some(at) => format!("at {}", clock(at)),
                    None if i.finished() => "finished".into(),
                    None => "just begun".into(),
                };
                println!("{:<12} {}  ({})", place, i.title, i.source);
            }
            Ok(())
        }
        Cmd::Export { file, to, dub, folder } => {
            let (media, dub) = find_dub(&dirs, &file, to.as_deref(), dub)?;
            let stem = media.path.file_stem().context("file has no name")?.to_string_lossy().into_owned();
            let folder = folder.unwrap_or_else(|| media.path.parent().unwrap_or(Path::new(".")).into());
            for (code, lines) in [(&dub.source, dub.original()), (&dub.target, dub.translated())] {
                let path = folder.join(format!("{stem}.{code}.srt"));
                let text = srt::write(&lines);
                // The transcript is the same for every target language, so it may be there already.
                if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
                    continue;
                }
                let mut f = std::fs::File::create_new(&path).with_context(|| format!("cannot create {} (existing files are not overwritten)", path.display()))?;
                f.write_all(text.as_bytes())?;
                println!("{}", path.display());
            }
            Ok(())
        }
        Cmd::Dubs { file } => {
            for d in open_cache(&dirs)?.dubs(&Media::open(&file)?.id)? {
                println!("{:>4}  {}  {} -> {}  {}", d.id, d.made, d.dub.source, d.dub.target, d.dub.made_with);
            }
            Ok(())
        }
        Cmd::Profile { command } => profiles(&dirs, config, command).await,
    }
}

fn open_cache(dirs: &Dirs) -> Result<Cache> {
    // Finished dubs are hours of work, so they do not live in the cache folder that systems clean up.
    Cache::open(&dirs.data.join("anuvox.db"), &dirs.data.join("clips"))
}

fn find_dub(dirs: &Dirs, file: &Path, to: Option<&str>, id: Option<i64>) -> Result<(Media, Dub)> {
    let media = Media::open(file)?;
    let dubs = open_cache(dirs)?.dubs(&media.id)?;
    let wanted = dubs.into_iter().find(|d| to.is_none_or(|t| d.dub.target == t) && id.is_none_or(|i| d.id == i));
    let hint = || format!("no such dub has been made for this file. See 'anuvox dubs', or run: anuvox prepare '{}' --to {}", file.display(), to.unwrap_or("bn"));
    Ok((media, wanted.with_context(hint)?.dub))
}

fn clock(t: f64) -> String {
    let t = t as u64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

fn play(dirs: &Dirs, config: &Config, items: Vec<String>, to: Option<String>, dub: Option<i64>, device: Option<String>, mut mpv: Vec<String>) -> Result<()> {
    if let Some(d) = device {
        mpv.push(format!("--audio-device={d}"));
    }
    mpv.push("--force-window=yes".into());
    let (shortcuts, mistakes) = read_shortcuts(&config.shortcuts, serde_json::to_value);
    mistakes.iter().for_each(|m| eprintln!("{m}"));
    let settings = Settings { player: config.player.clone(), dub: config.dub.clone(), show_notices: true, silent: false };
    let library = Library::open(&dirs.data.join("anuvox.db"))?;
    let mut mpv = MpvProcess::start(&mpv)?;
    for (option, value) in &config.player.mpv {
        if let Err(e) = mpv.set(option, value.as_str().into()) {
            eprintln!("the option '{option}' for mpv in the settings is wrong: {e:#}");
        }
    }
    let mut player = Controller::new(Box::new(mpv), library, open_cache(dirs)?, settings, Box::new(anuvox_player::system_output))?;
    for (key, command) in default_shortcuts() {
        player.bind(&key, Some(&command))?;
    }
    for (key, command) in shortcuts {
        player.bind(&key, command.as_ref())?;
    }
    match to.as_deref() {
        Some("original") => player.want_sound(Sound::Original),
        Some(l) => player.want_sound(Sound::Dub(l.into())),
        None => {}
    }
    if let Some(id) = dub {
        player.want_dub(id);
    }
    let (send, commands) = std::sync::mpsc::channel();
    if items.is_empty() {
        if !player.restore()? {
            bail!("nothing was open last time. Name a file, a folder or a link");
        }
    } else {
        send.send(Command::Open { items, add: false })?;
    }
    tokio::spawn(async move {
        tokio::signal::ctrl_c().await.ok();
        send.send(Command::Quit).ok();
    });
    let (mut title, mut told, mut played) = (String::new(), 0, false);
    tokio::task::block_in_place(|| {
        player.run(&commands, true, |s| {
            if s.title != title && !s.title.is_empty() {
                title.clone_from(&s.title);
                println!("{title}");
            }
            if let Some((n, text)) = s.notice.as_ref().filter(|n| n.0 != told) {
                told = *n;
                println!("  {text}");
            }
            played |= s.status == Status::Playing;
        })
    })?;
    if told > 0 && !played {
        bail!("nothing could be played");
    }
    Ok(())
}

fn claude(config: &Config, profile: Option<&ClaudeProfile>) -> Result<ClaudeCode> {
    let binary = profile.and_then(|p| p.binary.clone()).unwrap_or_else(|| "claude".into());
    Ok(ClaudeCode {
        binary: config::program(&binary).context("translation needs Claude Code")?,
        config_dir: profile.map(|p| p.config_dir.clone()),
        model: config.translation.model.clone(),
        effort: config.translation.effort.clone(),
    })
}

fn recognizer(dirs: &Dirs, config: &Config) -> Result<Whisper> {
    let a = &config.asr;
    Ok(Whisper {
        cli: config::program(&a.whisper_cli).context("speech recognition needs whisper.cpp")?,
        vad_tool: config::program(&a.vad_tool).context("speech recognition needs whisper.cpp")?,
        model: config::model(dirs, &a.model)?,
        vad_model: config::model(dirs, &a.vad_model)?,
        gpu: a.gpu,
    })
}

fn voice(dirs: &Dirs, config: &Config, target: Lang) -> Result<Box<dyn Tts>> {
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
            Box::new(VoiceProgram { program: config::program(&e.program)?, id: format!("{other}:{}", args.join(" ")), args })
        }
    })
}

/// One line that updates in place on a terminal, one line per stage elsewhere.
struct Progress {
    live: bool,
    stage: String,
    began: Instant,
}

impl Progress {
    fn new() -> Self {
        Progress { live: std::io::stderr().is_terminal(), stage: String::new(), began: Instant::now() }
    }

    fn show(&mut self, stage: &str, done: usize, total: usize) {
        let fresh = stage != self.stage;
        if fresh {
            self.close();
            self.stage = stage.into();
            self.began = Instant::now();
        }
        if self.live {
            eprint!("\r\x1b[K{stage}: {done}/{total}");
        } else if fresh {
            eprintln!("{stage} ({total})");
        }
    }
    fn close(&mut self) {
        if !self.stage.is_empty() {
            let time = self.began.elapsed().as_secs_f64();
            eprintln!("{}{}: done in {time:.1} s", if self.live { "\r\x1b[K" } else { "" }, self.stage);
        }
    }
}

async fn prepare_file(dirs: &Dirs, config: &Config, file: &Path, target: Lang, source: Option<String>, mux: bool, output: Option<PathBuf>) -> Result<()> {
    let media = Media::open(file)?;
    let copy = output.unwrap_or_else(|| media.dubbed_path());
    if mux && copy.exists() {
        bail!("{} already exists. Choose another name with --output", copy.display());
    }
    let mut cache = open_cache(dirs)?;
    let asr = recognizer(dirs, config)?;
    let tts = voice(dirs, config, target)?;
    let profile = config.translation_profile()?;
    let claude = claude(config, profile)?;
    let account = claude.account().await?;
    let name = profile.map_or("Claude Code default", |p| &p.name);
    if !account.logged_in {
        bail!("the Claude profile '{name}' is not logged in");
    }
    let plan = account.subscription_type.map(|p| format!(", {p} plan")).unwrap_or_default();
    eprintln!("Translation: {} through profile '{name}' ({}{plan})", claude.model, account.email.as_deref().unwrap_or("unknown account"));

    let mut translator = ClaudeTranslator::new(claude, target);
    let mut progress = Progress::new();
    let began = Instant::now();
    let opts = Options { target, source, max_rate: config.dub.max_rate };
    let engines = Engines { asr: &asr, translator: &mut translator, tts: tts.as_ref() };
    let result = prepare(&media, &mut cache, engines, &opts, &mut |s, d, t| progress.show(s, d, t)).await;
    progress.close();
    let dub = result?;
    summary(&media, &dub, began.elapsed().as_secs_f64());
    if translator.usage >= 0.8 {
        eprintln!("Note: this Claude profile has used {:.0}% of a usage window.", translator.usage * 100.0);
    }
    if mux {
        let mixer = Mixer::new(dub.clips(cache.clips())?.iter().map(|(at, a)| Clip::new(*at, a)).collect(), config.dub.duck_level);
        media.write_dubbed(&copy, target, mixer)?;
        println!("{}", copy.display());
    }
    Ok(())
}

fn summary(media: &Media, dub: &Dub, took: f64) {
    let spoken = dub.lines.iter().filter(|l| l.clip.is_some()).count();
    let faster = dub.lines.iter().filter(|l| l.rate > 1.001).count();
    let late: Vec<f64> = dub.lateness().filter(|l| *l > 0.3).collect();
    let speed = if took < 2.0 { "already prepared".into() } else { format!("{took:.0} s, {:.1}x real time", media.seconds / took) };
    println!("{}: {spoken} of {} lines dubbed ({} -> {}), {speed}", media.path.display(), dub.lines.len(), dub.source, dub.target);
    println!(
        "  {faster} lines spoken faster to fit, {} start more than 0.3 s late (latest {:.1} s); voice level {:+.1} dB",
        late.len(),
        late.iter().copied().fold(0.0, f64::max),
        20.0 * dub.gain.log10()
    );
}

async fn profiles(dirs: &Dirs, mut config: Config, command: ProfileCmd) -> Result<()> {
    match command {
        ProfileCmd::List => {
            let default = std::iter::once(None).chain(config.claude_profiles.iter().map(Some));
            for p in default {
                let name = p.map_or("default", |p| &p.name);
                let used = if config.translation.profile == p.map_or("", |p| &p.name) { "*" } else { " " };
                let account = match claude(&config, p)?.account().await {
                    Ok(a) if a.logged_in => a.email.unwrap_or_else(|| "logged in".into()),
                    Ok(_) => "not logged in".into(),
                    Err(e) => format!("{e:#}"),
                };
                println!("{used} {name}: {account}");
            }
            return Ok(());
        }
        ProfileCmd::Add { name, config_dir } => {
            if name == "default" || config.claude_profiles.iter().any(|p| p.name == name) {
                bail!("a profile named '{name}' already exists");
            }
            let config_dir = config_dir.canonicalize().with_context(|| format!("no folder at {}", config_dir.display()))?;
            config.claude_profiles.push(ClaudeProfile { name, config_dir, binary: None });
        }
        ProfileCmd::Remove { name } => {
            let before = config.claude_profiles.len();
            config.claude_profiles.retain(|p| p.name != name);
            if config.claude_profiles.len() == before {
                bail!("no profile named '{name}'");
            }
            if config.translation.profile == name {
                config.translation.profile.clear();
            }
        }
        ProfileCmd::Use { name } => {
            config.translation.profile = if name == "default" { String::new() } else { name };
            config.translation_profile()?;
        }
    }
    config.save(dirs)
}
