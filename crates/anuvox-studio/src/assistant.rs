//! The assistant (section 9) on a thread of its own, beside the studio: questions, decisions
//! and stops go in; pieces of answers, tools at work, wishes and ends come out. What is said is
//! kept per film in Anuvox's database, as text, so it goes on with another backend.
//!
//! The settings are read again for every question: a change of backend, model or Claude profile,
//! which the panel writes there, applies to the next one (FR-AI-004, FR-CC-009).

use crate::engines;
use anuvox_core::{
    chat::{Conversation, Role, Said},
    config::{Config, Dirs, Level, ProviderKind},
    library::Library,
    secrets::{Secrets, provider_key},
};
use anuvox_llm::{
    anthropic_api::AnthropicApi,
    chat::{Backend, Decision, End, Event, Film, Wish},
    claude_assistant::{Access, ClaudeAssistant},
    local_server::LocalChat,
    openai::OpenAi,
};
use anyhow::{Context, Result, anyhow, bail};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::SystemTime,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

#[derive(Clone, Debug)]
pub enum Ask {
    Question {
        key: String,
        text: String,
        film: Film,
    },
    Decide {
        id: String,
        decision: Decision,
    },
    Stop,
    /// "Trusted" for this run of Anuvox only (FR-SEC-002): never kept.
    Trust(bool),
    Forget {
        key: String,
    },
    /// What was said about a film before.
    History {
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Piece {
        key: String,
        text: String,
    },
    Working {
        key: String,
        what: String,
    },
    Wish {
        key: String,
        wish: Wish,
    },
    Answered {
        key: String,
        said: Said,
        end: End,
    },
    /// No answer. The question is given back, and the other backends that could be tried.
    Failed {
        key: String,
        question: String,
        why: String,
        others: Vec<String>,
    },
    History {
        key: String,
        said: Vec<Said>,
    },
}

pub struct Assistant {
    asks: Option<UnboundedSender<Ask>>,
    news: mpsc::Receiver<News>,
    thread: Option<JoinHandle<()>>,
}

impl Assistant {
    /// Costs nothing until the first question.
    pub fn start(dirs: &Dirs, secrets: Arc<dyn Secrets>) -> Result<Assistant> {
        let ((asks, received), (tell, news), dirs) = (unbounded_channel(), mpsc::channel(), dirs.clone());
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let thread = std::thread::Builder::new().name("assistant".into()).spawn(move || runtime.block_on(work(&dirs, secrets.as_ref(), received, &tell)))?;
        Ok(Assistant { asks: Some(asks), news, thread: Some(thread) })
    }

    pub fn ask(&self, a: Ask) {
        if let Some(s) = &self.asks {
            s.send(a).ok();
        }
    }

    pub fn news(&self) -> Option<News> {
        self.news.try_recv().ok()
    }
}

impl Drop for Assistant {
    /// Ends the thread and every program it started.
    fn drop(&mut self) {
        self.asks = None;
        if let Some(t) = self.thread.take() {
            t.join().ok();
        }
    }
}

/// Everything a backend is made from: when one of these changes, a new one is made.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    backend: String,
    model: String,
    effort: String,
    profile: String,
    access: Option<Access>,
    allowed: Vec<PathBuf>,
    guard: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The backends one could try instead, by name: "Claude Code" and the providers.
fn others(config: &Config, but: &str) -> Vec<String> {
    let mut all = vec![None];
    all.extend(config.services().into_iter().map(Some));
    // Only those "local only" allows.
    all.into_iter()
        .filter(|b| config.may_use(b.as_ref()).is_ok())
        .map(|b| b.map_or("Claude Code".into(), |p| p.name))
        .filter(|b| b != but && !(b == "Claude Code" && but.is_empty()))
        .collect()
}

fn make(dirs: &Dirs, config: &Config, secrets: &dyn Secrets, m: &Made, work: PathBuf) -> Result<Box<dyn Backend>> {
    if m.backend.is_empty() {
        let profile = if m.profile.is_empty() {
            None
        } else {
            Some(config.claude_profiles.iter().find(|p| p.name == m.profile).with_context(|| format!("there is no Claude profile '{}'", m.profile))?)
        };
        let mut claude = engines::claude(config, profile).context("the assistant needs Claude Code, or a provider in the settings")?;
        (claude.model, claude.effort) = (m.model.clone(), m.effort.clone());
        return Ok(Box::new(ClaudeAssistant::new(claude, m.access.unwrap_or(Access::Ask), m.allowed.clone(), m.guard, work)));
    }
    let p = config.service(&m.backend).with_context(|| format!("there is no provider '{}' in the settings", m.backend))?;
    config.may_use(Some(&p))?;
    if m.model.is_empty() {
        bail!("choose a model for {}", p.name);
    }
    if p.kind == ProviderKind::Local {
        return Ok(Box::new(LocalChat::new(engines::local_spec(dirs, config, &m.model)?)));
    }
    if p.key {
        engines::unencrypted(&p)?;
    }
    let key = if p.key { Some(secrets.get(&provider_key(&p.name))?.with_context(|| format!("{} has no key yet: enter it in the settings", p.name))?) } else { None };
    Ok(match p.kind {
        ProviderKind::Openai => Box::new(OpenAi::new(p, key, m.model.clone())),
        ProviderKind::Anthropic => Box::new(AnthropicApi::new(p, key, m.model.clone(), m.effort.clone())?),
        ProviderKind::Local => unreachable!("made above"),
    })
}

/// What the settings, and trust given for now, make for the next question.
fn wanted(config: &Config, trusted: bool) -> Made {
    let a = &config.assistant;
    let backend = a.backend.clone();
    let claude = backend.is_empty();
    let profile = if a.profile.is_empty() { config.translation.profile.clone() } else { a.profile.clone() };
    let access = claude.then_some(match (trusted, a.level) {
        (true, _) => Access::Trusted,
        (false, Level::ReadOnly) => Access::ReadOnly,
        (false, Level::Ask) => Access::Ask,
    });
    Made {
        model: a.model.clone(),
        effort: a.effort.clone(),
        profile: if claude { profile } else { String::new() },
        allowed: a.allowed_dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()).collect(),
        guard: a.guard_transcript,
        access,
        backend,
    }
}

