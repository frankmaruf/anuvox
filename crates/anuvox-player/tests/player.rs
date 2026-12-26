//! The whole player against real mpv, without picture and sound. Every scenario runs over
//! both connections, so that the window and the command line behave the same.

use anuvox_core::{
    Line,
    cache::{Cache, key},
    captions,
    config::{DubConfig, PlayerConfig},
    dubber::{Dubber, News, Wish},
    engine::Audio,
    library::Library,
    media,
    pieces::Step,
    prepare::{Dub, DubLine, Origin},
    subtitles::{Pick, Source},
    wav,
};
use anuvox_player::{
    control::{Command as C, Mode, Part, Repeat, Sleep, Sound, State, Status, TrackKind},
    controller::{Controller, OutputProbe, Settings},
    ipc::MpvProcess,
    transport::Transport,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type Connect = fn() -> Box<dyn Transport>;

fn process() -> Box<dyn Transport> {
    let args = ["--vo=null", "--ao=null", "--really-quiet"].map(String::from);
    Box::new(MpvProcess::start(&args).expect("these tests need mpv"))
}
#[cfg(feature = "libmpv")]
fn inside() -> Box<dyn Transport> {
    Box::new(anuvox_player::inside::MpvInside::start(&[("vo", "null"), ("ao", "null")]).unwrap())
}

/// Runs a scenario once per connection.
macro_rules! scenarios {
    ($($name:ident)*) => {
        mod process { $(#[test] fn $name() { super::$name(super::process) })* }
        #[cfg(feature = "libmpv")]
        mod inside { $(#[test] fn $name() { super::$name(super::inside) })* }
    };
}
scenarios! {
    plays_a_queue_to_its_end
    continues_where_it_stopped
    remembers_chosen_tracks_over_preferences
    skips_what_cannot_be_played
    goes_on_with_the_next_episode
    plays_a_dub_and_lowers_the_original
    keeps_settings_per_output
    obeys_keys_and_reports_mistakes
    restores_the_queue
    takes_pictures
    saves_pictures_in_the_chosen_format
    leaving_a_dub_gives_the_original_back
    uses_chapters_and_edits_the_queue
    brings_added_files_back
    plays_an_address
    plays_and_dubs_a_film_from_the_internet
    plays_on_when_a_site_refuses_a_format
    a_dub_replaces_reading
    usual_keys_work
    shows_a_new_place_at_once
    play_goes_on_with_the_last_queue
    a_wrong_name_does_not_end_the_film
    new_settings_reach_the_running_film
    forgets_also_the_open_film
    takes_subtitles_that_come_with_their_film
    waits_for_a_dub_and_goes_on_with_it
    a_dub_is_made_from_subtitles_or_by_listening
    chooses_between_versions_of_a_dub
    never_stands_still_without_need
    a_dub_goes_with_its_film
    prepares_one_language_after_the_other
    makes_subtitles_and_shows_them
    subtitles_that_came_by_themselves_go_with_the_original
    repeats_a_part_of_one_film_only
    the_sleep_timer_pauses_and_stops
}

struct Place {
    dir: tempfile::TempDir,
    connect: Connect,
    config: PlayerConfig,
    output: Arc<Mutex<String>>,
}

impl Place {
    fn new(connect: Connect) -> Place {
        Place { dir: tempfile::tempdir().unwrap(), connect, config: PlayerConfig::default(), output: Arc::new(Mutex::new("speakers".into())) }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn database(&self) -> PathBuf {
        self.path("data/anuvox.db")
    }
    fn cache(&self) -> Cache {
        Cache::open(&self.database(), &self.path("clips")).unwrap()
    }
    /// A film with one audio track per language. The length makes each file different.
    fn film(&self, name: &str, seconds: f64, languages: &[&str]) -> String {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=s=64x64:r=25:d={seconds}")]);
        for (i, _) in languages.iter().enumerate() {
            c.args(["-f", "lavfi", "-i", &format!("sine=f={}:d={seconds}", 300 + 100 * i)]);
        }
        c.args(["-map", "0"]);
        for (i, l) in languages.iter().enumerate() {
            c.args(["-map", &(i + 1).to_string(), &format!("-metadata:s:a:{i}"), &format!("language={l}")]);
        }
        assert!(c.args(["-c:v", "mpeg4", "-g", "5", "-c:a", "flac"]).arg(&path).status().expect("these tests need ffmpeg").success());
        path.to_str().unwrap().into()
    }
    fn player(&self) -> Controller {
        let settings = Settings { player: self.config.clone(), dub: DubConfig::default(), show_notices: false, silent: true, ytdlp: standin_ytdlp() };
        let output = self.output.clone();
        let probe: OutputProbe = Box::new(move || Some(output.lock().unwrap().clone()));
        Controller::new((self.connect)(), Library::open(&self.database()).unwrap(), self.cache(), settings, probe).unwrap()
    }
    /// Stores a dub with lines of one second at the given times.
    fn dub(&self, film: &str, language: &str, starts: &[f64]) {
        self.cache().save_dub(&media::identity(Path::new(film)).unwrap(), &self.lines(language, starts, None)).unwrap();
    }
    fn lines(&self, language: &str, starts: &[f64], ready: Option<Vec<(f64, f64)>>) -> Dub {
        let cache = self.cache();
        let clip = Cache::clip_name(&key(&[language]));
        wav::write(&cache.clips().join(&clip), &Audio { rate: 8000, samples: vec![0.3; 8000] }).unwrap();
        let line = |(i, s): (usize, &f64)| DubLine {
            line: Line { id: i as u32, start: *s, end: s + 1.0, text: String::new(), speaker: None },
            translation: String::new(),
            clip: Some(clip.clone()),
            start: *s,
            seconds: 1.0,
            rate: 1.0,
        };
        let lines = starts.iter().enumerate().map(line).collect();
        Dub { source: "ja".into(), target: language.into(), made_with: "test".into(), gain: 1.0, lines, ready, track: 0, subtitles: None, speakers: false }
    }
}

fn until(c: &mut Controller, seconds: f64, what: &str, done: impl Fn(&State) -> bool) {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    loop {
        assert!(c.tick(), "mpv closed while waiting until {what}");
        if done(c.state()) {
            return;
        }
        assert!(Instant::now() < end, "not within {seconds} s: {what}\n{:#?}", c.state());
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn run(c: &mut Controller, seconds: f64) {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    while Instant::now() < end {
        assert!(c.tick());
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn open(c: &mut Controller, items: &[&str]) {
    c.apply(C::Open { items: items.iter().map(|s| s.to_string()).collect(), add: false });
    until(c, 10.0, "playing", |s| s.status == Status::Playing && s.position > 0.0 || s.status == Status::Idle);
}
fn close(mut c: Controller) {
    let (_keep, commands) = std::sync::mpsc::channel();
    _keep.send(C::Quit).unwrap();
    c.run(&commands, false, |_| {}).unwrap();
}
fn notice(s: &State) -> &str {
    s.notice.as_ref().map_or("", |n| &n.1)
}

fn plays_a_queue_to_its_end(connect: Connect) {
    let p = Place::new(connect);
    let (a, b) = (p.film("one/a.mkv", 1.2, &["eng"]), p.film("two/b.mkv", 1.4, &["eng"]));
    let mut c = p.player();
    assert_eq!(c.state().status, Status::Idle);
    open(&mut c, &[&a, &b]);
    let s = c.state();
    assert_eq!((s.title.as_str(), s.queue.len(), s.tracks.len()), ("a", 2, 2));
    assert!((s.duration - 1.2).abs() < 0.1);
    until(&mut c, 5.0, "second item", |s| s.title == "b" && s.status == Status::Playing);
    until(&mut c, 5.0, "the end", |s| s.status == Status::Idle);
    assert!(c.finished());
    c.apply(C::Play);
    until(&mut c, 5.0, "played again", |s| s.status == Status::Playing && s.title == "b");
    c.apply(C::Repeat { mode: Repeat::One });
    c.apply(C::Seek { to: 1.2, rough: false });
    until(&mut c, 5.0, "repeated", |s| s.status == Status::Playing && s.position < 0.6 && s.position > 0.0);
}

fn continues_where_it_stopped(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 60.0, &["eng"]);
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::Seek { to: 30.0, rough: false });
    until(&mut c, 5.0, "at 30 s", |s| s.position > 30.2);
    close(c);

    // Found again under another name, by its content.
    let moved = p.path("renamed.mkv");
    std::fs::rename(&film, &moved).unwrap();
    let mut c = p.player();
    open(&mut c, &[moved.to_str().unwrap()]);
    assert!((30.0..32.0).contains(&c.state().position), "{}", c.state().position);
    assert_eq!(notice(c.state()), "Continuing at 0:30");
    c.apply(C::Seek { to: 59.0, rough: false });
    until(&mut c, 5.0, "the end", |s| s.status == Status::Idle);
    open(&mut c, &[moved.to_str().unwrap()]);
    assert!(c.state().position < 2.0, "a finished film starts again");
}

fn remembers_chosen_tracks_over_preferences(connect: Connect) {
    let mut p = Place::new(connect);
    p.config.audio_languages = vec!["ja".into(), "jpn".into()];
    let film = p.film("film.mkv", 40.0, &["eng", "jpn", "ben"]);
    let audio = |c: &Controller| c.state().selected(TrackKind::Audio);
    let mut c = p.player();
    open(&mut c, &[&film]);
    assert_eq!(audio(&c), 2, "the preferred language is chosen by itself");
    c.apply(C::NextAudio);
    until(&mut c, 3.0, "third track", |s| s.selected(TrackKind::Audio) == 3);
    c.apply(C::SubtitleDelay { to: 0.5 });
    c.apply(C::AudioDelay { to: -0.2 });
    until(&mut c, 3.0, "delays", |s| s.subtitle_delay == 0.5 && (s.audio_delay + 0.2).abs() < 1e-9);
    close(c);

    let mut c = p.player();
    open(&mut c, &[&film]);
    assert_eq!(audio(&c), 3, "the user's choice wins");
    assert!((c.state().audio_delay + 0.2).abs() < 1e-9 && c.state().subtitle_delay == 0.5);
    let srt = p.path("own.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:30,000\nhello\n").unwrap();
    c.apply(C::AddSubtitle { file: srt.to_str().unwrap().into() });
    until(&mut c, 3.0, "subtitle", |s| s.tracks.iter().any(|t| t.kind == TrackKind::Subtitle && t.selected && t.external));
    let other = p.film("other/x.mkv", 30.0, &["eng", "jpn"]);
    open(&mut c, &[&other]);
    assert_eq!((audio(&c), c.state().audio_delay), (2, 0.0), "nothing carries over to another film");
}

fn skips_what_cannot_be_played(connect: Connect) {
    let p = Place::new(connect);
    let good = p.film("good.mkv", 1.0, &["eng"]);
    let broken = p.path("broken.mkv");
    std::fs::write(&broken, "this is not a film").unwrap();
    let mut c = p.player();
    open(&mut c, &["/nowhere/gone.mkv", broken.to_str().unwrap(), &good]);
    until(&mut c, 5.0, "the good one", |s| s.title == "good" && s.status == Status::Playing);
    assert!(notice(c.state()).starts_with("Cannot play broken: "), "{}", notice(c.state()));
    c.apply(C::Close); // a running film would simply go on
    c.apply(C::Repeat { mode: Repeat::All });
    open(&mut c, &["/nowhere/1.mkv", "/nowhere/2.mkv"]);
    assert_eq!(c.state().status, Status::Idle, "gives up instead of turning in circles");
    c.apply(C::Open { items: vec![p.path("empty").to_str().unwrap().into()], add: false });
    assert!(notice(c.state()).contains("empty"));
}

fn goes_on_with_the_next_episode(connect: Connect) {
    let mut p = Place::new(connect);
    let first = p.film("series/Show 9.mkv", 1.0, &["eng"]);
    p.film("series/Show 10.mkv", 1.1, &["eng"]);
    let mut c = p.player();
    open(&mut c, &[&first]);
    until(&mut c, 5.0, "next episode", |s| s.title == "Show 10" && s.status == Status::Playing);
    c.apply(C::Previous);
    until(&mut c, 5.0, "back", |s| s.title == "Show 9" && s.status == Status::Playing);
    drop(c);
    p.config.continue_folder = false;
    let mut c = p.player();
    open(&mut c, &[&first]);
    until(&mut c, 5.0, "stops", |s| s.status == Status::Idle);
}

fn plays_a_dub_and_lowers_the_original(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["jpn"]);
    p.dub(&film, "hi", &[2.0, 12.0]);
    p.dub(&film, "bn", &[2.0, 12.0]);
    let level = |c: &Controller| (c.original_level() * 100.0).round() as i32;
    let mut c = p.player();
    open(&mut c, &[&film]);
    assert_eq!((c.state().dubs.clone(), &c.state().sound), (vec!["bn".to_string(), "hi".into()], &Sound::Dub("bn".into())));
    run(&mut c, 0.3);
    assert_eq!(level(&c), 100);
    c.apply(C::Seek { to: 12.3, rough: false });
    run(&mut c, 0.4);
    assert_eq!(level(&c), 15, "a line speaks at {}", c.state().position);
    c.apply(C::NextMode);
    run(&mut c, 0.1);
    assert_eq!((c.state().mode, level(&c)), (Mode::Mixed, 45));
    c.apply(C::Mode { to: Mode::Dub });
    c.apply(C::Pause);
    run(&mut c, 0.3);
    assert_eq!((c.state().status, level(&c)), (Status::Paused, 15), "still low, so going on is not loud");
    c.apply(C::Seek { to: 30.0, rough: false });
    run(&mut c, 0.3);
    assert_eq!(level(&c), 100, "a seek while paused counts too");
    c.apply(C::Seek { to: 12.2, rough: false });
    c.apply(C::Speed { to: 1.5 });
    c.apply(C::Play);
    run(&mut c, 0.2);
    assert_eq!(level(&c), 100, "no dub at other speeds, so no lowering");
    assert!(notice(c.state()).contains("1.0x"));
    c.apply(C::Speed { to: 1.0 });
    c.apply(C::Sound { to: Sound::Original });
    run(&mut c, 0.2);
    assert_eq!((level(&c), &c.state().sound), (100, &Sound::Original));
    close(c);
    let mut c = p.player();
    open(&mut c, &[&film]);
    assert_eq!(c.state().sound, Sound::Original, "the choice stays");
    c.apply(C::NextAudio);
    assert_eq!(c.state().sound, Sound::Dub("bn".into()), "one key goes through tracks and dubs");
}

fn keeps_settings_per_output(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 30.0, &["eng"]);
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::Volume { to: 40.0 });
    until(&mut c, 2.0, "quiet", |s| s.volume == 40.0);
    *p.output.lock().unwrap() = "headset".into();
    until(&mut c, 3.0, "headset", |s| s.heard_on == "headset" && s.volume == 100.0);
    c.apply(C::OutputDelay { to: 0.15 });
    c.apply(C::VolumeBy { by: -35.0 });
    until(&mut c, 2.0, "quieter", |s| s.volume == 65.0);
    // Louder than full is the booster's, and clear speech: both kept for this output.
    c.apply(C::VolumeBy { by: 135.0 });
    until(&mut c, 2.0, "full, no more", |s| s.volume == 100.0);
    c.apply(C::Booster { to: 250.0 });
    c.apply(C::ToggleClearSpeech);
    until(&mut c, 2.0, "boosted, voices clear", |s| s.booster == 250.0 && s.clear_speech);
    assert_eq!((c.state().audio_delay, c.state().output_delay), (0.0, 0.15), "the film itself is in time, whatever the filters hold back");
    run(&mut c, 0.5);
    assert_eq!(c.state().status, Status::Playing, "the sound goes on through the filters");
    c.apply(C::Booster { to: 300.0 });
    until(&mut c, 2.0, "more boost", |s| s.booster == 300.0);
    *p.output.lock().unwrap() = "speakers".into();
    until(&mut c, 3.0, "speakers", |s| s.heard_on == "speakers" && s.volume == 40.0 && s.output_delay == 0.0 && s.booster == 100.0 && !s.clear_speech);
    close(c);
    *p.output.lock().unwrap() = "headset".into();
    let c = p.player();
    assert_eq!((c.state().volume, c.state().output_delay, c.state().booster, c.state().clear_speech), (100.0, 0.15, 300.0, true));
}

fn obeys_keys_and_reports_mistakes(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 30.0, &["eng"]);
    let mut c = p.player();
    c.bind("x", Some(&C::Skip { by: 12.0, rough: false })).unwrap();
    c.bind("m", None).unwrap();
    open(&mut c, &[&film]);
    c.apply(C::Press { key: "x".into() });
    until(&mut c, 3.0, "the key skipped", |s| s.position > 12.0);
    c.apply(C::SpeedBy { by: 0.1 });
    c.apply(C::SpeedBy { by: 0.1 });
    until(&mut c, 3.0, "faster", |s| s.speed == 1.2);
    for _ in 0..3 {
        c.apply(C::ToggleMute);
        c.apply(C::TogglePause);
    }
    until(&mut c, 3.0, "every press counts", |s| s.muted && s.status == Status::Paused);
    c.apply(C::Sound { to: Sound::Dub("bn".into()) });
    assert!(notice(c.state()).contains("no dub"), "{}", notice(c.state()));
    let n = c.state().notice.as_ref().unwrap().0;
    c.apply(C::Next);
    assert_eq!(c.state().notice.as_ref().unwrap().0, n + 1);
    assert!(notice(c.state()).contains("last one"));
}

fn restores_the_queue(connect: Connect) {
    let mut p = Place::new(connect);
    let (a, b) = (p.film("a.mkv", 30.0, &["eng"]), p.film("b.mkv", 31.0, &["eng"]));
    let mut c = p.player();
    assert!(!c.restore().unwrap());
    open(&mut c, &[&a, &b]);
    c.apply(C::Next);
    until(&mut c, 5.0, "b", |s| s.title == "b" && s.status == Status::Playing);
    c.apply(C::Seek { to: 15.0, rough: false });
    until(&mut c, 5.0, "at 15 s", |s| s.position > 15.1);
    close(c);
    let mut c = p.player();
    assert!(c.restore().unwrap());
    until(&mut c, 5.0, "b again", |s| s.status == Status::Playing && s.position > 15.0);
    assert_eq!((c.state().title.as_str(), c.state().queue.len()), ("b", 2));
    c.apply(C::ClearHistory);
    drop(c);
    p.config.remember = false;
    let mut c = p.player();
    open(&mut c, &[&a]);
    close(c);
    assert!(!p.player().restore().unwrap(), "nothing is written down when the history is off");
}

fn saves_pictures_in_the_chosen_format(connect: Connect) {
    use anuvox_core::config::PictureFormat;
    let mut p = Place::new(connect);
    p.config.screenshots = p.path("shots");
    let film = p.film("film.mkv", 30.0, &["eng"]);
    for (format, name, begins) in [(PictureFormat::Jpg, "film 00-00-00.jpg", &b"\xff\xd8\xff"[..]), (PictureFormat::Webp, "film 00-00-00.webp", b"RIFF")] {
        p.config.screenshot_format = format;
        let mut c = p.player();
        open(&mut c, &[&film]);
        c.apply(C::Pause);
        c.apply(C::Screenshot { subtitles: false });
        assert!(notice(c.state()).starts_with("Saved "), "{}", notice(c.state()));
        let file = std::fs::read(p.path("shots").join(name)).unwrap();
        assert!(file.starts_with(begins) && (begins != b"RIFF" || &file[8..12] == b"WEBP"), "{name}");
        close(c);
    }
}

fn takes_pictures(connect: Connect) {
    let mut p = Place::new(connect);
    p.config.screenshots = p.path("shots");
    let film = p.film("film.mkv", 30.0, &["eng"]);
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::Pause);
    for subtitles in [false, true] {
        c.apply(C::Screenshot { subtitles });
        assert!(notice(c.state()).starts_with("Saved "), "{}", notice(c.state()));
    }
    let mut files: Vec<_> = std::fs::read_dir(p.path("shots")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["film 00-00-00 (1).png", "film 00-00-00.png"]);
    c.apply(C::CopyPicture { subtitles: false });
    assert!(notice(c.state()).contains("only be copied in Anuvox's own window"), "{}", notice(c.state()));
    let (send, copied) = std::sync::mpsc::channel();
    c.copy_pictures_with(Box::new(move |png| send.send(png).unwrap()));
    c.apply(C::CopyPicture { subtitles: false });
    assert!(copied.try_recv().unwrap().starts_with(b"\x89PNG") && notice(c.state()) == "Picture copied");
    let before = c.state().position;
    c.apply(C::Frame { back: false });
    until(&mut c, 3.0, "one picture further", |s| s.position > before && s.position < before + 0.1);
}

fn leaving_a_dub_gives_the_original_back(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["jpn"]);
    p.dub(&film, "bn", &[12.0]);
    let mut c = p.player();
    open(&mut c, &[&film]);
    let leave = [C::Sound { to: Sound::Original }, C::NextAudio, C::Audio { track: 1 }, C::Sound { to: Sound::Dub("fr".into()) }];
    for command in leave {
        c.apply(C::Sound { to: Sound::Dub("bn".into()) });
        c.apply(C::Seek { to: 12.2, rough: false });
        run(&mut c, 0.4);
        assert!(c.original_level() < 0.2, "{command:?}");
        c.apply(command.clone());
        run(&mut c, 0.1);
        let dubbed = matches!(command, C::Sound { to: Sound::Dub(_) });
        assert_eq!(c.original_level() < 0.2, dubbed, "{command:?}: only a dub that plays lowers the original");
        assert_eq!(c.state().sound, if dubbed { Sound::Dub("bn".into()) } else { Sound::Original }, "{command:?}: a dub that is not there changes nothing");
    }
}

fn uses_chapters_and_edits_the_queue(connect: Connect) {
    let p = Place::new(connect);
    let plain = p.film("plain.mkv", 30.0, &["eng"]);
    let meta = p.path("chapters.txt");
    std::fs::write(
        &meta,
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1\nSTART=0\nEND=10\ntitle=Opening\n[CHAPTER]\nTIMEBASE=1/1\nSTART=10\nEND=20\n[CHAPTER]\nTIMEBASE=1/1\nSTART=20\nEND=30\ntitle=End\n",
    )
    .unwrap();
    let film = p.path("film.mkv");
    let args = ["-nostdin", "-v", "error", "-i", &plain, "-i", meta.to_str().unwrap(), "-map_metadata", "1", "-c", "copy", film.to_str().unwrap()];
    assert!(Command::new("ffmpeg").args(args).status().unwrap().success());
    let (film, third) = (film.to_str().unwrap().to_string(), p.film("third.mkv", 31.0, &["eng"]));
    let mut c = p.player();
    open(&mut c, &[&film, &plain]);
    let names: Vec<_> = c.state().chapters.iter().map(|c| (c.title.as_str(), c.start)).collect();
    assert_eq!((names[0], names[2], names.len()), (("Opening", 0.0), ("End", 20.0), 3));
    c.apply(C::ChapterBy { by: 1 });
    until(&mut c, 3.0, "second chapter", |s| s.chapter == Some(1) && s.position >= 10.0);
    c.apply(C::Chapter { to: 2 });
    until(&mut c, 3.0, "last chapter", |s| s.chapter == Some(2) && s.position >= 20.0);

    c.apply(C::Open { items: vec![third], add: true });
    assert_eq!(c.state().title, "film", "adding does not interrupt");
    let titles = |s: &State| s.queue.iter().map(|e| e.title.clone()).collect::<Vec<_>>();
    let id = |s: &State, t: &str| s.queue.iter().find(|e| e.title == t).unwrap().id;
    let move_third = C::MoveEntry { id: id(c.state(), "third"), to: 0 };
    c.apply(move_third);
    assert_eq!(titles(c.state()), ["third", "film", "plain"]);
    let remove = C::RemoveEntry { id: id(c.state(), "film") };
    c.apply(remove);
    until(&mut c, 5.0, "the one after it", |s| s.title == "plain" && s.status == Status::Playing);
    let play = C::PlayEntry { id: id(c.state(), "third") };
    c.apply(play);
    until(&mut c, 5.0, "the chosen one", |s| s.title == "third" && s.status == Status::Playing);
    c.apply(C::Shuffle { on: true });
    assert!(c.state().shuffle);
    c.apply(C::HardwareDecoding { on: false });
    c.apply(C::Output { name: "null".into() });
    until(&mut c, 3.0, "the output", |s| s.heard_on == "null");
    assert!(c.state().notice.is_none(), "{:?}", c.state().notice);
    let last = [id(c.state(), "third"), id(c.state(), "plain")];
    last.into_iter().for_each(|id| c.apply(C::RemoveEntry { id }));
    until(&mut c, 3.0, "nothing open", |s| s.status == Status::Idle && s.queue.is_empty() && s.tracks.is_empty());
}

fn brings_added_files_back(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["eng"]);
    let (srt, sound) = (p.path("notes of mine, v2.srt"), p.film("commentary.mka", 40.0, &["eng", "deu"]));
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:30,000\nhello\n").unwrap();
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::AddSubtitle { file: srt.to_str().unwrap().into() });
    c.apply(C::AddAudio { file: sound });
    let added = |s: &State| [TrackKind::Subtitle, TrackKind::Audio].iter().all(|k| s.tracks.iter().any(|t| t.kind == *k && t.external && t.selected));
    until(&mut c, 3.0, "both added", added);
    close(c);
    let mut c = p.player();
    open(&mut c, &[&film]);
    until(&mut c, 3.0, "both back and chosen", added);
    close(c);
    std::fs::remove_file(&srt).unwrap();
    let mut c = p.player();
    open(&mut c, &[&film]);
    assert_eq!(c.state().selected(TrackKind::Subtitle), 0, "a lost file does not stop the film");
}

