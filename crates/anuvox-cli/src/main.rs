//! The command line: prepare a dub, play it, export it.

use anuvox_core::{
    cache::Cache,
    config::{Config, Dirs, THIS_COMPUTER},
    lang::{self, Lang},
    library::Library,
    media::Media,
    mix::{Clip, Mixer},
    models,
    prepare::{Dub, Engines, Options, Origin, prepare, transcript},
    srt,
    subtitles::{self, Pick},
};
use anuvox_llm::claude_code::ClaudeTranslator;
use anuvox_player::{
    control::{Command, Sound, Status, default_shortcuts, read_shortcuts},
    controller::{Controller, Settings},
    ipc::MpvProcess,
    transport::Transport,
};
use anuvox_studio::{
    Studio,
    engines::{api_translator, claude, prints, recognizer, voice},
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
        /// Sound track to dub from, counted from 1
        #[arg(long, default_value_t = 1)]
        track: usize,
        /// Where the words come from: "auto" (the film's subtitles when they fit it, otherwise
        /// listening), "off" (always listen), the number of a subtitle track of the file
        /// (counted from 1) or a subtitle file. Without it, as the settings say
        #[arg(long)]
        subtitles: Option<String>,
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
    /// Models to download: for hearing, speaking, telling speakers apart, and translating on this
    /// computer with no account and no internet
    Models {
        #[command(subcommand)]
        command: Option<ModelsCmd>,
    },
    /// Write everything of Anuvox into one file: settings, history, transcripts, translations,
    /// dubs and their sound. Keys stay in the system's keyring and are not in it
    Backup {
        file: PathBuf,
        /// Leave out the sound of the dubs; it is made again when a dub is played
        #[arg(long)]
        without_dub_sound: bool,
        /// Take the downloaded models along too
        #[arg(long)]
        with_models: bool,
    },
    /// Say what dubbing into a language needs and does not find
    Needs {
        #[arg(long, default_value = "bn")]
        to: String,
    },
    /// Put a backup in place, with Anuvox closed
    Restore {
        file: PathBuf,
        /// Settings and data that are here already are moved aside first, not lost
        #[arg(long)]
        replace: bool,
    },
}

#[derive(Subcommand)]
enum ModelsCmd {
    /// Show every model, its size, and whether it is downloaded and in use
    List,
    /// Download a model by its name from the list; a stopped download goes on where it stopped
    Download { id: String },
    /// Remove a downloaded model's files
    Remove { id: String },
    /// Use a downloaded model: for translating, the model on this computer then translates
    Use { id: String },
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
        Cmd::Prepare { file, to, from, track, subtitles, mux, output } => {
            let address = file.to_string_lossy().into_owned();
            let media = if anuvox_core::online::is_link(&address) {
                if mux {
                    bail!("a copy with the dub is made only of films on this computer");
                }
                fetch(&dirs, &config, &address, &to)?
            } else {
                Media::open(&file)?
            };
            if !(1..=media.audio_tracks).contains(&track) {
                bail!("{} has {} sound tracks", file.display(), media.audio_tracks);
            }
            let words = origin(&media, subtitles.as_deref(), config.dub.subtitles)?;
            prepare_file(&dirs, &config, media.with_track(track - 1), lang::target(&to)?, from, words, mux, output).await
        }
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
        Cmd::Models { command } => models(&dirs, &config, command.unwrap_or(ModelsCmd::List)).await,
        Cmd::Backup { file, without_dub_sound, with_models } => {
            let size = anuvox_core::backup::backup(&dirs, &file, anuvox_core::backup::Parts { dub_sound: !without_dub_sound, models: with_models })?;
            println!("Everything is in {} ({}). Keys are not: they stay in the system's keyring", file.display(), models::gigabytes(size));
            Ok(())
        }
        Cmd::Needs { to } => {
            let missing = anuvox_studio::missing(&dirs, &config, &to);
            if missing.is_empty() {
                println!("Everything that dubbing into {to} needs is there");
            } else {
                missing.iter().for_each(|m| println!("{m}"));
            }
            Ok(())
        }
        Cmd::Restore { file, replace } => {
            let r = anuvox_core::backup::restore(&dirs, &file, replace)?;
            if let Some(before) = r.before {
                println!("What was here before is in {}", before.display());
            }
            println!("Restored what {} backed up. Keys of services have to be entered again", r.made_by);
            Ok(())
        }
    }
}