async fn work(dirs: &Dirs, secrets: &dyn Secrets, mut asks: UnboundedReceiver<Ask>, tell: &mpsc::Sender<News>) {
    let mut trusted = false;
    let mut current: Option<(Made, String, Box<dyn Backend>)> = None;
    let mut waiting: VecDeque<(String, String, Film)> = VecDeque::new();
    loop {
        let next = match waiting.pop_front() {
            Some(q) => Ask::Question { key: q.0, text: q.1, film: q.2 },
            None => match asks.recv().await {
                Some(a) => a,
                None => return,
            },
        };
        let (key, text, film) = match next {
            Ask::Trust(t) => {
                trusted = t;
                continue;
            }
            Ask::History { key } => {
                let said = Library::open(&dirs.data.join("anuvox.db")).and_then(|l| l.conversation(&key)).map(|c| c.said).unwrap_or_default();
                tell.send(News::History { key, said }).ok();
                continue;
            }
            Ask::Forget { key } => {
                // A Claude Code process of that film holds the conversation too.
                if current.as_ref().is_some_and(|(_, k, _)| *k == key) {
                    current = None;
                }
                if let Ok(l) = Library::open(&dirs.data.join("anuvox.db")) {
                    l.save_conversation(&key, &Conversation::default()).ok();
                }
                continue;
            }
            Ask::Decide { .. } | Ask::Stop => continue, // nothing is being answered
            Ask::Question { key, text, film } => (key, text, film),
        };
        // A broken settings file is not read as "nothing set": that would be another account.
        let config = match Config::load(dirs) {
            Ok(c) => c,
            Err(e) => {
                tell.send(News::Failed { key, question: text, why: format!("the settings cannot be read: {e:#}"), others: vec![] }).ok();
                continue;
            }
        };
        let failed = |why: String, backend: &str| News::Failed { key: key.clone(), question: text.clone(), why, others: others(&config, backend) };
        let library = match Library::open(&dirs.data.join("anuvox.db")) {
            Ok(l) => l,
            Err(e) => {
                tell.send(failed(format!("{e:#}"), "")).ok();
                continue;
            }
        };
        let mut conversation = library.conversation(&key).unwrap_or_default();
        conversation.said.push(Said { role: Role::User, text: text.clone(), by: None, at: now() });
        let want = wanted(&config, trusted);
        // "Local only" counts for every question, also with a backend made before it was on.
        let service = if want.backend.is_empty() { None } else { config.service(&want.backend) };
        if let Err(e) = config.may_use(service.as_ref()) {
            current = None;
            tell.send(failed(format!("{e:#}"), &want.backend)).ok();
            continue;
        }
        // A Claude Code process works in a folder of the film's own, holding its transcript.
        let work_dir = dirs.cache.join("assistant").join(&blake3::hash(key.as_bytes()).to_hex()[..16]);
        if current.as_ref().is_none_or(|(m, k, _)| *m != want || (want.backend.is_empty() && *k != key)) {
            current = None; // its programs end first
            match make(dirs, &config, secrets, &want, work_dir) {
                Ok(b) => current = Some((want.clone(), key.clone(), b)),
                Err(e) => {
                    tell.send(failed(format!("{e:#}"), &want.backend)).ok();
                    continue;
                }
            }
        }
        let Some((_, _, backend)) = current.as_mut() else { continue };
        let (events, mut seen) = unbounded_channel();
        let (decide, mut decisions) = unbounded_channel();
        let (mut forget, mut told) = (false, false);
        let result = {
            let answering = backend.answer(&conversation, &film, &events, &mut decisions);
            tokio::pin!(answering);
            loop {
                tokio::select! {
                    r = &mut answering => break Some(r),
                    Some(e) = seen.recv() => tell.send(news(&key, e)).ok().map_or((), drop),
                    a = asks.recv() => match a {
                        Some(Ask::Decide { id, decision }) => drop(decide.send((id, decision))),
                        Some(Ask::Stop) | None => {
                            // Told at once: ending Claude Code, when the answer is dropped, takes a moment.
                            while let Ok(e) = seen.try_recv() {
                                tell.send(news(&key, e)).ok();
                            }
                            tell.send(failed("stopped".into(), &want.backend)).ok();
                            told = true;
                            break None;
                        }
                        Some(Ask::Trust(t)) => trusted = t,
                        Some(Ask::History { key: k }) => {
                            let said = library.conversation(&k).map(|c| c.said).unwrap_or_default();
                            tell.send(News::History { key: k, said }).ok();
                        }
                        Some(Ask::Question { key, text, film }) => waiting.push_back((key, text, film)),
                        Some(Ask::Forget { key: k }) if k != key => drop(library.save_conversation(&k, &Conversation::default())),
                        Some(Ask::Forget { .. }) => {
                            forget = true;
                            break None;
                        }
                    },
                }
            }
        };
        while let Ok(e) = seen.try_recv() {
            tell.send(news(&key, e)).ok();
        }
        match result {
            Some(Ok(answer)) => {
                let said = Said { role: Role::Assistant, text: answer.text, by: Some(backend.id()), at: now() };
                conversation.said.push(said.clone());
                conversation.session = backend.session().or(conversation.session);
                if let Err(e) = library.save_conversation(&key, &conversation) {
                    tracing::warn!("the conversation could not be kept: {e:#}");
                }
                tell.send(News::Answered { key: key.clone(), said, end: answer.end }).ok();
            }
            Some(Err(e)) => {
                // After a failure the next question starts the backend afresh.
                current = None;
                tell.send(failed(format!("{e:#}"), &want.backend)).ok();
            }
            None => {
                // Stopped: what was running ends with the backend, which comes back for the next question.
                current = None;
                if forget {
                    library.save_conversation(&key, &Conversation::default()).ok();
                }
                if !told {
                    tell.send(failed("stopped".into(), &want.backend)).ok();
                }
            }
        }
    }
}

