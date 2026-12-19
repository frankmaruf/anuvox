//! FR-SEC-005: a key reaches the service it belongs to and nothing else: not the log, even at
//! its most talkative, not the settings file, not the database. A test of its own, since it
//! takes over the process's log.

use anuvox_core::{
    config::{Config, Dirs},
    engine::{TranslateItem, Translator},
    lang,
    secrets::{Memory, Secrets, provider_key},
};
use anuvox_llm::{chat::Film, stand_in::StandIn};
use anuvox_studio::assistant::{Ask, Assistant, News};
use std::{
    io::Write,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<u8>>>);

impl Write for Kept {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_key_is_seen_only_by_its_service() {
    let log = Kept::default();
    let writer = log.clone();
    tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_writer(move || writer.clone()).with_ansi(false).init();
    let dir = tempfile::tempdir().unwrap();
    let dirs = Dirs { config: dir.path().join("c"), data: dir.path().join("d"), cache: dir.path().join("k") };
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let server = runtime.block_on(StandIn::start()).unwrap();
    // A key nobody else knows, so that any copy of it is found.
    let sentinel = "sk-sentinel-5f1c9e3a7b2d";
    std::fs::create_dir_all(&dirs.config).unwrap();
    for (kind, url) in [("openai", server.openai()), ("anthropic", server.anthropic())] {
        std::fs::write(
            dirs.config.join("config.toml"),
            format!(
                "schema = 1\n[assistant]\nbackend = \"S\"\nmodel = \"stand-in-large\"\n[translation]\nprovider = \"S\"\nprovider_model = \"stand-in-large\"\n[[providers]]\nname = \"S\"\nkind = \"{kind}\"\nbase_url = \"{url}\"\n"
            ),
        )
        .unwrap();
        let secrets = Memory::default();
        secrets.set(&provider_key("S"), sentinel).unwrap();
        // The translator gets the same key (FR-AI-006).
        let mut t = anuvox_studio::engines::api_translator(&dirs, &Config::load(&dirs).unwrap(), &secrets, lang::target("bn").unwrap()).unwrap();
        let items = [TranslateItem { id: 1, text: "Hello".into(), seconds: 1.0, too_long: None }];
        let e = runtime.block_on(t.translate(&items)).unwrap_err();
        assert!(e.to_string().contains("did not accept the key") && !format!("{e:#}").contains(sentinel), "{e:#}");
        let a = Assistant::start(&dirs, Arc::new(secrets)).unwrap();
        a.ask(Ask::Question { key: "film".into(), text: "Hi".into(), film: Film { title: "T".into(), ..Film::default() } });
        let until = std::time::Instant::now() + Duration::from_secs(20);
        let end = loop {
            match a.news() {
                Some(n @ (News::Answered { .. } | News::Failed { .. })) => break n,
                _ if std::time::Instant::now() > until => panic!("no answer"),
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        // The stand-in knows another key: the answer is a failure whose words must not show it.
        assert!(matches!(&end, News::Failed { why, .. } if why.contains("did not accept the key") && !why.contains(sentinel)), "{end:?}");
        drop(a);
    }
    assert!(server.requests().iter().any(|r| r.header("authorization").is_some_and(|h| h.contains(sentinel))), "it did reach the service");
    let log = String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned();
    assert!(log.len() > 1000, "the log was written: {} bytes", log.len());
    assert!(!log.contains(sentinel), "the key is in the log");
    let settings = std::fs::read_to_string(dirs.config.join("config.toml")).unwrap();
    assert!(!settings.contains(sentinel));
    let db = std::fs::read(dirs.data.join("anuvox.db")).unwrap_or_default();
    assert!(!db.windows(sentinel.len()).any(|w| w == sentinel.as_bytes()), "the key is in the database");
}
