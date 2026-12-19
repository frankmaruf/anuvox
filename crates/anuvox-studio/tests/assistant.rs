//! The assistant service with stand-ins: Claude Code (tools/stand-ins/claude) and services with
//! a key (anuvox_llm::stand_in). No account, no cost, no real plan, nothing left running.

use anuvox_core::{
    chat::Role,
    config::Dirs,
    library::Library,
    secrets::{Memory, Secrets, provider_key},
};
use anuvox_llm::{
    chat::{Decision, End, Film, FilmLine},
    stand_in::{KEY, StandIn},
};
use anuvox_studio::assistant::{Ask, Assistant, News};
use std::{path::Path, sync::Arc, time::Duration};

struct Place {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    dirs: Dirs,
    server: StandIn,
    _runtime: tokio::runtime::Runtime,
}

impl Place {
    fn new() -> Place {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let dirs = Dirs { config: root.join("config"), data: root.join("data"), cache: root.join("cache") };
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let server = runtime.block_on(StandIn::start()).unwrap();
        let claude = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/stand-ins/claude").canonicalize().unwrap();
        for p in ["one", "two"] {
            std::fs::create_dir_all(root.join(p)).unwrap();
        }
        let config = format!(
            r#"schema = 1
[translation]
profile = "one"

[[claude_profiles]]
name = "one"
config_dir = "{one}"
binary = "{claude}"

[[claude_profiles]]
name = "two"
config_dir = "{two}"
binary = "{claude}"

[[providers]]
name = "Stand-in"
kind = "openai"
base_url = "{openai}"

[[providers]]
name = "Stand-in Claude"
kind = "anthropic"
base_url = "{anthropic}"

[[providers]]
name = "No key yet"
kind = "openai"
base_url = "{openai}"

[[providers]]
name = "Plain"
kind = "openai"
base_url = "http://example.org/v1"
"#,
            one = root.join("one").display(),
            two = root.join("two").display(),
            claude = claude.display(),
            openai = server.openai(),
            anthropic = server.anthropic()
        );
        std::fs::create_dir_all(&dirs.config).unwrap();
        std::fs::write(dirs.config.join("config.toml"), config).unwrap();
        Place { _dir: dir, root, dirs, server, _runtime: runtime }
    }

    fn assistant(&self) -> Assistant {
        let secrets = Memory::default();
        for p in ["Stand-in", "Stand-in Claude"] {
            secrets.set(&provider_key(p), KEY).unwrap();
        }
        Assistant::start(&self.dirs, Arc::new(secrets)).unwrap()
    }

    /// What the panel does: the choice goes into the settings.
    fn choose(&self, backend: &str, model: &str, profile: &str) {
        let v = |s: &str| if s.is_empty() { None } else { Some(s.into()) };
        anuvox_core::config::Config::change(&self.dirs, &[(&["assistant", "backend"], v(backend)), (&["assistant", "model"], v(model)), (&["assistant", "profile"], v(profile))])
            .unwrap();
    }

    fn behave(&self, profile: &str, how: &str) {
        std::fs::write(self.root.join(profile).join("behave"), how).unwrap();
    }

    /// Programs of this place that still run.
    fn running(&self) -> usize {
        let out = std::process::Command::new("pgrep").args(["-f", &self.root.display().to_string()]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).lines().count()
    }
}

fn film() -> Film {
    Film { title: "Aitakute".into(), position: 90.0, duration: 1263.0, lines: vec![FilmLine { start: 10.0, end: 12.0, said: "Aiko, wait".into(), translated: None }] }
}

fn question(a: &Assistant, text: &str) {
    a.ask(Ask::Question { key: "film".into(), text: text.into(), film: film() });
}

