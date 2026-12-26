//! The studio with stand-ins for every engine (tools/stand-ins): no model, no account, no cost.
#![cfg(unix)]

use anuvox_core::{
    cache::Cache,
    config::{Config, Dirs},
    dubber::{Dubber, News, Wish},
    engine::Audio,
    media,
    pieces::Want,
    prepare::{Dub, Origin},
    wav,
};
use anuvox_studio::Studio;
use std::{
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

struct Place {
    dir: tempfile::TempDir,
    dirs: Dirs,
    film: PathBuf,
}

impl Place {
    fn new(seconds: usize) -> Place {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        let dirs = Dirs { config: at("config"), data: at("data"), cache: at("cache") };
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/stand-ins/settings.sh");
        let settings = Command::new(script).arg(at("stand-ins")).output().unwrap();
        assert!(settings.status.success());
        std::fs::create_dir_all(&dirs.config).unwrap();
        std::fs::write(Config::path(&dirs), settings.stdout).unwrap();
        // Every second sounds different, so that no two windows are taken for the same.
        let samples = (0..seconds * 16_000).map(|n| (n as f32 * (0.2 + (n / 16_000) as f32 * 0.001)).sin() * 0.3).collect();
        let film = at("film.wav");
        wav::write(&film, &Audio { rate: 16_000, samples }).unwrap();
        Place { dirs, film, dir }
    }
    fn behave(&self, how: &str) {
        std::fs::write(self.dir.path().join("stand-ins/profile/behave"), how).unwrap();
    }
    fn asked(&self, profile: &str) -> usize {
        self.count(profile, "log")
    }
    fn count(&self, profile: &str, file: &str) -> usize {
        std::fs::read_to_string(self.dir.path().join("stand-ins").join(profile).join(file)).map_or(0, |t| t.lines().count())
    }
    fn wish(&self, want: Want) -> Wish {
        Wish {
            film: self.film.clone(),
            key: media::identity(&self.film).unwrap(),
            target: "bn".into(),
            track: 0,
            again: 0,
            origin: Origin::Best,
            version: None,
            source: None,
            voices: None,
            captions: false,
            want,
        }
    }
    /// Programs that belong to this place and still run. Every stand-in has its folder somewhere
    /// on its command line or works in one of its files.
    fn running(&self) -> Vec<String> {
        let here = self.dir.path().to_str().unwrap().to_string();
        let mine = std::process::id().to_string();
        let one = |p: std::fs::DirEntry| {
            let text = String::from_utf8_lossy(&std::fs::read(p.path().join("cmdline")).ok()?).replace('\0', " ");
            let environment = std::fs::read(p.path().join("environ")).unwrap_or_default();
            let ours = text.contains(&here) || String::from_utf8_lossy(&environment).contains(&here);
            (ours && p.file_name().to_str() != Some(&mine)).then_some(text)
        };
        std::fs::read_dir("/proc").unwrap().flatten().filter_map(one).collect()
    }
}

/// Waits for news that answers the question.
fn until<T>(s: &mut Studio, seconds: u64, what: &str, mut answer: impl FnMut(News) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        while let Some(n) = s.news() {
            if let Some(t) = answer(n) {
                return t;
            }
        }
        assert!(Instant::now() < end, "not within {seconds} s: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn finished(n: News) -> Option<Arc<Dub>> {
    match n {
        News::Finished { dub, .. } => Some(dub),
        News::Failed { reason, .. } => panic!("{reason}"),
        News::Grown { .. } | News::Captions { .. } => None,
    }
}

#[test]
fn makes_subtitles_without_a_voice_and_a_dub_of_them_asks_for_nothing_more() {
    let p = Place::new(400);
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(Wish { captions: true, ..p.wish(Want { position: 200.0, whole: true, ..Want::default() }) }));
    let file = until(&mut s, 20, "the subtitles", |n| match n {
        News::Captions { file, whole, target, .. } => {
            assert_eq!(target, "bn");
            assert!(!anuvox_core::srt::read(&std::fs::read_to_string(&file).unwrap()).is_empty(), "there is something to show each time");
            whole.then_some(file)
        }
        News::Failed { reason, .. } => panic!("{reason}"),
        _ => None,
    });
    assert_eq!(anuvox_core::captions::language_of(&file).unwrap().code, "bn");
    let cache = Cache::open(&p.dirs.data.join("anuvox.db"), &p.dirs.data.join("clips")).unwrap();
    assert!(cache.dubs(&media::identity(&p.film).unwrap()).unwrap().is_empty(), "no dub was made");
    let asked = p.asked("profile");
    assert!(asked > 0);
    s.wish(Some(p.wish(Want { whole: true, ..Want::default() })));
    until(&mut s, 20, "the dub", finished);
    assert_eq!(p.asked("profile"), asked, "its words were there");
}

#[test]
fn dubs_a_film_from_where_it_is_and_then_all_of_it() {
    let p = Place::new(400);
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(p.wish(Want { position: 200.0, ..Want::default() })));
    let grown = until(&mut s, 20, "the rest of the film", |n| match n {
        News::Grown { dub, .. } => dub.ready_until(200.0).is_some_and(|t| t >= 399.0).then_some(dub),
        n => finished(n),
    });
    assert!(grown.ready_until(10.0).is_none(), "{:?}", grown.ready);
    s.wish(Some(p.wish(Want { whole: true, ..Want::default() })));
    let dub = until(&mut s, 20, "the whole film", finished);
    assert!(dub.ready.is_none() && dub.lines.iter().all(|l| l.clip.is_some() && !l.translation.is_empty()));
    let stored = Cache::open(&p.dirs.data.join("anuvox.db"), &p.dirs.data.join("clips")).unwrap().dubs(&media::identity(&p.film).unwrap()).unwrap();
    assert_eq!((stored.len(), &stored[0].dub), (1, &*dub));
}