/// Serves one file over HTTP, the simplest way.
/// yt-dlp as the tests have it: tools/stand-ins/yt-dlp, which asks no site.
fn standin_ytdlp() -> anuvox_core::online::Ytdlp {
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/stand-ins/yt-dlp").canonicalize().unwrap();
    anuvox_core::online::Ytdlp { program, options: vec![] }
}

fn serve(file: &str) -> String {
    use std::io::{BufRead, BufReader, Write};
    let (data, server) = (std::fs::read(file).unwrap(), std::net::TcpListener::bind("127.0.0.1:0").unwrap());
    let address = format!("http://{}/a%20film.mkv", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut s in server.incoming().flatten() {
            BufReader::new(&s).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).for_each(drop);
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len()).ok();
            s.write_all(&data).ok();
        }
    });
    address
}

fn plays_an_address(connect: Connect) {
    let p = Place::new(connect);
    let address = serve(&p.film("film.mkv", 30.0, &["eng"]));
    let mut c = p.player();
    open(&mut c, &[&address]);
    assert!((c.state().duration - 30.0).abs() < 0.2);
    c.apply(C::Volume { to: 70.0 });
    run(&mut c, 0.2);
    close(c);
    let library = Library::open(&p.database()).unwrap();
    assert_eq!(library.recent(1).unwrap()[0].key, format!("url:{address}"));
}