/// Waits for the end of an answer; wishes get `decide`.
fn end(a: &Assistant, decide: Decision) -> (News, Vec<News>) {
    let (mut seen, until) = (vec![], std::time::Instant::now() + Duration::from_secs(20));
    while std::time::Instant::now() < until {
        match a.news() {
            Some(News::Wish { wish, .. }) => {
                a.ask(Ask::Decide { id: wish.id.clone(), decision: decide });
                seen.push(News::Wish { key: "film".into(), wish });
            }
            Some(n @ (News::Answered { .. } | News::Failed { .. })) => return (n, seen),
            Some(n) => seen.push(n),
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    panic!("no answer: {seen:?}")
}

fn answer(a: &Assistant) -> String {
    match end(a, Decision::Deny).0 {
        News::Answered { said, end: End::Answered, .. } => said.text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn one_conversation_goes_on_through_every_backend() {
    let p = Place::new();
    let a = p.assistant();
    question(&a, "Who is she?");
    assert_eq!(answer(&a), "You asked: Who is she? Earlier questions: 0.");
    p.choose("Stand-in", "stand-in-large", "");
    question(&a, "And him?");
    assert_eq!(answer(&a), "You asked: And him? Earlier questions: 1.");
    p.choose("Stand-in Claude", "stand-in-large", "");
    question(&a, "Where are they?");
    assert_eq!(answer(&a), "You asked: Where are they? Earlier questions: 2.");
    // Back to Claude Code with another profile: a new session, told what was said.
    p.choose("", "", "two");
    question(&a, "Why?");
    assert_eq!(answer(&a), "You asked: Why? Earlier questions: 0.");
    let heard = std::fs::read_to_string(p.root.join("two/heard")).unwrap();
    a.ask(Ask::History { key: "film".into() });
    let said = loop {
        if let Some(News::History { said, .. }) = a.news() {
            break said;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(said.len(), 8);
    assert!(heard.contains("User: Who is she?") && heard.contains("User: Where are they?"), "{heard}");
    drop(a);
    let c = Library::open(&p.dirs.data.join("anuvox.db")).unwrap().conversation("film").unwrap();
    let by: Vec<&str> = c.said.iter().filter(|s| s.role == Role::Assistant).map(|s| s.by.as_deref().unwrap_or_default()).collect();
    assert_eq!(by, ["claude-code:default", "Stand-in:stand-in-large", "Stand-in Claude:stand-in-large", "claude-code:default"]);
    assert!(c.session.unwrap().profile.ends_with("two"));
    assert_eq!(p.running(), 0, "nothing goes on running");
    assert_eq!(p.server.requests().iter().filter(|r| r.method == "POST").count(), 2);
}

#[test]
fn forgetting_starts_anew_and_broken_settings_are_not_read_as_none() {
    let p = Place::new();
    let a = p.assistant();
    question(&a, "Who is she?");
    answer(&a);
    question(&a, "And him?");
    assert!(answer(&a).ends_with("Earlier questions: 1."));
    a.ask(Ask::Forget { key: "film".into() });
    question(&a, "Who?");
    assert!(answer(&a).ends_with("Earlier questions: 0."), "the process that held it is gone too");
    let file = p.dirs.config.join("config.toml");
    let good = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{good}\n[assistant\n")).unwrap();
    question(&a, "Again?");
    assert!(matches!(end(&a, Decision::Deny).0, News::Failed { why, .. } if why.contains("settings cannot be read")));
}

#[test]
fn a_wish_reaches_the_window_and_a_no_is_kept() {
    let p = Place::new();
    p.behave("one", "write");
    let a = p.assistant();
    question(&a, "Save the names");
    let (n, seen) = end(&a, Decision::Deny);
    assert!(matches!(&n, News::Answered { said, .. } if said.text == "I was not allowed to write the file."), "{n:?}");
    assert!(seen.iter().any(|n| matches!(n, News::Wish { .. })), "{seen:?}");
    assert!(!p.root.join("one/written").exists());
}

#[test]
fn failures_say_why_and_offer_the_others_and_a_stop_stops() {
    let p = Place::new();
    let a = p.assistant();
    p.choose("No key yet", "m", "");
    question(&a, "Hi");
    match end(&a, Decision::Deny).0 {
        News::Failed { why, others, question, .. } => {
            assert!(why.contains("has no key yet") && question == "Hi", "{why}");
            assert_eq!(others, ["Claude Code", "This computer", "Stand-in", "Stand-in Claude", "Plain"]);
        }
        other => panic!("{other:?}"),
    }
    // A key never goes out unencrypted.
    p.choose("Plain", "m", "");
    question(&a, "Hi");
    assert!(matches!(end(&a, Decision::Deny).0, News::Failed { why, .. } if why.contains("without encryption")));
    p.choose("Stand-in", "", "");
    question(&a, "Hi");
    assert!(matches!(end(&a, Decision::Deny).0, News::Failed { why, .. } if why.contains("choose a model")));
    // A stop ends a slow answer; the next question is answered.
    p.choose("", "", "");
    p.behave("one", "slow");
    question(&a, "Long one");
    std::thread::sleep(Duration::from_millis(300));
    a.ask(Ask::Stop);
    assert!(matches!(end(&a, Decision::Deny).0, News::Failed { why, .. } if why == "stopped"));
    p.behave("one", "");
    question(&a, "Short one");
    assert!(answer(&a).starts_with("You asked: Short one"));
    drop(a);
    assert_eq!(p.running(), 0);
}

#[test]
fn local_only_asks_only_what_is_on_this_computer() {
    let p = Place::new();
    let stand_ins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/stand-ins").canonicalize().unwrap();
    let model = p.root.join("model.gguf");
    std::fs::write(&model, "").unwrap();
    anuvox_core::config::Config::change(
        &p.dirs,
        &[
            (&["privacy", "local_only"], Some(true.into())),
            (&["local_model", "program"], Some(stand_ins.join("llama-server").display().to_string().into())),
            (&["local_model", "keep_loaded_seconds"], Some(0.into())),
        ],
    )
    .unwrap();
    let a = p.assistant();
    question(&a, "Hi");
    match end(&a, Decision::Deny).0 {
        News::Failed { why, others, .. } => {
            assert!(why.contains("Claude Code works off this computer") && why.contains("local only"), "{why}");
            assert_eq!(others, ["This computer", "Stand-in", "Stand-in Claude", "No key yet"], "only those on this computer are offered");
        }
        other => panic!("{other:?}"),
    }
    assert!(!p.root.join("one/args").exists() && !p.root.join("one/heard").exists(), "Claude Code was never started");
    p.choose("Plain", "m", "");
    question(&a, "Hi");
    assert!(matches!(end(&a, Decision::Deny).0, News::Failed { why, .. } if why.contains("Plain is not on this computer")));
    // A server on this computer is allowed, and so is the model Anuvox runs itself.
    p.choose("Stand-in", "stand-in-large", "");
    question(&a, "Hi");
    assert!(matches!(end(&a, Decision::Deny).0, News::Answered { .. }));
    p.choose("This computer", &model.display().to_string(), "");
    question(&a, "Hi");
    let n = end(&a, Decision::Deny).0;
    assert!(matches!(&n, News::Answered { said, .. } if said.text.contains("model on this computer")), "{n:?}");
}

#[test]
fn local_only_switched_on_in_the_middle_stops_claude_code_at_once() {
    let p = Place::new();
    let a = p.assistant();
    question(&a, "Hi");
    assert!(matches!(end(&a, Decision::Deny).0, News::Answered { .. }));
    let asked = || std::fs::read_to_string(p.root.join("one/heard")).map_or(0, |t| t.lines().count());
    let before = asked();
    assert!(before > 0, "the stand-in notes each question");
    anuvox_core::config::Config::change(&p.dirs, &[(&["privacy", "local_only"], Some(true.into()))]).unwrap();
    question(&a, "And now?");
    match end(&a, Decision::Deny).0 {
        News::Failed { why, .. } => assert!(why.contains("local only"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(asked(), before, "the Claude Code that was already there was not asked");
}