/// Serves a file over HTTP on this computer, as a site would.
fn serve(file: &std::path::Path) -> String {
    use std::io::{BufRead, BufReader, Write};
    let (data, server) = (std::fs::read(file).unwrap(), std::net::TcpListener::bind("127.0.0.1:0").unwrap());
    let address = format!("http://{}/sound.wav", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut s in server.incoming().flatten() {
            BufReader::new(&s).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).for_each(drop);
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len()).ok();
            s.write_all(&data).ok();
        }
    });
    address
}

#[test]
fn dubs_a_film_from_the_internet_and_says_why_not_where_it_cannot() {
    let p = Place::new(120);
    let link = format!("https://stand.in/watch?v=x&f={}&d=120", serve(&p.film));
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    let key = anuvox_core::online::key(&link);
    s.wish(Some(Wish { film: link.clone().into(), key: key.clone(), ..p.wish(Want { whole: true, ..Want::default() }) }));
    let dub = until(&mut s, 30, "the whole film", finished);
    assert!(dub.lines.len() > 5 && dub.lines.iter().all(|l| l.clip.is_some()), "{} lines", dub.lines.len());
    let cache = Cache::open(&p.dirs.data.join("anuvox.db"), &p.dirs.data.join("clips")).unwrap();
    assert_eq!(cache.dubs(&key).unwrap().len(), 1, "found under the film's key");
    let fetched = p.dirs.data.join("online").join(format!("{}.mkv", anuvox_core::online::file_stem(&key)));
    assert!(fetched.is_file(), "its sound is kept, so that it is fetched once");
    // An address that cannot be played says why, and is not tried again.
    let bad = "https://stand.in/unsupported";
    s.wish(Some(Wish { film: bad.into(), key: anuvox_core::online::key(bad), ..p.wish(Want::default()) }));
    let (reason, again) = until(&mut s, 10, "the reason", |n| match n {
        News::Failed { reason, again_in, .. } => Some((reason, again_in)),
        _ => None,
    });
    assert!(reason.contains("not one that Anuvox can play from") && again.is_none(), "{reason}");
    drop(s);
    // The translator's Claude Code ends a moment later, on a thread of its own.
    let ended = (0..150).any(|_| {
        p.running().is_empty() || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            false
        }
    });
    assert!(ended, "{:?}", p.running());
}

#[test]
fn the_sound_comes_in_another_format_when_the_site_refuses_one() {
    let p = Place::new(60);
    // The site gives format 251 as an address, refuses it when it is read, and gives the others.
    let link = format!("https://stand.in/watch?v=z&f={}&d=60&refuse=251", serve(&p.film));
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    let key = anuvox_core::online::key(&link);
    s.wish(Some(Wish { film: link.clone().into(), key: key.clone(), ..p.wish(Want { whole: true, ..Want::default() }) }));
    let dub = until(&mut s, 30, "the whole film", finished);
    assert!(dub.lines.len() > 2 && dub.lines.iter().all(|l| l.clip.is_some()), "{} lines", dub.lines.len());
    let folder = p.dirs.data.join("online");
    let mut there: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    there.sort();
    assert_eq!(there, [format!("{}.mkv", anuvox_core::online::file_stem(&key))], "the whole sound, and nothing of the refused one");
    drop(s);
    // The translator's Claude Code ends a moment later, on a thread of its own.
    let ended = (0..150).any(|_| {
        p.running().is_empty() || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            false
        }
    });
    assert!(ended, "{:?}", p.running());
}