fn plays_and_dubs_a_film_from_the_internet(connect: Connect) {
    let p = Place::new(connect);
    // mpv takes only web addresses from yt-dlp, as sites give.
    let film = serve(&p.film("film.mkv", 40.0, &["jpn"]));
    let link = format!("https://stand.in/watch?v=x&f={film}&d=40&lang=ja");
    let mut c = p.player();
    let maker = Maker::default();
    c.use_dubber(Box::new(maker.clone()));
    open(&mut c, &[&link]);
    assert!((c.state().duration - 40.0).abs() < 0.2, "{} {:?} {:?}", c.state().duration, c.state().notice, c.state().status);
    until(&mut c, 5.0, "the site has answered", |s| s.site.as_ref().is_some_and(|s| s.heights == [360, 720] && s.language.as_deref() == Some("ja")));
    assert_eq!(c.state().quality, Some(anuvox_core::config::Quality::Best));
    // Another quality: it goes on from where it was, and is kept for this film.
    c.apply(C::Seek { to: 20.0, rough: false });
    until(&mut c, 3.0, "at 20 s", |s| (19.5..22.0).contains(&s.position));
    c.apply(C::Quality { to: anuvox_core::config::Quality::P360 });
    until(&mut c, 10.0, "playing again where it was", |s| s.status == Status::Playing && (19.5..23.0).contains(&s.position));
    assert_eq!(c.state().quality, Some(anuvox_core::config::Quality::P360));
    // Dubbed like a file: the studio gets the address and the film's key.
    c.apply(C::Sound { to: Sound::Dub("bn".into()) });
    let wish = maker.last().unwrap();
    assert_eq!((wish.film.to_string_lossy().as_ref(), wish.key.as_str()), (link.as_str(), anuvox_core::online::key(&link).as_str()));
    close(c);
    let library = Library::open(&p.database()).unwrap();
    assert_eq!(library.item(&anuvox_core::online::key(&link)).unwrap().unwrap().quality.as_deref(), Some("360"));
    // What cannot be played says why, in plain words.
    let mut c = p.player();
    c.apply(C::Open { items: vec!["https://stand.in/unsupported".into()], add: false });
    until(&mut c, 10.0, "told why", |s| notice(s).contains("not one that Anuvox can play from"));
}