fn news(key: &str, e: Event) -> News {
    let key = key.to_string();
    match e {
        Event::Text(text) => News::Piece { key, text },
        Event::Working(what) => News::Working { key, what },
        Event::Ask(wish) => News::Wish { key, wish },
    }
}

/// The models a backend offers, for the panel's list (FR-AI-005). Claude Code takes its own
/// aliases, which it lists nowhere: the field stays free there.
pub async fn models(dirs: &Dirs, config: &Config, secrets: &dyn Secrets, backend: &str) -> Result<Vec<String>> {
    if backend.is_empty() {
        return Ok(vec![]);
    }
    let p = config.service(backend).ok_or_else(|| anyhow!("there is no provider '{backend}'"))?;
    if p.kind == ProviderKind::Local {
        return Ok(anuvox_core::models::local_models(dirs));
    }
    config.may_use(Some(&p))?;
    if p.key {
        engines::unencrypted(&p)?;
    }
    let key = if p.key { secrets.get(&provider_key(&p.name))? } else { None };
    match p.kind {
        ProviderKind::Openai => OpenAi::new(p, key, String::new()).models().await,
        ProviderKind::Anthropic => AnthropicApi::new(p, key, String::new(), String::new())?.models().await,
        ProviderKind::Local => unreachable!("listed above"),
    }
}