#[test]
fn a_used_up_plan_is_left_alone_and_other_errors_are_tried_again() {
    let p = Place::new(60);
    p.behave("limit");
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    let failed = |n| match n {
        News::Failed { reason, again_in, .. } => Some((reason, again_in)),
        _ => None,
    };
    s.wish(Some(p.wish(Want::default())));
    let (reason, again) = until(&mut s, 10, "the limit", failed);
    assert!(reason.contains("hit your limit") && again == Some(Duration::from_secs(900)), "{reason}, {again:?}");
    assert_eq!(p.asked("profile"), 1, "asked once and not again");

    p.behave("broken");
    s.wish(Some(Wish { again: 1, ..p.wish(Want::default()) }));
    let (reason, again) = until(&mut s, 20, "the broken program", failed);
    assert!(reason.contains("translation stopped") && again == Some(Duration::from_secs(60)), "{reason}, {again:?}");

    // Whoever asks again does not have to wait.
    p.behave("");
    s.wish(Some(Wish { again: 2, ..p.wish(Want { whole: true, ..Want::default() }) }));
    until(&mut s, 20, "the dub", finished);
}

#[test]
fn another_profile_counts_from_the_next_question_on() {
    let p = Place::new(700);
    p.behave("0.3");
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(p.wish(Want { whole: true, ..Want::default() })));
    until(&mut s, 20, "first lines", |n| matches!(n, News::Grown { dub, .. } if dub.lines.iter().any(|l| l.clip.is_some())).then_some(()));
    Config::change(&p.dirs, &[(&["translation", "profile"], Some("other".into()))]).unwrap();
    let dub = until(&mut s, 60, "the whole film", finished);
    assert!(p.asked("profile") >= 1 && p.asked("other") >= 1, "{} and {}", p.asked("profile"), p.asked("other"));
    assert!(dub.lines.iter().all(|l| l.clip.is_some()));
}

#[test]
fn a_jump_does_not_throw_away_a_question() {
    let p = Place::new(900);
    p.behave("2");
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(p.wish(Want::default())));
    let end = Instant::now() + Duration::from_secs(10);
    while p.asked("profile") == 0 {
        assert!(Instant::now() < end, "nothing asked");
        std::thread::sleep(Duration::from_millis(20));
    }
    s.wish(Some(p.wish(Want { position: 600.0, jumps: 1, whole: false })));
    until(&mut s, 30, "the new place", |n| match n {
        News::Grown { dub, .. } => dub.ready_until(600.0).is_some_and(|t| t > 610.0).then_some(()),
        n => finished(n).map(drop),
    });
    assert_eq!(p.count("profile", "started"), 1, "the same Claude answers everything");
}

#[test]
fn nothing_goes_on_running_when_it_is_stopped_or_closed() {
    let p = Place::new(400);
    p.behave("60");
    let mut s = Studio::start(&p.dirs, std::sync::Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(p.wish(Want::default())));
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "{what}: {:?}", p.running());
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let claude = || p.running().iter().any(|c| c.contains("stand-ins/claude"));
    wait("the question is asked", &|| p.asked("profile") == 1 && claude());
    s.wish(None);
    wait("stopped", &|| !claude());
    s.wish(Some(p.wish(Want::default())));
    wait("asked again", &|| p.asked("profile") == 2);
    let began = Instant::now();
    drop(s);
    assert!(began.elapsed() < Duration::from_secs(2), "closing took {:?}", began.elapsed());
    wait("closed", &|| !claude());
}