fn plays_on_when_a_site_refuses_a_format(connect: Connect) {
    let p = Place::new(connect);
    let film = serve(&p.film("film.mkv", 40.0, &["jpn"]));
    let link = format!("https://stand.in/watch?v=y&f={film}&d=40&refuse=251");
    let mut c = p.player();
    open(&mut c, &[&link]);
    // mpv would play the picture without the sound it could not open; another sound is taken.
    let sound = |s: &State| s.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.selected).and_then(|t| t.title.clone()).unwrap_or_default();
    until(&mut c, 15.0, "playing with another sound", |s| s.status == Status::Playing && sound(s).starts_with("good"));
    assert!((c.state().duration - 40.0).abs() < 0.2, "{}", c.state().duration);
    assert!(!notice(c.state()).contains("Cannot play"), "{}", notice(c.state()));
    close(c);
}

fn a_dub_replaces_reading(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["jpn"]);
    std::fs::write(p.path("film.en.srt"), "1\n00:00:01,000 --> 00:00:30,000\nhello\n").unwrap();
    let shown = |c: &Controller| c.state().selected(TrackKind::Subtitle);
    let mut c = p.player();
    open(&mut c, &[&film]);
    assert_eq!(shown(&c), 1, "subtitles with the film's name load by themselves");
    c.apply(C::Seek { to: 20.0, rough: true });
    until(&mut c, 3.0, "near 20 s", |s| (19.0..22.0).contains(&s.position));
    drop(c);
    p.dub(&film, "bn", &[2.0]);
    let library = Library::open(&p.database()).unwrap();
    library.clear_history().unwrap();
    let mut c = p.player();
    open(&mut c, &[&film]);
    run(&mut c, 0.2);
    assert_eq!((shown(&c), c.state().tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).count()), (0, 1));
    c.apply(C::NextSubtitle);
    until(&mut c, 3.0, "asked for", |s| s.selected(TrackKind::Subtitle) == 1);
    close(c);
    let mut c = p.player();
    open(&mut c, &[&film]);
    run(&mut c, 0.2);
    assert_eq!(shown(&c), 1, "and then remembered");
}

fn subtitles_that_came_by_themselves_go_with_the_original(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["jpn"]);
    std::fs::write(p.path("film.en.srt"), "1\n00:00:01,000 --> 00:00:30,000\nhello\n").unwrap();
    let mut c = p.player();
    open(&mut c, &[&film]);
    let shown = |n| move |s: &State| s.selected(TrackKind::Subtitle) == n;
    until(&mut c, 2.0, "subtitles", shown(1));
    p.dub(&film, "bn", &[2.0]);
    let dub = || C::Sound { to: Sound::Dub("bn".into()) };
    for _ in 0..2 {
        c.apply(dub());
        until(&mut c, 2.0, "no reading with a dub", shown(0));
        c.apply(C::Sound { to: Sound::Original });
        until(&mut c, 2.0, "back with the original", shown(1));
    }
    run(&mut c, 0.2);
    close(c);
    let key = media::identity(Path::new(&film)).unwrap();
    assert_eq!(Library::open(&p.database()).unwrap().item(&key).unwrap().unwrap().subtitle, None, "nothing of that was the user's choice");
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::Subtitle { track: 1 });
    until(&mut c, 2.0, "chosen by hand", shown(1));
    c.apply(dub());
    run(&mut c, 0.3);
    assert!(shown(1)(c.state()), "what the user has chosen stays");
}

