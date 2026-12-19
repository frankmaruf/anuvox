//! The model on this computer (FR-FUT-002), with `anuvox-stand-in-server` in place of llama.cpp's
//! server: started at the first batch, shared, asked in halves when an answer is cut off, started
//! again when it stopped, and ended when nothing needs it.

use anuvox_core::{
    config::LocalModelConfig,
    engine::{Hopeless, TranslateItem, Translator, translated_by},
    lang,
};
use anuvox_llm::{
    api_translator::ApiTranslator,
    local_server::{self, LocalSpec},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn items(ids: std::ops::Range<u32>) -> Vec<TranslateItem> {
    ids.map(|id| TranslateItem { id, text: format!("line {id}"), seconds: 2.0, too_long: None }).collect()
}

fn spec(dir: &Path, model: &str) -> LocalSpec {
    let file = dir.join("llm").join(model);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "not a model").unwrap();
    LocalSpec::new(env!("CARGO_BIN_EXE_anuvox-stand-in-server").into(), &now(), file, dir.join(format!("{model}.log")))
}

/// Settings that end a server as soon as nobody uses it.
fn now() -> LocalModelConfig {
    LocalModelConfig { keep_loaded_seconds: 0, ..LocalModelConfig::default() }
}

fn log(spec: &LocalSpec) -> String {
    std::fs::read_to_string(&spec.log).unwrap_or_default()
}

/// The server's process number, as it wrote it.
fn pid(spec: &LocalSpec) -> i32 {
    log(spec).lines().find_map(|l| l.strip_prefix("pid ")).and_then(|p| p.trim().parse().ok()).expect("the server wrote its number")
}

fn alive(pid: i32) -> bool {
    // A process that ended but was not yet waited for is no longer running either.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.rsplit(')').next().unwrap_or_default().trim_start().starts_with('Z'))
}