#[test]
fn a_provider_translates_when_the_settings_say_so_and_waits_for_its_key() {
    use anuvox_core::{
        config::{Provider, ProviderKind},
        secrets::{Memory, Secrets, provider_key},
    };
    let p = Place::new(60);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let stand_in = runtime.block_on(anuvox_llm::stand_in::StandIn::start()).unwrap();
    // A provider translates; the assistant still asks Claude Code.
    let provider = Provider { name: "Stand-in".into(), kind: ProviderKind::Openai, base_url: stand_in.openai(), key: true };
    let (_, name) = Config::add_provider(&p.dirs, &provider).unwrap();
    Config::change(&p.dirs, &[(&["translation", "provider"], Some(name.clone().into())), (&["translation", "provider_model"], Some("stand-in-large".into()))]).unwrap();
    let secrets = Arc::new(Memory::default());
    let mut s = Studio::start(&p.dirs, secrets.clone()).unwrap();
    let wish = p.wish(Want { whole: true, ..Want::default() });
    s.wish(Some(wish.clone()));
    // Without its key it says so, and tries again later: entering a key does not change the
    // settings file, which would end a failure that cannot help.
    let (reason, again) = until(&mut s, 20, "the missing key", |n| match n {
        News::Failed { reason, again_in, .. } => Some((reason, again_in)),
        n => finished(n).map(|_| panic!("dubbed without a key")),
    });
    assert!(reason.contains("Stand-in has no key yet") && again.is_some(), "{reason}");
    secrets.set(&provider_key(&name), anuvox_llm::stand_in::KEY).unwrap();
    s.wish(Some(Wish { again: 1, ..wish }));
    let dub = until(&mut s, 30, "the whole film", finished);
    assert!(dub.made_with.starts_with("api:Stand-in:stand-in-large:v1 + "), "{}", dub.made_with);
    assert!(dub.lines.len() > 2 && dub.lines.iter().all(|l| l.translation.starts_with("অনুবাদ ")), "{:?}", dub.lines.first());
    assert_eq!(p.asked("profile"), 0, "Claude Code never stands in");
    assert!(stand_in.requests().iter().all(|r| r.header("authorization") == Some(&format!("Bearer {}", anuvox_llm::stand_in::KEY))));
}

/// Makes the stand-in's provider translate with `model`, its key known.
fn translate_through(p: &Place, stand_in: &anuvox_llm::stand_in::StandIn, model: &str) -> Arc<anuvox_core::secrets::Memory> {
    use anuvox_core::{
        config::{Provider, ProviderKind},
        secrets::{Memory, Secrets, provider_key},
    };
    let provider = Provider { name: "Stand-in".into(), kind: ProviderKind::Openai, base_url: stand_in.openai(), key: true };
    let (_, name) = Config::add_provider(&p.dirs, &provider).unwrap();
    Config::change(&p.dirs, &[(&["translation", "provider"], Some(name.clone().into())), (&["translation", "provider_model"], Some(model.into()))]).unwrap();
    let secrets = Arc::new(Memory::default());
    secrets.set(&provider_key(&name), anuvox_llm::stand_in::KEY).unwrap();
    secrets
}

fn translations_asked(stand_in: &anuvox_llm::stand_in::StandIn) -> usize {
    stand_in.requests().iter().filter(|r| r.method == "POST").count()
}

#[test]
fn an_answer_that_cannot_come_is_not_paid_for_again() {
    let p = Place::new(60);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let stand_in = runtime.block_on(anuvox_llm::stand_in::StandIn::start()).unwrap();
    let secrets = translate_through(&p, &stand_in, "stand-in-cut");
    let mut s = Studio::start(&p.dirs, secrets).unwrap();
    s.wish(Some(p.wish(Want { whole: true, ..Want::default() })));
    let (reason, again) = until(&mut s, 20, "the failure", |n| match n {
        News::Failed { reason, again_in, .. } => Some((reason, again_in)),
        n => finished(n).map(|_| panic!("dubbed from cut-off answers")),
    });
    assert!(reason.contains("cut off") && again.is_none(), "only another model helps: {reason}");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(translations_asked(&stand_in), 1, "asked once, not again and again on the provider's account");
}