fn usual_keys_work(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["eng"]);
    let mut c = p.player();
    open(&mut c, &[&film]);
    let mut press = |key: &str, what: &str, done: fn(&State) -> bool| {
        c.apply(C::Press { key: key.into() });
        until(&mut c, 2.0, what, done);
    };
    press("SPACE", "paused", |s| s.status == Status::Paused);
    press("SPACE", "playing", |s| s.status == Status::Playing);
    press("m", "muted", |s| s.muted);
    press("f", "full screen", |s| s.fullscreen);
    press("ESC", "window again", |s| !s.fullscreen);
    press("]", "faster", |s| s.speed > 1.0);
}

fn shows_a_new_place_at_once(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["eng"]);
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::Seek { to: 30.0, rough: false });
    let end = Instant::now() + Duration::from_millis(600);
    while Instant::now() < end {
        assert!((30.0..32.0).contains(&c.state().position), "the position jumps back to {}", c.state().position);
        assert!(c.tick());
    }
    c.apply(C::Skip { by: -100.0, rough: false });
    assert_eq!(c.state().position, 0.0);
    assert_eq!((c.state().picture.width, c.state().picture.height), (64, 64));
}

fn a_wrong_name_does_not_end_the_film(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["eng"]);
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::Open { items: vec!["some words".into()], add: false });
    run(&mut c, 0.3);
    assert_eq!((c.state().title.as_str(), c.state().status, c.state().queue.len()), ("film", Status::Playing, 1));
    assert!(c.state().notice.as_ref().unwrap().1.contains("some words"));
}

fn play_goes_on_with_the_last_queue(connect: Connect) {
    let p = Place::new(connect);
    let films = [p.film("1.mkv", 30.0, &["eng"]), p.film("2.mkv", 31.0, &["eng"])];
    let mut c = p.player();
    open(&mut c, &[&films[0], &films[1]]);
    c.apply(C::Next);
    until(&mut c, 5.0, "second", |s| s.title == "2" && s.status == Status::Playing);
    close(c);
    let mut c = p.player();
    c.apply(C::Play);
    until(&mut c, 5.0, "second again", |s| s.title == "2" && s.status == Status::Playing && s.queue.len() == 2);
    c.apply(C::Close);
    until(&mut c, 5.0, "closed", |s| s.status == Status::Idle && s.queue.is_empty() && s.title.is_empty());
    c.apply(C::Play);
    until(&mut c, 5.0, "back once more", |s| s.title == "2" && s.status == Status::Playing && s.queue.len() == 2);
    c.apply(C::Close);
    c.apply(C::ClearHistory);
    c.apply(C::Play);
    assert_eq!(c.state().notice.as_ref().unwrap().1, "nothing was open last time");
    close(c);
}

fn new_settings_reach_the_running_film(connect: Connect) {
    let p = Place::new(connect);
    let films = [p.film("1.mkv", 40.0, &["eng", "jpn"]), p.film("2.mkv", 41.0, &["eng", "jpn"])];
    let mut c = p.player();
    let (send, changes) = std::sync::mpsc::channel();
    c.follow_settings(changes);
    open(&mut c, &[&films[0], &films[1]]);
    assert_eq!(c.state().selected(TrackKind::Audio), 1);
    let mut player = p.config.clone();
    (player.audio_languages, player.subtitle_size, player.subtitle_box) = (vec!["ja".into()], 1.5, true);
    let dub = DubConfig { duck_level: 0.3, ..Default::default() };
    send.send(Settings { player, dub, show_notices: false, silent: true, ytdlp: standin_ytdlp() }).unwrap();
    until(&mut c, 2.0, "bigger subtitles", |s| s.subtitle_size == 1.5 && s.under_dub == 0.3);
    assert!(c.state().notice.is_none(), "{:?}", c.state().notice);
    assert_eq!(c.state().selected(TrackKind::Audio), 1, "the running film keeps its track");
    c.apply(C::Next);
    until(&mut c, 5.0, "the next film follows", |s| s.title == "2" && s.selected(TrackKind::Audio) == 2);
}

#[cfg(feature = "libmpv")]
#[test]
fn a_wrong_option_of_the_user_does_not_stop_mpv() {
    use anuvox_player::inside::MpvInside;
    let own = [("sub-font-size", "50"), ("no-such-thing", "1")].map(|(k, v)| (k.to_string(), v.to_string()));
    let (mut mpv, refused) = MpvInside::start_with(&[("vo", "null"), ("ao", "null")], &own).unwrap();
    assert!(refused.len() == 1 && refused[0].contains("no-such-thing"), "{refused:?}");
    assert_eq!(mpv.get("sub-font-size").unwrap(), 50.0);
}

fn forgets_also_the_open_film(connect: Connect) {
    let p = Place::new(connect);
    let (film, next) = (p.film("film.mkv", 40.0, &["eng"]), p.film("other/next.mkv", 41.0, &["eng"]));
    let mut c = p.player();
    open(&mut c, &[&film]);
    c.apply(C::Pause);
    c.apply(C::ClearHistory);
    run(&mut c, 5.5); // longer than it takes to note the place again
    close(c);
    let library = Library::open(&p.database()).unwrap();
    assert!(library.recent(9).unwrap().is_empty(), "the open film is back in the history");
    let mut c = p.player();
    c.apply(C::Play);
    assert_eq!(c.state().notice.as_ref().unwrap().1, "nothing was open last time");
    open(&mut c, &[&next]);
    close(c);
    assert_eq!(library.recent(9).unwrap().len(), 1, "the next film is noted as usual");
}

fn takes_subtitles_that_come_with_their_film(connect: Connect) {
    let p = Place::new(connect);
    let (film, srt) = (p.film("film.mkv", 40.0, &["eng"]), p.path("words.srt"));
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:30,000\nhello\n").unwrap();
    let mut c = p.player();
    c.apply(C::Open { items: vec![film], add: false });
    c.apply(C::AddSubtitle { file: srt.to_str().unwrap().into() });
    until(&mut c, 5.0, "film with subtitles", |s| s.status == Status::Playing && s.tracks.iter().any(|t| t.kind == TrackKind::Subtitle && t.external && t.selected));
    assert!(c.state().notice.is_none(), "{:?}", c.state().notice);
}

/// Makes dubs by saying so.
#[derive(Clone, Default)]
struct Maker {
    wishes: Arc<Mutex<Vec<Option<Wish>>>>,
    news: Arc<Mutex<Vec<News>>>,
}

impl Dubber for Maker {
    fn wish(&mut self, wish: Option<Wish>) {
        self.wishes.lock().unwrap().push(wish);
    }
    fn news(&mut self) -> Option<News> {
        let mut n = self.news.lock().unwrap();
        (!n.is_empty()).then(|| n.remove(0))
    }
}

impl Maker {
    fn last(&self) -> Option<Wish> {
        self.wishes.lock().unwrap().last().cloned().flatten()
    }
    fn say(&self, news: News) {
        self.news.lock().unwrap().push(news);
    }
    fn grow(&self, p: &Place, film: &str, starts: &[f64], ready: (f64, f64)) {
        let dub = Arc::new(p.lines("bn", starts, Some(vec![ready])));
        self.say(News::Grown { key: media::identity(Path::new(film)).unwrap(), dub, step: Step::Speaking, done: 0.5 });
    }
}

