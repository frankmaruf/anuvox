//! Plays a test file with known sounds through the real player, for tools/sync-check.sh.
//! The original carries a 500 Hz tone and a 1 kHz beep every second; the dub is a 3 kHz tone
//! at every third second. usage: sync_check <media> <folder> <sink> [mpv args...]

use anuvox_core::{
    Line,
    cache::Cache,
    config::{DubConfig, PlayerConfig},
    engine::Audio,
    library::Library,
    media,
    prepare::{Dub, DubLine},
    wav,
};
use anuvox_player::{
    control::Command,
    controller::{Controller, Settings},
    ipc::MpvProcess,
};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (film, folder) = (&args[0], Path::new(&args[1]));
    let (database, clips) = (folder.join("anuvox.db"), folder.join("clips"));
    let cache = Cache::open(&database, &clips)?;
    let samples = (0..24_000 * 6 / 10).map(|i| (i as f32 * 3000.0 * std::f32::consts::TAU / 24_000.0).sin() * 0.4).collect();
    wav::write(&clips.join("clip.wav"), &Audio { rate: 24_000, samples })?;
    let lines = (1..20).map(|i| {
        let start = f64::from(i) * 3.0;
        let line = Line { id: i, start, end: start + 0.6, text: String::new(), speaker: None };
        DubLine { line, translation: String::new(), clip: Some("clip.wav".into()), start, seconds: 0.6, rate: 1.0 }
    });
    let dub = Dub { source: "x".into(), target: "en".into(), made_with: String::new(), gain: 1.0, lines: lines.collect(), ready: None, track: 0, subtitles: None, speakers: false };
    cache.save_dub(&media::identity(Path::new(film))?, &dub)?;

    let mut mpv = vec![format!("--audio-device=pulse/{}", args[2])];
    mpv.extend_from_slice(&args[3..]);
    let settings = Settings { player: PlayerConfig::default(), dub: DubConfig::default(), show_notices: false, silent: false, ytdlp: Default::default() };
    let mut player = Controller::new(Box::new(MpvProcess::start(&mpv)?), Library::open(&database)?, cache, settings, Box::new(|| None))?;
    // SYNC_SOUND="clear 250": with clear speech and the booster, whose filters hold the sound back.
    let sound = std::env::var("SYNC_SOUND").unwrap_or_default();
    if sound.split_whitespace().any(|w| w == "clear") {
        player.apply(Command::ToggleClearSpeech);
    }
    player.apply(Command::Open { items: vec![film.clone()], add: false });
    let (keep_open, commands) = std::sync::mpsc::channel();
    // The booster moved in two steps while playing, as a drag does; the seek at 12 s must keep it.
    if let Some(to) = sound.split_whitespace().find_map(|w| w.parse::<f64>().ok()) {
        let send = keep_open.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            send.send(Command::Booster { to: (to - 100.0).max(100.0) }).ok();
            std::thread::sleep(std::time::Duration::from_millis(100));
            send.send(Command::Booster { to }).ok();
        });
    }
    let ran = player.run(&commands, false, |_| {});
    drop(keep_open);
    ran
}
