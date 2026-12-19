//! The commands of the dub menu, with the engines the settings name: a voice for each speaker
//! or one for all, the spoken language corrected and found again, another version chosen, one
//! deleted. Plays the film silently and prints what each step did; fails at the first step that
//! does not do what it should. For tools/dub-commands-check.sh, which gives it settings and data
//! of its own and the stand-in translator, whose log counts its answers.
//!
//! usage: dub_commands <film> <sink> <translator log>

use anuvox_core::{cache::Cache, config::Config, config::Dirs, library::Library};
use anuvox_player::{
    control::{Command, Sound, State},
    controller::Controller,
    ipc::MpvProcess,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

struct Run {
    send: mpsc::Sender<Command>,
    state: Arc<Mutex<State>>,
    log: PathBuf,
    began: Instant,
}

impl Run {
    fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    /// Answers the translator has given so far.
    fn answers(&self) -> usize {
        std::fs::read_to_string(&self.log).map_or(0, |s| s.lines().count())
    }

    /// Waits until the state is as wished, at most `seconds`.
    fn until(&self, what: &str, seconds: u64, wished: impl Fn(&State) -> bool) -> Result<State> {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            let s = self.state();
            if wished(&s) {
                println!("{:6.1} s  {what}", self.began.elapsed().as_secs_f64());
                return Ok(s);
            }
            if let Some((_, n)) = s.notice.as_ref().filter(|(_, n)| n.contains("could not") || n.contains("failed")) {
                bail!("{what}: {n}");
            }
            ensure!(Instant::now() < end, "{what}: not within {seconds} s. Versions {:?}, sound {:?}, making {:?}", s.versions, s.sound, s.making);
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn send(&self, c: Command) {
        println!("{:6.1} s  > {c:?}", self.began.elapsed().as_secs_f64());
        self.send.send(c).unwrap();
    }
}

/// Lines of the heard dub ready from where the film is: enough to be heard.
fn heard_soon(s: &State) -> bool {
    s.dub_ready.iter().any(|(from, to)| *from <= s.position + 1.0 && to - s.position >= 5.0) && !s.waiting_for_dub
}

fn heard(s: &State) -> Option<&anuvox_player::control::Version> {
    s.versions.iter().find(|v| v.heard)
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_writer(std::io::stderr).with_target(false).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [film, sink, log] = args.as_slice() else { bail!("usage: dub_commands <film> <sink> <translator log>") };
    let dirs = Dirs::system()?;
    let config = Config::load(&dirs)?;
    let database = dirs.data.join("anuvox.db");
    let cache = Cache::open(&database, &dirs.data.join("clips"))?;
    let mpv = MpvProcess::start(&[format!("--audio-device=pulse/{sink}"), "--vo=null".into(), "--force-window=no".into()])?;
    let settings = anuvox_player::controller::Settings {
        player: config.player.clone(),
        dub: config.dub.clone(),
        show_notices: true,
        silent: false,
        ytdlp: anuvox_core::online::ytdlp(&dirs, &config),
    };
    let mut player = Controller::new(Box::new(mpv), Library::open(&database)?, cache, settings, Box::new(|| None))?;
    // Keys in memory only: this check never reaches the owner's keyring.
    player.use_dubber(Box::new(anuvox_studio::Studio::start(&dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default()))?));
    let (send, commands) = mpsc::channel();
    let state = Arc::new(Mutex::new(State::default()));
    let shown = state.clone();
    let playing = std::thread::spawn(move || player.run(&commands, false, |s| *shown.lock().unwrap() = s.clone()));
    let run = Run { send, state, log: log.into(), began: Instant::now() };
    let checked = check(&run, film);
    run.send(Command::Quit);
    drop(run);
    playing.join().map_err(|_| anyhow::anyhow!("the player broke"))??;
    checked?;
    println!("all steps did what they should");
    Ok(())
}

fn check(run: &Run, film: &str) -> Result<()> {
    run.send(Command::Open { items: vec![film.into()], add: false });
    run.until("the film plays", 30, |s| s.duration > 0.0 && s.position > 0.5)?;
    run.send(Command::Seek { to: 60.0, rough: false });
    run.until("at one minute", 10, |s| s.position >= 60.0)?;

    // 1. A Bengali dub, by listening, a voice for each speaker as the settings say.
    run.send(Command::Sound { to: Sound::Dub("bn".into()) });
    let s = run.until("first version heard", 120, |s| heard_soon(s) && heard(s).is_some())?;
    let first = heard(&s).context("no version")?.clone();
    println!("          version {} {:?} ({}), spoken {:?}, each voice {}, {} answers", first.id, first.about, first.made_with, s.dub_spoken, s.dub_each_voice, run.answers());
    ensure!(s.dub_each_voice, "the settings ask for a voice for each speaker");
    let spoken = s.dub_spoken.clone().context("made by listening, so the spoken language is known")?;

    // 2. One voice for all: another version, with no new translation.
    let answers = run.answers();
    run.send(Command::Voices { each: false });
    let s = run.until("one voice for all heard", 120, |s| heard_soon(s) && heard(s).is_some_and(|v| v.id != first.id) && !s.dub_each_voice)?;
    let one = heard(&s).unwrap().clone();
    println!("          version {} {:?} ({}), {} answers", one.id, one.about, one.made_with, run.answers());
    ensure!(s.versions.len() == 2 && one.made_with != first.made_with, "a second version beside the first: {:?}", s.versions);
    ensure!(run.answers() == answers, "a voice change translated again ({} answers, {answers} before)", run.answers());

    // 3. The spoken language corrected: listening begins anew in it, and that is translated.
    let wrong = if anuvox_core::lang::same(&spoken, "ko") { "zh" } else { "ko" };
    run.send(Command::Spoken { language: wrong.into() });
    let s =
        run.until("corrected language heard", 180, |s| heard_soon(s) && s.dub_spoken.as_deref() == Some(wrong) && heard(s).is_some_and(|v| v.id != first.id && v.id != one.id))?;
    let corrected = heard(&s).unwrap().clone();
    println!("          version {} {:?} ({}), {} answers", corrected.id, corrected.about, corrected.made_with, run.answers());
    ensure!(s.versions.len() == 3, "a third version: {:?}", s.versions);
    ensure!(run.answers() > answers, "the words heard anew were not translated");

    // 4. Found by listening again: the version made so is heard again, at no cost.
    let answers = run.answers();
    run.send(Command::Spoken { language: String::new() });
    let s = run.until("found by listening again", 120, |s| heard_soon(s) && s.dub_spoken.as_deref() == Some(spoken.as_str()))?;
    println!("          version {} ({}), {} answers", heard(&s).unwrap().id, heard(&s).unwrap().made_with, run.answers());
    ensure!(s.versions.len() == 3 && run.answers() == answers, "no new version and no translation: {:?}, {} answers", s.versions, run.answers());

    // 5. The first version chosen: heard again, a voice for each speaker.
    run.send(Command::UseDub { id: first.id });
    let s = run.until("first version chosen", 60, |s| heard_soon(s) && heard(s).is_some_and(|v| v.id == first.id))?;
    ensure!(s.dub_each_voice && run.answers() == answers, "the first version as it was, at no cost");

    // 6. The heard version cannot be deleted; another can.
    run.send(Command::DeleteDub { id: first.id });
    let s = run.until("the heard version stays", 10, |s| s.notice.as_ref().is_some_and(|(_, n)| n.contains("cannot be deleted")))?;
    ensure!(s.versions.iter().any(|v| v.id == first.id));
    run.send(Command::DeleteDub { id: corrected.id });
    let s = run.until("the corrected version deleted", 10, |s| s.versions.len() == 2)?;
    ensure!(!s.versions.iter().any(|v| v.id == corrected.id) && heard(&s).is_some_and(|v| v.id == first.id), "{:?}", s.versions);
    // The chosen version is gone on with, as it was made.
    let reach = |s: &State| s.dub_ready.iter().map(|r| r.1).fold(0.0, f64::max);
    let before = reach(&s);
    let s = run.until("the chosen version grows", 120, |s| reach(s) > before + 30.0 || s.making.as_ref().is_some_and(|m| m.problem.is_some()))?;
    ensure!(s.making.as_ref().is_none_or(|m| m.problem.is_none()), "{:?}", s.making);
    ensure!(heard(&s).is_some_and(|v| v.id == first.id) && s.dub_each_voice && run.answers() > answers, "grown with a voice for each speaker, new words translated");
    Ok(())
}