fn gone_soon(pid: i32) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn local(spec: &LocalSpec, settings: &LocalModelConfig) -> ApiTranslator {
    ApiTranslator::local(spec.clone(), settings, lang::target("bn").unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn it_starts_at_the_first_batch_translates_and_ends_with_its_last_user() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(dir.path(), "gemma.gguf");
    let mut t = local(&spec, &now());
    assert_eq!(t.id(), "api:This computer:gemma:v1", "named by the file, not the folder");
    assert_eq!(translated_by(&format!("{} + omnivoice:x", t.id())), Some("This computer"));
    assert!(log(&spec).is_empty(), "nothing starts before there is something to translate");
    assert_eq!(t.translate(&items(1..3)).await.unwrap(), [(1, "অনুবাদ 1".to_string()), (2, "অনুবাদ 2".to_string())]);
    let said = log(&spec);
    assert!(said.contains(&format!("--model {}", spec.model.display())) && said.contains("--host 127.0.0.1") && said.contains("--ctx-size 8192"), "{said}");
    let server = pid(&spec);
    // The assistant on the same model finds the same server.
    let shared = local_server::get(&spec).await.unwrap();
    assert_eq!(pid(&spec), server);
    drop(t);
    assert!(alive(server), "still used");
    drop(shared);
    assert!(gone_soon(server), "ended with its last user");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_off_answer_is_asked_again_in_halves_and_only_so_many_lines_go_along() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(dir.path(), "small-room.gguf");
    let settings = LocalModelConfig { context_lines: 4, ..now() };
    let mut t = local(&spec, &settings);
    // 20 lines are cut off, so are 10; 5 fit.
    let rows = t.translate(&items(1..21)).await.unwrap();
    assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), (1..21).collect::<Vec<_>>());
    for n in 0..3 {
        t.translate(&items(100 + n * 3..103 + n * 3)).await.unwrap();
    }
    // The stand-in writes down what it got every 50 ms.
    let until = Instant::now() + Duration::from_secs(3);
    while log(&spec).lines().filter(|l| l.contains("POST /v1/chat")).count() < 4 && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let turns: Vec<usize> = log(&spec).lines().filter_map(|l| l.split("turns=").nth(1)).filter_map(|n| n.trim().parse().ok()).collect();
    assert!(turns.iter().all(|t| *t <= 4), "instructions, at most one earlier batch of 3 or a half of 5 and its answer, and the batch: {turns:?}");
    let first = log(&spec).lines().find(|l| l.contains("POST /v1/chat")).unwrap_or_default().to_string();
    assert!(first.contains(&format!("max_tokens={}", 256 + 160 * 20)), "an answer has a length it may not pass: {first}");
    // A model that cuts off every answer: halved down to a single line, then only more room helps.
    let cut = crate::spec(dir.path(), "cut.gguf");
    let held = local_server::get(&cut).await.unwrap(); // so that it lives to write down what it got
    let e = local(&cut, &now()).translate(&items(1..5)).await.unwrap_err();
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(held);
    assert!(e.is::<Hopeless>() && e.to_string().contains("[local_model]"), "{e:#}");
    assert_eq!(log(&cut).lines().filter(|l| l.contains("POST /v1/chat")).count(), 3, "four lines, two, one");
    // A server that refuses a request longer than its context, instead of cutting the answer.
    let tiny = crate::spec(dir.path(), "tiny-context.gguf");
    let mut t = local(&tiny, &now());
    assert_eq!(t.translate(&items(1..21)).await.unwrap().len(), 20, "asked again in halves");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_cannot_load_says_why_and_one_that_stopped_is_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let broken = spec(dir.path(), "crash.gguf");
    let e = local(&broken, &now()).translate(&items(1..2)).await.unwrap_err();
    assert!(format!("{e:#}").contains("failed to load model"), "{e:#}");

    let slow = spec(dir.path(), "slow.gguf");
    let mut t = local(&slow, &now());
    t.translate(&items(1..2)).await.unwrap();
    let first = pid(&slow);
    // SAFETY: the stand-in server this test started.
    unsafe { libc::kill(first, libc::SIGKILL) };
    assert!(gone_soon(first));
    t.translate(&items(2..3)).await.unwrap();
    assert_ne!(pid(&slow), first, "started again");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_stays_loaded_a_while_for_the_next_user_and_then_ends() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = spec(dir.path(), "kept.gguf");
    spec.linger = Duration::from_millis(1500);
    let first = local_server::get(&spec).await.unwrap();
    let server = pid(&spec);
    drop(first);
    tokio::time::sleep(Duration::from_millis(700)).await;
    // A jump in the film: the dub begins anew and finds the model loaded.
    let again = local_server::get(&spec).await.unwrap();
    assert_eq!(pid(&spec), server, "not loaded twice");
    drop(again);
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(alive(server), "the wait began anew with the last use");
    assert!(gone_soon(server), "and ended after it");
}

/// Run as a program of its own by the next test: starts a server and waits to be killed.
#[tokio::test(flavor = "multi_thread")]
async fn helper_starts_a_server_and_waits() {
    let Ok(dir) = std::env::var("ANUVOX_TEST_LOCAL_DIR") else { return };
    let s = local_server::get(&spec(Path::new(&dir), "orphan.gguf")).await.unwrap();
    std::fs::write(Path::new(&dir).join("ready"), "").unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    drop(s);
}

#[test]
fn a_killed_anuvox_leaves_no_server_behind() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "helper_starts_a_server_and_waits", "--nocapture"])
        .env("ANUVOX_TEST_LOCAL_DIR", dir.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while !dir.path().join("ready").exists() {
        assert!(Instant::now() < until, "the helper did not start a server");
        std::thread::sleep(Duration::from_millis(50));
    }
    let server = pid(&LocalSpec { log: dir.path().join("orphan.gguf.log"), ..spec(dir.path(), "orphan.gguf") });
    assert!(alive(server));
    child.kill().unwrap(); // SIGKILL: nothing of Anuvox can tidy up
    child.wait().unwrap();
    assert!(gone_soon(server), "the server ended with the one that started it");
}