/// A film from the internet, with its sound and subtitles fetched first: preparing is done
/// before watching, so there is time.
fn fetch(dirs: &Dirs, config: &Config, address: &str, target: &str) -> Result<Media> {
    use anuvox_core::online;
    let y = online::ytdlp(dirs, config);
    eprintln!("Asking the site");
    let folder = dirs.data.join("online");
    let said = online::said_file(&folder, &online::key(address));
    let o = y.resolve_keeping(address, Some(&said))?;
    if o.live {
        bail!("live streams cannot be dubbed yet");
    }
    if let Some(why) = online::unplayable(&o) {
        bail!("{why}");
    }
    std::fs::create_dir_all(&folder)?;
    let stem = online::file_stem(&o.key);
    let wanted: Vec<&str> = [Some(target), o.language.as_deref(), Some("en")].into_iter().flatten().collect();
    for failed in online::Ytdlp::fetch_subtitles(&o, &wanted, &folder, &stem) {
        eprintln!("Subtitles not fetched: {failed}");
    }
    let media = Media::online(&o, &folder);
    if !media.path.is_file() && o.sound_alone {
        eprintln!("Fetching the sound of \"{}\"", o.title);
        y.fetch_sound_now(address, &media.path, &said).context("the sound could not be fetched")?;
    }
    Ok(media)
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
    let settings = Settings { player: config.player.clone(), dub: config.dub.clone(), show_notices: true, silent: false, ytdlp: anuvox_core::online::ytdlp(dirs, config) };
    let library = Library::open(&dirs.data.join("anuvox.db"))?;
    let mut mpv = MpvProcess::start(&mpv)?;
    for (option, value) in &config.player.mpv {
        if let Err(e) = mpv.set(option, value.as_str().into()) {
            eprintln!("the option '{option}' for mpv in the settings is wrong: {e:#}");
        }
    }
    let mut player = Controller::new(Box::new(mpv), library, open_cache(dirs)?, settings, Box::new(anuvox_player::system_output))?;
    player.use_dubber(Box::new(Studio::start(dirs, std::sync::Arc::new(anuvox_core::secrets::Keyring))?));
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

/// Where the words of a dub come from, as `--subtitles` says, and whether a new dub may read
/// subtitles of its own choice.
fn origin(media: &Media, given: Option<&str>, settings: bool) -> Result<(Origin, bool)> {
    Ok(match given {
        None => (Origin::Best, settings),
        Some("auto") => (Origin::Best, true),
        Some("off") => (Origin::Speech, false),
        Some(n) if n.parse::<usize>().is_ok() => {
            let n: usize = n.parse()?;
            let text = media.subtitles.iter().enumerate().filter(|(_, t)| subtitles::is_text(&t.codec)).map(|(i, _)| (i + 1).to_string()).collect::<Vec<_>>();
            if !text.contains(&n.to_string()) {
                let have = if text.is_empty() { "none".to_string() } else { text.join(", ") };
                bail!("{} has no subtitle track {n} with text. Those with text: {have}", media.path.display());
            }
            (Origin::Subtitles(Some(Pick::Track(n - 1))), true)
        }
        Some(file) => {
            let path = Path::new(file).canonicalize().with_context(|| format!("cannot open {file}"))?;
            (Origin::Subtitles(Some(Pick::File(path))), true)
        }
    })
}

#[allow(clippy::too_many_arguments)]
async fn prepare_file(dirs: &Dirs, config: &Config, media: Media, target: Lang, source: Option<String>, words: (Origin, bool), mux: bool, output: Option<PathBuf>) -> Result<()> {
    let copy = output.unwrap_or_else(|| media.dubbed_path());
    if mux && copy.exists() {
        bail!("{} already exists. Choose another name with --output", copy.display());
    }
    let mut cache = open_cache(dirs)?;
    let asr = recognizer(dirs, config)?;
    let tts = voice(dirs, config, target)?;
    // Claude Code, or a provider reached with a key (FR-AI-006): as the settings say, never the
    // one in place of the other.
    let (mut with_claude, mut with_key);
    let translator: &mut dyn anuvox_core::engine::Translator = if config.translation.provider.is_empty() {
        let profile = config.translation_profile()?;
        let claude = claude(config, profile)?;
        let account = claude.account().await?;
        let name = profile.map_or("Claude Code default", |p| &p.name);
        if !account.logged_in {
            bail!("the Claude profile '{name}' is not logged in");
        }
        let plan = account.subscription_type.map(|p| format!(", {p} plan")).unwrap_or_default();
        eprintln!("Translation: {} through profile '{name}' ({}{plan})", claude.model, account.email.as_deref().unwrap_or("unknown account"));
        with_claude = Some(ClaudeTranslator::new(claude, target));
        with_claude.as_mut().expect("just made")
    } else {
        let t = &config.translation;
        if t.provider == anuvox_core::config::THIS_COMPUTER {
            eprintln!("Translation: {} on this computer", t.provider_model);
        } else {
            eprintln!("Translation: {} through {}, paid by its account", t.provider_model, t.provider);
        }
        with_claude = None;
        // A key is looked up only for a provider that needs one.
        with_key = api_translator(dirs, config, &anuvox_core::secrets::Keyring, target)?;
        &mut with_key
    };
    let mut progress = Progress::new();
    let began = Instant::now();
    let opts = Options { target, source, max_rate: config.dub.max_rate, origin: words.0, subtitles: words.1, version: None, speakers: config.dub.speakers, voices: None };
    let speakers = prints(dirs, config);
    let engines = Engines { asr: &asr, translator, tts: tts.as_ref(), prints: speakers.as_ref().map(|p| p as &dyn anuvox_core::engine::Prints) };
    let result = prepare(&media, &mut cache, engines, &opts, &mut |s, d, t| progress.show(s, d, t)).await;
    progress.close();
    let dub = result?;
    summary(&media, &dub, began.elapsed().as_secs_f64());
    if with_claude.is_none() && config.translation.provider != THIS_COMPUTER {
        eprintln!("Translation in this run: {}", anuvox_llm::spending::session().now().words());
    }
    if let Some(t) = with_claude.as_ref().filter(|t| t.usage >= 0.8) {
        eprintln!("Note: this Claude profile has used {:.0}% of a usage window.", t.usage * 100.0);
    }
    if mux {
        let mixer = Mixer::new(dub.clips(cache.clips())?.iter().map(|(at, a)| Clip::new(*at, a)).collect(), config.dub.duck_level);
        media.write_dubbed(&copy, target, mixer, &false.into())?;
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
    if let Some(s) = &dub.subtitles {
        println!("  the words come from {}", s.name());
    }
    println!(
        "  {faster} lines spoken faster to fit, {} start more than 0.3 s late (latest {:.1} s); voice level {:+.1} dB",
        late.len(),
        late.iter().copied().fold(0.0, f64::max),
        20.0 * dub.gain.log10()
    );
}

/// The setting a model of this role fills, and its value.
fn in_use(config: &Config, role: models::Role) -> Option<String> {
    match role {
        models::Role::Recognition => Some(config.asr.model.to_string_lossy().into_owned()),
        models::Role::Voice => Some(config.omnivoice.model.to_string_lossy().into_owned()),
        models::Role::Speakers => Some(config.speakers.model.to_string_lossy().into_owned()),
        models::Role::Translation => (config.translation.provider == THIS_COMPUTER).then(|| config.translation.provider_model.clone()),
    }
}

async fn models(dirs: &Dirs, config: &Config, command: ModelsCmd) -> Result<()> {
    let all = models::catalogue();
    let find = |id: &str| all.iter().find(|e| e.id == id).cloned().with_context(|| format!("no model named '{id}'; `anuvox models` lists them"));
    match command {
        ModelsCmd::List => {
            println!("Models in {}", models::folder(dirs).display());
            for e in &all {
                let used = in_use(config, e.role).is_some_and(|u| u == e.main_file());
                let state = match (e.present(dirs), used) {
                    (true, true) => "downloaded, in use".to_string(),
                    (true, false) => "downloaded".to_string(),
                    (false, _) if e.missing(dirs) < e.size() => format!("partly there, {} to download", models::gigabytes(e.missing(dirs))),
                    (false, true) => "missing, and the settings use it".to_string(),
                    (false, false) => "not downloaded".to_string(),
                };
                println!("{:<24} {:<12} {:>8}  {:<26} {}", e.id, format!("{:?}", e.role).to_lowercase(), models::gigabytes(e.size()), e.title, state);
            }
            if let Some(free) = models::free_space(&models::folder(dirs)) {
                println!("Free on that disk: {}", models::gigabytes(free));
            }
        }
        ModelsCmd::Download { id } => {
            let e = find(&id)?;
            if e.present(dirs) {
                println!("{} is downloaded already", e.title);
                return Ok(());
            }
            eprintln!("Downloading {} ({}, {}) …", e.title, models::gigabytes(e.missing(dirs)), e.license);
            let shown = std::sync::atomic::AtomicU64::new(u64::MAX);
            let progress = |done: u64, total: u64| {
                let percent = done * 100 / total.max(1);
                if shown.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent {
                    eprint!("\r{percent:>3} % of {}", models::gigabytes(total));
                }
            };
            let stop = std::sync::atomic::AtomicBool::new(false);
            let result = models::download(dirs, &e, &progress, &stop).await;
            eprintln!();
            result?;
            println!("{} is downloaded. `anuvox models use {}` uses it", e.title, e.id);
        }
        ModelsCmd::Remove { id } => {
            let e = find(&id)?;
            let freed = models::remove(dirs, &e)?;
            println!("{} removed, {} freed", e.title, models::gigabytes(freed));
        }
        ModelsCmd::Use { id } => {
            let e = find(&id)?;
            if !e.present(dirs) {
                bail!("{} is not downloaded: `anuvox models download {}`", e.title, e.id);
            }
            let file = e.main_file().to_string();
            match e.role {
                models::Role::Recognition => drop(Config::change(dirs, &[(&["asr", "model"], Some(file.into()))])?),
                models::Role::Translation => {
                    drop(Config::change(dirs, &[(&["translation", "provider"], Some(THIS_COMPUTER.into())), (&["translation", "provider_model"], Some(file.into()))])?)
                }
                models::Role::Voice | models::Role::Speakers => bail!("there is only one model for this; it is used once it is downloaded"),
            }
            println!("{} is used now", e.title);
        }
    }
    Ok(())
}

async fn profiles(dirs: &Dirs, config: Config, command: ProfileCmd) -> Result<()> {
    match command {
        ProfileCmd::List => {
            let default = std::iter::once(None).chain(config.claude_profiles.iter().map(Some));
            for p in default {
                let name = p.map_or("default", |p| &p.name);
                let used = if config.translation.profile == p.map_or("", |p| &p.name) { "*" } else { " " };
                let account = match anuvox_studio::engines::claude_code(&config, p)?.account().await {
                    Ok(a) if a.logged_in => a.email.unwrap_or_else(|| "logged in".into()),
                    Ok(_) => "not logged in".into(),
                    Err(e) => format!("{e:#}"),
                };
                println!("{used} {name}: {account}");
            }
            return Ok(());
        }
        ProfileCmd::Add { name, config_dir } => drop(Config::add_profile(dirs, &name, &config_dir)?),
        ProfileCmd::Remove { name } => drop(Config::remove_profile(dirs, &name)?),
        ProfileCmd::Use { name } => {
            let name = if name == "default" { None } else { Some(name) };
            if let Some(n) = &name
                && !config.claude_profiles.iter().any(|p| p.name == *n)
            {
                bail!("no profile named '{n}'");
            }
            Config::change(dirs, &[(&["translation", "profile"], name.map(Into::into))])?;
        }
    }
    Ok(())
}