fn waits_for_a_dub_and_goes_on_with_it(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 60.0, &["jpn"]);
    let mut c = p.player();
    let (maker, script) = (Maker::default(), Arc::new(Mutex::new(vec![])));
    c.use_dubber(Box::new(maker.clone()));
    let seen = script.clone();
    c.show_script_with(Box::new(move |d| seen.lock().unwrap().push(d.map_or(0, |d| d.lines.len()))));
    open(&mut c, &[&film]);
    assert!(c.state().dubs.is_empty() && c.state().can_dub && maker.last().is_none(), "nothing is made unasked");
    c.apply(C::Seek { to: 10.0, rough: false });
    run(&mut c, 0.3);
    c.apply(C::Sound { to: Sound::Dub("bn".into()) });
    let wish = maker.last().unwrap();
    assert!((10.0..11.0).contains(&wish.want.position) && !wish.want.whole && wish.target == "bn", "{wish:?}");
    until(&mut c, 2.0, "the film waits", |s| s.waiting_for_dub && s.status == Status::Playing);
    run(&mut c, 0.2);
    let at = c.state().position;
    // Some seconds are not enough to go on: it would stand still again at once.
    maker.grow(&p, &film, &[12.0], (9.0, 13.5));
    run(&mut c, 0.4);
    assert!(c.state().waiting_for_dub && (c.state().position - at).abs() < 0.05, "stands still at {at}");
    assert_eq!(c.state().dubs, ["bn"]);
    maker.grow(&p, &film, &[12.0, 18.0], (9.0, 22.0));
    until(&mut c, 2.0, "it goes on", |s| !s.waiting_for_dub && s.position > at + 0.1 && s.status == Status::Playing);
    c.apply(C::Seek { to: 18.2, rough: false });
    run(&mut c, 0.4);
    assert!(c.original_level() < 0.2, "the line that came later is heard: {}", c.original_level());
    assert!(!c.state().waiting_for_dub, "what is ready plays to its end");
    until(&mut c, 2.0, "the jump is passed on", |_| maker.last().is_some_and(|w| w.want.jumps == 1 && w.want.position > 18.0));
    c.apply(C::Seek { to: 21.0, rough: false });
    until(&mut c, 3.0, "waits again at the end of what is ready", |s| s.waiting_for_dub && (21.5..22.1).contains(&s.position));
    let dub = Arc::new(p.lines("bn", &[12.0, 18.0, 30.0], None));
    maker.say(News::Finished { key: wish.key.clone(), dub });
    until(&mut c, 2.0, "all of it", |s| s.making.is_none() && !s.waiting_for_dub && s.position > 22.2);
    assert_eq!((c.state().status, *script.lock().unwrap().last().unwrap()), (Status::Playing, 3));
    assert!(c.state().notice.is_none(), "{:?}", c.state().notice);
}

fn a_dub_is_made_from_subtitles_or_by_listening(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 60.0, &["jpn"]);
    let mut c = p.player();
    let maker = Maker::default();
    c.use_dubber(Box::new(maker.clone()));
    open(&mut c, &[&film]);
    c.apply(C::Sound { to: Sound::Dub("bn".into()) });
    assert_eq!(maker.last().unwrap().origin, Origin::Best, "the maker knows best, unless told");
    let mut dub = p.lines("bn", &[5.0], Some(vec![(0.0, 8.0)]));
    dub.subtitles = Some(Source { pick: Pick::Track(0), language: Some("en".into()) });
    maker.say(News::Grown { key: media::identity(Path::new(&film)).unwrap(), dub: Arc::new(dub), step: Step::Speaking, done: 0.1 });
    until(&mut c, 2.0, "it says where the words come from", |s| s.dub_from.as_deref() == Some("the English subtitles"));
    // Subtitles that cannot be used: the dub goes on as it was made, and the user is told.
    c.apply(C::DubFrom { subtitles: true });
    let wish = maker.last().unwrap();
    assert_eq!(wish.origin, Origin::Subtitles(None));
    maker.say(News::Failed {
        key: wish.key.clone(),
        target: "bn".into(),
        captions: false,
        reason: "its subtitles cannot be used (they belong to another cut of the film)".into(),
        again_in: None,
    });
    until(&mut c, 2.0, "it goes on by listening", |s| s.notice.as_ref().is_some_and(|n| n.1.starts_with("Its subtitles cannot be used") && n.1.ends_with("listened to instead")));
    let (wish, making) = (maker.last().unwrap(), c.state().making.clone().unwrap());
    assert!(wish.origin == Origin::Best && making.problem.is_none() && making.here, "{wish:?} {making:?}");
    c.apply(C::DubFrom { subtitles: false });
    let wish = maker.last().unwrap();
    assert!(wish.origin == Origin::Speech && wish.target == "bn" && !wish.want.whole, "{wish:?}");
    c.apply(C::Sound { to: Sound::Original });
    assert!(c.state().dub_from.is_none() && c.state().making.is_none());
    c.apply(C::PrepareDub { to: "bn".into() });
    assert_eq!(maker.last().unwrap().origin, Origin::Speech, "for this film, until told otherwise");
}

fn chooses_between_versions_of_a_dub(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 60.0, &["jpn"]);
    let key = media::identity(Path::new(&film)).unwrap();
    let cache = p.cache();
    let old = Dub { made_with: "api:Some service:a-model:v1 + omnivoice:m.gguf:male, elderly:1:16".into(), ..p.lines("bn", &[5.0, 9.0], None) };
    let new = Dub { made_with: "new + omnivoice:m.gguf:female, child:1:16".into(), ..p.lines("bn", &[5.0], Some(vec![(0.0, 20.0)])) };
    cache.save_dub(&key, &old).unwrap();
    cache.save_dub(&key, &new).unwrap();
    let mut c = p.player();
    let maker = Maker::default();
    c.use_dubber(Box::new(maker.clone()));
    open(&mut c, &[&film]);
    c.apply(C::Sound { to: Sound::Dub("bn".into()) });
    let v = c.state().versions.clone();
    assert_eq!(v.len(), 2);
    assert!(v[0].heard && !v[1].heard && v[0].about == "female, child voice, by listening" && !v[0].whole && v[1].whole, "{v:?}");
    assert_eq!(v[1].about, "male, elderly voice, by listening, translated by Some service", "a translator other than Claude Code is named");
    assert_eq!(maker.last().unwrap().version, None, "the newest goes on as the settings say");
    // The older one, which is whole: nothing is made for it.
    c.apply(C::UseDub { id: v[1].id });
    let s = c.state();
    assert!(s.versions[1].heard && s.making.is_none() && maker.last().is_none() && s.dub_ready.len() == 1 && s.dub_ready[0].1 > 59.0, "{:?} {:?}", s.versions, s.dub_ready);
    c.apply(C::Sound { to: Sound::Original });
    c.apply(C::Sound { to: Sound::Dub("bn".into()) });
    assert!(c.state().versions[1].heard, "chosen for this film, also after the original was heard");
    c.apply(C::DeleteDub { id: v[1].id });
    assert!(c.state().versions.len() == 2 && c.state().notice.as_ref().is_some_and(|n| n.1.contains("is heard")));
    // The newer one is partial: only it may be gone on with.
    c.apply(C::UseDub { id: v[0].id });
    let wish = maker.last().unwrap();
    assert_eq!((wish.version.as_deref(), wish.origin), (Some(new.made_with.as_str()), Origin::Speech));
    c.apply(C::StopDub);
    c.apply(C::DeleteDub { id: v[1].id });
    assert_eq!(c.state().versions.iter().map(|v| v.id).collect::<Vec<_>>(), [v[0].id]);
    // It was heard as Japanese; it speaks Korean: listened to anew, as the settings say.
    assert_eq!(c.state().dub_spoken.as_deref(), Some("ja"));
    c.apply(C::Spoken { language: "ko".into() });
    let wish = maker.last().unwrap();
    assert!(wish.source.as_deref() == Some("ko") && wish.version.is_none() && wish.origin == Origin::Best, "{wish:?}");
    c.apply(C::Spoken { language: String::new() });
    assert_eq!(maker.last().unwrap().source.as_deref(), Some(""), "found by listening again");
    c.apply(C::Voices { each: true });
    assert_eq!(maker.last().unwrap().voices, Some(true));
    // A version chosen goes on as it was made, whatever was asked for since: this one with a
    // voice for each speaker, heard as Korean.
    let korean =
        Dub { made_with: "new + omnivoice:m.gguf:female, child:1:16 + speakers:p voices-1 + spoken ko".into(), speakers: true, ..p.lines("bn", &[5.0], Some(vec![(0.0, 20.0)])) };
    cache.save_dub(&key, &korean).unwrap();
    let korean_id = cache.dubs(&key).unwrap().into_iter().find(|d| d.dub.made_with == korean.made_with).unwrap().id;
    c.apply(C::Voices { each: false });
    c.apply(C::UseDub { id: korean_id });
    let wish = maker.last().unwrap();
    assert_eq!((wish.version.as_deref(), wish.voices, wish.source.as_deref()), (Some(korean.made_with.as_str()), Some(true), Some("ko")), "{wish:?}");
    c.apply(C::UseDub { id: v[0].id });
    let wish = maker.last().unwrap();
    assert_eq!((wish.voices, wish.source.as_deref()), (Some(false), Some("")), "found by listening, one voice: {wish:?}");
    // Another partial version than the one being made can go.
    c.apply(C::DeleteDub { id: korean_id });
    assert!(c.state().versions.iter().all(|v| v.id != korean_id), "{:?} {:?}", c.state().versions, c.state().notice);
}