#[test]
fn a_film_dubbed_by_claude_code_is_translated_again_by_a_provider_and_keeps_its_dub() {
    let p = Place::new(60);
    let mut s = Studio::start(&p.dirs, Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    let wish = p.wish(Want { whole: true, ..Want::default() });
    s.wish(Some(wish.clone()));
    let first = until(&mut s, 30, "the dub by Claude Code", finished);
    drop(s);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let stand_in = runtime.block_on(anuvox_llm::stand_in::StandIn::start()).unwrap();
    let secrets = translate_through(&p, &stand_in, "stand-in-large");
    let mut s = Studio::start(&p.dirs, secrets).unwrap();
    s.wish(Some(wish));
    let second = until(&mut s, 30, "the dub by the provider", finished);
    assert!(translations_asked(&stand_in) > 0 && second.made_with != first.made_with, "another version, paid by the provider's account");
    let stored = Cache::open(&p.dirs.data.join("anuvox.db"), &p.dirs.data.join("clips")).unwrap().dubs(&media::identity(&p.film).unwrap()).unwrap();
    assert_eq!(stored.len(), 2, "the dub by Claude Code stays");
}

/// The model on this computer translates, with its file from the stand-ins' folder.
fn translate_here(p: &Place) {
    let model = p.dir.path().join("stand-ins/models/llm/stand-in.gguf");
    let place = [
        (&["translation", "provider"][..], Some(anuvox_core::config::THIS_COMPUTER.into())),
        (&["translation", "provider_model"][..], Some(model.to_string_lossy().as_ref().into())),
    ];
    Config::change(&p.dirs, &place).unwrap();
}

#[test]
fn a_film_is_dubbed_on_this_computer_with_no_account_and_nothing_is_left_running() {
    let p = Place::new(60);
    translate_here(&p);
    let mut s = Studio::start(&p.dirs, Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(p.wish(Want { whole: true, ..Want::default() })));
    let dub = until(&mut s, 60, "the whole film", finished);
    assert!(dub.made_with.starts_with("api:This computer:stand-in:v1 + "), "{}", dub.made_with);
    assert!(dub.lines.len() > 2 && dub.lines.iter().all(|l| l.translation.starts_with("অনুবাদ ")), "{:?}", dub.lines.first());
    assert_eq!(p.asked("profile"), 0, "Claude Code never stands in");
    let said = std::fs::read_to_string(p.dirs.cache.join("local-model.log")).unwrap_or_default();
    assert!(said.contains("started with: --model") && said.contains("--host 127.0.0.1") && said.contains("request: /v1/chat/completions"), "{said}");
    // The server ends with the dub that needed it, the studio still running.
    let until = Instant::now() + Duration::from_secs(5);
    while !p.running().is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(p.running().is_empty(), "{:?}", p.running());
    drop(s);
}

#[test]
fn local_only_refuses_engines_elsewhere_until_one_on_this_computer_is_chosen() {
    let p = Place::new(60);
    Config::change(&p.dirs, &[(&["privacy", "local_only"], Some(true.into()))]).unwrap();
    let mut s = Studio::start(&p.dirs, Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(p.wish(Want { whole: true, ..Want::default() })));
    let failed = |s: &mut Studio, what: &str| {
        until(s, 20, what, |n| match n {
            News::Failed { reason, again_in, .. } => Some((reason, again_in)),
            n => finished(n).map(|_| panic!("dubbed off this computer")),
        })
    };
    let (reason, again) = failed(&mut s, "Claude Code refused");
    assert!(reason.contains("Claude Code works off this computer") && reason.contains("local only") && again.is_none(), "only the settings end it: {reason}");
    assert_eq!((p.asked("profile"), p.count("profile", "started")), (0, 0), "Claude Code was never started");
    // A service elsewhere is refused too, a server on this computer is not.
    let provider = anuvox_core::config::Provider { name: "Far".into(), kind: anuvox_core::config::ProviderKind::Openai, base_url: "https://far.invalid/v1".into(), key: false };
    Config::add_provider(&p.dirs, &provider).unwrap();
    Config::change(&p.dirs, &[(&["translation", "provider"], Some("Far".into())), (&["translation", "provider_model"], Some("m".into()))]).unwrap();
    let (reason, _) = failed(&mut s, "the far service refused");
    assert!(reason.contains("Far is not on this computer"), "{reason}");
    translate_here(&p);
    let dub = until(&mut s, 60, "the whole film, made here", finished);
    assert!(dub.made_with.starts_with("api:This computer:"), "{}", dub.made_with);
}

#[test]
fn a_model_on_this_computer_that_cannot_load_says_why() {
    let p = Place::new(30);
    let broken = p.dir.path().join("stand-ins/models/llm/crash.gguf");
    std::fs::write(&broken, "").unwrap();
    Config::change(
        &p.dirs,
        &[(&["translation", "provider"], Some(anuvox_core::config::THIS_COMPUTER.into())), (&["translation", "provider_model"], Some(broken.to_string_lossy().as_ref().into()))],
    )
    .unwrap();
    let mut s = Studio::start(&p.dirs, Arc::new(anuvox_core::secrets::Memory::default())).unwrap();
    s.wish(Some(p.wish(Want { whole: true, ..Want::default() })));
    let reason = until(&mut s, 30, "the failure", |n| match n {
        News::Failed { reason, .. } => Some(reason),
        n => finished(n).map(|_| panic!("dubbed without a model")),
    });
    assert!(reason.contains("failed to load model"), "{reason}");
}
