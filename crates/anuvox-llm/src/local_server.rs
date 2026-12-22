//! The model on this computer (FR-FUT-002): llama.cpp's server, or another that answers OpenAI's
//! chat API, started by Anuvox when something is to be translated or asked, listening on this
//! computer only, and ended a while after the last one using it let it go: a jump in the film
//! makes the dub begin anew, and loading a model takes seconds. The translator and the assistant
//! share one when they use the same model, so that it is loaded once.
//!
//! The server reads nothing on its input, so it would live on if Anuvox were killed, with
//! gigabytes of memory. A small shell stands between them: it ends the server when its input,
//! which Anuvox holds, closes, as it does however Anuvox ends.

use anuvox_core::config::LocalModelConfig;
use anyhow::{Context, Result, anyhow, bail};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::process::{Child, ChildStdin, Command};

/// Loading a model of a few gigabytes from a slow disk can take minutes.
const LOAD_WAIT: Duration = Duration::from_secs(300);

/// What to start: the program, its arguments as the settings give them, and the model file.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub model: PathBuf,
    pub context: u32,
    /// Where the server writes what it says, for an error to quote.
    pub log: PathBuf,
    /// How long it stays loaded once nothing uses it.
    pub linger: Duration,
}

impl LocalSpec {
    pub fn new(program: PathBuf, settings: &LocalModelConfig, model: PathBuf, log: PathBuf) -> LocalSpec {
        LocalSpec { program, args: settings.args.clone(), model, context: settings.context, log, linger: Duration::from_secs(settings.keep_loaded_seconds) }
    }

    /// The same server: what it was started with, whatever the rest.
    fn same(&self, other: &LocalSpec) -> bool {
        (&self.program, &self.args, &self.model, self.context) == (&other.program, &other.args, &other.model, other.context)
    }

    /// The arguments for a port, with `{model}`, `{port}` and `{context}` replaced.
    fn args_for(&self, port: u16) -> Vec<String> {
        let model = self.model.to_string_lossy();
        self.args.iter().map(|a| a.replace("{model}", &model).replace("{port}", &port.to_string()).replace("{context}", &self.context.to_string())).collect()
    }
}

/// A server that runs, with the model loaded.
pub struct Server {
    spec: LocalSpec,
    port: u16,
    child: Mutex<Option<Child>>,
    /// The watching shell's input: closed, the server ends.
    input: Mutex<Option<ChildStdin>>,
}

impl Server {
    /// Where OpenAI's chat API is reached.
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// The server ended by itself (it crashed, or ran out of memory).
    pub fn gone(&self) -> bool {
        self.child.lock().map(|mut c| c.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)))).unwrap_or(true)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(child) = self.child.get_mut().ok().and_then(Option::take) {
            tracing::info!("the model on this computer is no longer needed: {}", self.spec.model.display());
            crate::process::end_later(child, self.input.get_mut().ok().and_then(Option::take), false);
        }
    }
}

/// A server that runs, and since when nobody uses it.
struct Kept {
    server: Arc<Server>,
    idle_since: Option<Instant>,
}

/// The servers that run, so that a second user of the same model finds the first's.
static RUNNING: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
/// Starting is done one at a time, so that two users never load the same model twice.
static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The server for this model, started if it does not run yet. Waits until the model is loaded.
pub async fn get(spec: &LocalSpec) -> Result<Arc<Server>> {
    let _one = STARTING.lock().await;
    if let Ok(mut all) = RUNNING.lock()
        && let Some(k) = all.iter_mut().find(|k| k.server.spec.same(spec) && !k.server.gone())
    {
        // Used now: its time unused begins anew when this user lets it go.
        k.idle_since = None;
        return Ok(k.server.clone());
    }
    let server = Arc::new(start(spec).await?);
    if let Ok(mut all) = RUNNING.lock() {
        all.push(Kept { server: server.clone(), idle_since: None });
    }
    tidy_later();
    Ok(server)
}

/// Ends, once a second, what nobody has used for its time, and what stopped by itself.
fn tidy_later() {
    static TIDYING: OnceLock<()> = OnceLock::new();
    TIDYING.get_or_init(|| {
        let started = std::thread::Builder::new().name("local-model".into()).spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let ended: Vec<Kept> = {
                    let Ok(mut all) = RUNNING.lock() else { return };
                    let now = Instant::now();
                    for k in all.iter_mut() {
                        // Only this list holds it: nobody uses it.
                        k.idle_since = if Arc::strong_count(&k.server) == 1 { Some(k.idle_since.unwrap_or(now)) } else { None };
                    }
                    let (gone, kept) = std::mem::take(&mut *all).into_iter().partition(|k| k.server.gone() || k.idle_since.is_some_and(|t| now - t >= k.server.spec.linger));
                    *all = kept;
                    gone
                };
                drop(ended);
            }
        });
        if let Err(e) = started {
            tracing::warn!("no thread to end the model on this computer when unused: {e}");
        }
    });
}