fn never_stands_still_without_need(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 60.0, &["jpn"]);
    let mut c = p.player();
    let maker = Maker::default();
    c.use_dubber(Box::new(maker.clone()));
    open(&mut c, &[&film]);
    let dub = || C::Sound { to: Sound::Dub("bn".into()) };
    let held = |c: &mut Controller| until(c, 2.0, "it waits", |s| s.waiting_for_dub);
    let runs = |c: &mut Controller, why: &str| {
        let at = c.state().position;
        until(c, 2.0, why, |s| !s.waiting_for_dub && s.position > at + 0.3);
    };
    c.apply(dub());
    held(&mut c);
    // Pausing while it waits is a pause, also when the dub is ready meanwhile.
    c.apply(C::TogglePause);
    assert_eq!((c.state().status, c.state().waiting_for_dub), (Status::Paused, false));
    maker.grow(&p, &film, &[2.0], (0.0, 20.0));
    run(&mut c, 0.4);
    assert_eq!(c.state().status, Status::Paused);
    c.apply(C::TogglePause);
    runs(&mut c, "playing on");
    c.apply(C::Seek { to: 30.0, rough: false });
    held(&mut c);
    c.apply(C::Mode { to: Mode::Original });
    runs(&mut c, "the original needs no dub");
    c.apply(C::Mode { to: Mode::Dub });
    held(&mut c);
    c.apply(C::Speed { to: 1.5 });
    runs(&mut c, "no dub at this speed");
    c.apply(C::Speed { to: 1.0 });
    held(&mut c);
    let key = maker.last().unwrap().key;
    let again_in = Some(Duration::from_secs(900));
    maker.say(News::Failed { key, target: "bn".into(), captions: false, reason: "Claude: limit".into(), again_in });
    runs(&mut c, "a problem does not stop the film");
    assert!(notice(c.state()).contains("limit. Trying again in 15 minutes"), "{}", notice(c.state()));
    assert_eq!(c.state().making.as_ref().unwrap().problem.as_deref(), Some("Claude: limit"));
    // Asking again counts as new, so it is tried at once.
    c.apply(dub());
    assert_eq!(maker.last().unwrap().again, 1);
    // So does a key entered after a failure; without a problem it changes nothing.
    maker.say(News::Failed { key: maker.last().unwrap().key, target: "bn".into(), captions: false, reason: "S has no key yet".into(), again_in: Some(Duration::from_secs(60)) });
    runs(&mut c, "the key is missing");
    c.apply(C::DubAgain);
    assert_eq!(maker.last().unwrap().again, 2);
    c.apply(C::DubAgain);
    assert_eq!(maker.last().unwrap().again, 2, "no problem now");
    held(&mut c);
    c.apply(C::GoOn);
    runs(&mut c, "the user does not want to wait");
    c.apply(C::Sound { to: Sound::Original });
    assert!(maker.last().is_none() && c.state().making.is_none(), "nobody listens, so nothing is made");
}

fn a_dub_goes_with_its_film(connect: Connect) {
    let p = Place::new(connect);
    let films = [p.film("a/1.mkv", 40.0, &["jpn"]), p.film("b/2.mkv", 41.0, &["jpn"])];
    let maker = Maker::default();
    let player = || {
        let mut c = p.player();
        c.use_dubber(Box::new(maker.clone()));
        c
    };
    let mut c = player();
    open(&mut c, &[&films[0], &films[1]]);
    c.apply(C::Sound { to: Sound::Dub("bn".into()) });
    let part = p.lines("bn", &[2.0], Some(vec![(0.0, 20.0)]));
    p.cache().save_dub(&maker.last().unwrap().key, &part).unwrap();
    c.apply(C::Next);
    assert!(maker.last().is_none(), "nothing is made for a film that was left");
    until(&mut c, 5.0, "the next film", |s| s.title == "2" && s.status == Status::Playing);
    assert!(c.state().making.is_none() && c.state().sound == Sound::Original);

    // The whole film goes on being made while another one is watched.
    c.apply(C::PrepareDub { to: "bn".into() });
    assert_eq!(c.state().sound, Sound::Original, "preparing does not change what is heard");
    let wish = maker.last().unwrap();
    assert!(wish.want.whole && wish.key == media::identity(Path::new(&films[1])).unwrap());
    c.apply(C::Previous);
    until(&mut c, 5.0, "the first film", |s| s.title == "1" && s.status != Status::Loading);
    // This one was heard with its dub, which has gaps: it goes on where it was left, and the
    // other one steps aside for it.
    assert_eq!(c.state().sound, Sound::Dub("bn".into()));
    assert!(c.state().making.as_ref().is_some_and(|m| m.here && !m.whole && m.title == "1") && !maker.last().unwrap().want.whole);
    c.apply(C::StopDub);
    assert!(c.state().making.as_ref().is_some_and(|m| !m.here && m.whole && m.title == "2"), "{:?}", c.state().making);
    assert_eq!(maker.last().unwrap().key, wish.key);
    maker.say(News::Finished { key: wish.key, dub: Arc::new(p.lines("bn", &[2.0], None)) });
    until(&mut c, 2.0, "told by its title", |s| s.notice.as_ref().is_some_and(|n| n.1 == "The Bengali dub of 2 is ready") && s.making.is_none());
    assert_eq!((c.state().title.as_str(), maker.last()), ("1", None));
}

fn prepares_one_language_after_the_other(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["jpn"]);
    let (mut c, maker) = (p.player(), Maker::default());
    c.use_dubber(Box::new(maker.clone()));
    open(&mut c, &[&film]);
    ["bn", "hi", "en", "hi"].into_iter().for_each(|l| c.apply(C::PrepareDub { to: l.into() }));
    let made = |maker: &Maker| maker.last().map(|w| w.target);
    assert_eq!(made(&maker).as_deref(), Some("bn"), "the first one is not thrown aside");
    assert_eq!(c.state().dubs_in_line, ["en", "hi"], "each language waits once");
    assert_eq!(notice(c.state()), "Hindi is prepared after Bengali");
    // Watching with a dub goes first; the whole films come back afterwards, in their order.
    c.apply(C::Sound { to: Sound::Dub("en".into()) });
    assert!(maker.last().is_some_and(|w| w.target == "en" && !w.want.whole));
    assert_eq!(c.state().dubs_in_line, ["bn", "hi"]);
    c.apply(C::Sound { to: Sound::Original });
    let wish = maker.last().unwrap();
    assert!(wish.target == "bn" && wish.want.whole);
    maker.say(News::Finished { key: wish.key, dub: Arc::new(p.lines("bn", &[2.0], None)) });
    until(&mut c, 2.0, "the next language", |s| s.making.as_ref().is_some_and(|m| m.language == "hi" && m.here) && s.dubs_in_line.is_empty());
    assert_eq!(made(&maker).as_deref(), Some("hi"));
    close(c);
}

fn makes_subtitles_and_shows_them(connect: Connect) {
    let p = Place::new(connect);
    let film = p.film("film.mkv", 40.0, &["jpn"]);
    let (mut c, maker) = (p.player(), Maker::default());
    c.use_dubber(Box::new(maker.clone()));
    open(&mut c, &[&film]);
    c.apply(C::Sound { to: Sound::Dub("hi".into()) });
    c.apply(C::MakeSubtitles { to: "bn".into() });
    let wish = maker.last().unwrap();
    assert!(wish.captions && wish.target == "bn" && c.state().making.as_ref().is_some_and(|m| m.captions && m.here));
    // The dub that is watched comes back afterwards; other languages wait.
    c.apply(C::MakeSubtitles { to: "en".into() });
    assert_eq!((c.state().subtitles_in_line.clone(), c.state().dubs_in_line.clone()), (vec!["en".to_string()], vec!["hi".to_string()]));
    let cache = p.cache();
    let file = captions::file(&cache, &wish.key, 0, "bn");
    let line = |id: u32| Line { id, start: f64::from(id), end: f64::from(id) + 0.9, text: format!("line {id}"), speaker: None };
    let grow = |lines: u32, whole: bool| {
        let made = captions::Captions { lines: (1..=lines).map(line).collect(), step: Step::Translating, done: if whole { 1.0 } else { 0.5 }, whole };
        captions::save(&cache, &file, &made).unwrap();
        maker.say(News::Captions { key: wish.key.clone(), target: "bn".into(), file: file.clone(), step: made.step, done: made.done, whole });
    };
    grow(3, false);
    let shown =
        |s: &State| s.tracks.iter().any(|t| t.kind == TrackKind::Subtitle && t.selected && t.language.as_deref() == Some("bn") && t.title.as_deref() == Some("Made by Anuvox"));
    until(&mut c, 3.0, "they are listed and shown", shown);
    // Switched off by hand they stay off while they grow.
    c.apply(C::Subtitle { track: 0 });
    until(&mut c, 3.0, "off", |s| s.selected(TrackKind::Subtitle) == 0);
    grow(6, false);
    until(&mut c, 3.0, "the new ones are taken in", |s| s.made_subtitles.len() == 1);
    run(&mut c, 0.3);
    assert_eq!((c.state().selected(TrackKind::Subtitle), c.state().tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).count()), (0, 1), "once, and off");
    c.apply(C::MakeSubtitles { to: "bn".into() });
    until(&mut c, 3.0, "shown again", shown);
    grow(9, true);
    until(&mut c, 3.0, "the next job", |s| s.made_subtitles.iter().any(|m| m.whole) && s.making.as_ref().is_some_and(|m| m.language != "bn"));
    until(&mut c, 3.0, "still shown", shown);
    assert_eq!(notice(c.state()), "The Bengali subtitles of film are ready");
    assert!(maker.last().is_some_and(|w| w.target == "hi" && !w.captions && !w.want.whole), "the dub goes on");
    close(c);
    // They come back with the film, and go when they are deleted.
    let mut c = p.player();
    open(&mut c, &[&film]);
    until(&mut c, 3.0, "shown the next time", shown);
    c.apply(C::DeleteMadeSubtitles);
    until(&mut c, 3.0, "gone", |s| s.made_subtitles.is_empty() && !s.tracks.iter().any(|t| t.kind == TrackKind::Subtitle));
    assert!(!file.exists());
    close(c);
}

fn repeats_a_part_of_one_film_only(connect: Connect) {
    let p = Place::new(connect);
    let (a, b) = (p.film("one/a.mkv", 30.0, &["eng"]), p.film("two/b.mkv", 31.0, &["eng"]));
    p.dub(&a, "bn", &[10.8]);
    let mut c = p.player();
    c.apply(C::MarkPart);
    assert!(notice(c.state()).contains("nothing is open"));
    open(&mut c, &[&a, &b]);
    c.apply(C::Pause);
    let go = |c: &mut Controller, to: f64| {
        c.apply(C::Seek { to, rough: false });
        run(c, 0.4);
    };
    go(&mut c, 12.0);
    c.apply(C::MarkPart);
    c.apply(C::MarkPart);
    assert!(notice(c.state()).contains("too short"));
    // Marked backwards, it is the same part.
    go(&mut c, 10.0);
    c.apply(C::MarkPart);
    let near = |x: f64, y: f64| (x - y).abs() < 0.1;
    let whole = |part: Option<Part>| part.is_some_and(|p| near(p.from, 10.0) && p.to.is_some_and(|to| near(to, 12.0)));
    assert!(whole(c.state().part), "{:?}", c.state().part);
    c.apply(C::Play);
    // Longer than the part twice: without repeating, the film would be beyond it. The dubbed
    // line in it is spoken every time.
    let end = Instant::now() + Duration::from_secs(5);
    let (mut spoken, mut low) = (0, false);
    while Instant::now() < end {
        run(&mut c, 0.02);
        let now = c.original_level() < 0.5;
        spoken += usize::from(now && !low);
        low = now;
        assert!((9.9..12.3).contains(&c.state().position), "at {}", c.state().position);
    }
    assert!(spoken >= 2, "the dub was heard {spoken} times");
    assert!(whole(c.state().part), "the news from mpv changed it: {:?}", c.state().part);
    c.apply(C::Next);
    until(&mut c, 5.0, "the next film", |s| s.title == "b" && s.status == Status::Playing && s.position > 0.0);
    assert_eq!(c.state().part, None);
    go(&mut c, 11.5);
    run(&mut c, 1.2);
    assert!(c.state().position > 12.3, "the part of the first film is repeated in the second");
    // mpv's own command is seen too, and the third press lets go.
    for _ in 0..2 {
        c.apply(C::Press { key: "l".into() });
        run(&mut c, 0.8);
    }
    assert!(c.state().part.is_some_and(|p| p.to.is_some()));
    c.apply(C::MarkPart);
    run(&mut c, 0.3);
    assert_eq!(c.state().part, None);
    c.apply(C::MarkPart);
    c.apply(C::Close);
    assert_eq!(c.state().part, None, "a mark in a film that is closed");
}

fn the_sleep_timer_pauses_and_stops(connect: Connect) {
    let p = Place::new(connect);
    let (a, b) = (p.film("one/a.mkv", 8.0, &["eng"]), p.film("two/b.mkv", 9.0, &["eng"]));
    let mut c = p.player();
    open(&mut c, &[&a, &b]);
    c.apply(C::Sleep { to: Sleep::In(1500.0) });
    assert_eq!(c.state().sleep, Sleep::In(1500.0));
    c.apply(C::Sleep { to: Sleep::In(0.5) });
    assert_eq!(c.state().sleep, Sleep::In(60.0), "whole minutes");
    until(&mut c, 3.0, "paused by the timer", |s| s.status == Status::Paused);
    assert_eq!(c.state().sleep, Sleep::Off);
    c.apply(C::Play);
    run(&mut c, 0.8);
    assert_eq!(c.state().status, Status::Playing, "it pauses once only");
    c.apply(C::Sleep { to: Sleep::In(0.5) });
    c.apply(C::Sleep { to: Sleep::Off });
    run(&mut c, 0.8);
    assert_eq!(c.state().status, Status::Playing, "switched off");
    c.apply(C::Sleep { to: Sleep::End });
    c.apply(C::Seek { to: 7.5, rough: false });
    until(&mut c, 5.0, "stopped at the end", |s| s.status == Status::Idle);
    assert_eq!(c.state().sleep, Sleep::Off);
    run(&mut c, 0.5);
    assert_eq!(c.state().status, Status::Idle, "the next film waits");
    c.apply(C::Play);
    until(&mut c, 5.0, "the next film", |s| s.title == "b" && s.status == Status::Playing);
    // Of a series, opened as one file, the next episode is the one that waits.
    let one = p.film("series/e1.mkv", 8.0, &["eng"]);
    p.film("series/e2.mkv", 9.0, &["eng"]);
    open(&mut c, &[&one]);
    c.apply(C::Sleep { to: Sleep::End });
    c.apply(C::Seek { to: 7.5, rough: false });
    until(&mut c, 5.0, "stopped after the episode", |s| s.status == Status::Idle);
    c.apply(C::Play);
    until(&mut c, 5.0, "the next episode", |s| s.title == "e2" && s.status == Status::Playing);
}