async fn start(spec: &LocalSpec) -> Result<Server> {
    // A free port on this computer; the server takes it a moment later.
    let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).context("no free port on this computer")?.port();
    let args = spec.args_for(port);
    if let Some(parent) = spec.log.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let log = std::fs::File::create(&spec.log).with_context(|| format!("cannot write {}", spec.log.display()))?;
    #[cfg(unix)]
    let mut command = {
        // The shell ends with the server, and ends the server when its input closes.
        let mut c = Command::new("sh");
        // A job in the background reads from /dev/null unless told otherwise: the watcher is
        // given Anuvox's end as descriptor 3.
        let script = r#"exec 3<&0; "$@" </dev/null 3<&- & server=$!; (read -r _ <&3; kill $server 2>/dev/null) & exec 3<&-; wait $server"#;
        c.arg("-c").arg(script).arg("anuvox-local-model").arg(&spec.program);
        c.process_group(0);
        c
    };
    #[cfg(not(unix))]
    let mut command = Command::from(anuvox_core::start::program(&spec.program));
    command.args(&args).stdin(Stdio::piped()).stdout(log.try_clone()?).stderr(log).kill_on_drop(true);
    tracing::info!("starting the model on this computer: {} {}", spec.program.display(), args.join(" "));
    let mut child = command.spawn().with_context(|| format!("cannot start {}", spec.program.display()))?;
    let input = child.stdin.take();
    let server = Server { spec: spec.clone(), port, child: Mutex::new(Some(child)), input: Mutex::new(input) };
    let since = Instant::now();
    let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build()?;
    let health = format!("http://127.0.0.1:{port}/health");
    loop {
        if server.gone() {
            bail!("the model on this computer stopped while loading{}", said(&spec.log));
        }
        // 503 while the model loads, 200 once it is ready.
        if http.get(&health).send().await.is_ok_and(|r| r.status().is_success()) {
            tracing::info!("the model on this computer is ready after {:.1} s: {}", since.elapsed().as_secs_f64(), spec.model.display());
            return Ok(server);
        }
        if since.elapsed() > LOAD_WAIT {
            return Err(anyhow!("the model on this computer was not ready after {} s{}", LOAD_WAIT.as_secs(), said(&spec.log)));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The last lines the server wrote, for an error.
fn said(log: &Path) -> String {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" / ");
    if tail.is_empty() { String::new() } else { format!(": {tail}") }
}

/// The assistant on the model on this computer: OpenAI's chat API through the server, started
/// at the first question.
pub struct LocalChat {
    spec: LocalSpec,
    model: String,
    server: Option<Arc<Server>>,
    client: Option<crate::openai::OpenAi>,
}

impl LocalChat {
    pub fn new(spec: LocalSpec) -> LocalChat {
        let model = spec.model.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        LocalChat { spec, model, server: None, client: None }
    }
}

#[async_trait::async_trait]
impl crate::chat::Backend for LocalChat {
    fn id(&self) -> String {
        format!("{}:{}", anuvox_core::config::THIS_COMPUTER, self.model)
    }

    async fn answer(
        &mut self,
        conversation: &anuvox_core::chat::Conversation,
        film: &crate::chat::Film,
        events: &tokio::sync::mpsc::UnboundedSender<crate::chat::Event>,
        decisions: &mut tokio::sync::mpsc::UnboundedReceiver<(String, crate::chat::Decision)>,
    ) -> Result<crate::chat::Answer> {
        if self.server.as_ref().is_none_or(|s| s.gone()) {
            self.client = None;
            let started = get(&self.spec).await?;
            let at = anuvox_core::config::Provider { base_url: started.base_url(), ..anuvox_core::config::Provider::this_computer() };
            self.client = Some(crate::openai::OpenAi::new(at, None, self.model.clone()));
            self.server = Some(started);
        }
        let client = self.client.as_mut().ok_or_else(|| anyhow!("the model on this computer did not start"))?;
        client.answer(conversation, film, events, decisions).await
    }
}
