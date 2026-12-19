//! Services that copy OpenAI's chat API (FR-LLM-002): OpenAI, DeepSeek, Moonshot, OpenRouter, a
//! server on this computer. One implementation; the settings give the address and the quirks.
//! They get only Anuvox's own read-only tool, the transcript (FR-SEC-004).

use crate::chat::{Answer, Backend, Decision, End, Event, Film, SYSTEM, TRANSCRIPT_TOOL, TRANSCRIPT_TOOL_ABOUT, transcript_tool_schema};
use anuvox_core::{
    chat::{Conversation, Role},
    config::Provider,
    engine::{Hopeless, UsedUp},
};
use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// Rounds of tool use before an answer must come.
const TOOL_ROUNDS: usize = 6;
/// How long one answer may take, unless another time is given.
const ANSWER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
/// The longest wait a service may ask for before Anuvox asks again by itself.
const LONGEST_RETRY_AFTER: u64 = 60;

pub struct OpenAi {
    provider: Provider,
    key: Option<String>,
    model: String,
    http: reqwest::Client,
    timeout: std::time::Duration,
    /// The longest answer to a JSON question, in tokens, if any.
    max_tokens: Option<u32>,
    /// How a JSON answer is asked for: services differ, and one that refuses a way is asked
    /// the next one.
    json: JsonMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JsonMode {
    /// `response_format` with the schema.
    Schema,
    /// `response_format` with any JSON object.
    Object,
    /// In words only.
    Words,
}

/// What a service said about a failure, in plain words, without the key.
pub(crate) fn failure(name: &str, status: u16, said: &str) -> anyhow::Error {
    let said = serde_json::from_str::<Value>(said)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().or(v["message"].as_str()).map(String::from))
        .unwrap_or_else(|| said.chars().take(300).collect());
    let why = match status {
        401 | 403 => format!("{name} did not accept the key"),
        404 => format!("{name} does not know this model or address"),
        402 | 429 => format!("{name} asks to wait, or the account has no credit left"),
        500.. => format!("{name} has a problem at the moment"),
        _ => format!("{name} refused the question"),
    };
    anyhow!("{why} ({status}: {said})")
}

/// Reads a stream of server-sent events: the text after `data:` of each event.
pub(crate) async fn events(response: reqwest::Response, mut each: impl FnMut(&str, &str) -> Result<()>) -> Result<()> {
    let mut body = response.bytes_stream();
    let (mut buffer, mut kind) = (Vec::<u8>::new(), String::new());
    while let Some(chunk) = body.next().await {
        buffer.extend_from_slice(&chunk?);
        while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if let Some(k) = line.strip_prefix("event:") {
                kind = k.trim().to_string();
            } else if let Some(data) = line.strip_prefix("data:") {
                each(&kind, data.trim_start())?;
            } else if line.is_empty() {
                kind.clear();
            }
        }
    }
    Ok(())
}

impl OpenAi {
    pub fn new(provider: Provider, key: Option<String>, model: String) -> OpenAi {
        // A server on this computer is reached directly, never through a proxy of the system.
        let http = if provider.on_this_computer() { reqwest::Client::builder().no_proxy().build().unwrap_or_default() } else { reqwest::Client::new() };
        OpenAi { provider, key, model, http, timeout: ANSWER_TIMEOUT, max_tokens: None, json: JsonMode::Schema }
    }

    pub fn on_this_computer(&self) -> bool {
        self.provider.on_this_computer()
    }

    /// The longest the next JSON answers may be, in tokens: longer, they are cut off.
    pub fn set_max_tokens(&mut self, most: Option<u32>) {
        self.max_tokens = most;
    }

    /// How long one answer may take: a model on this computer can be slow.
    pub fn with_timeout(mut self, timeout: std::time::Duration) -> OpenAi {
        self.timeout = timeout;
        self
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.provider.base_url.trim_end_matches('/'))
    }

    fn request(&self, r: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.key {
            Some(key) => r.bearer_auth(key),
            None => r,
        }
    }

    /// One answer that should be a JSON object of `schema`, for translating (FR-AI-006): no
    /// tools, no stream. `turns` alternate, the user's first. A service that refuses the way the
    /// JSON is asked for (400) is asked the next way, and keeps to that.
    pub(crate) async fn complete_json(&mut self, system: &str, turns: &[(bool, String)], schema: &Value) -> Result<(String, crate::spending::Tokens)> {
        let name = self.provider.name.clone();
        let mut messages = vec![json!({"role": "system", "content": system})];
        messages.extend(turns.iter().map(|(user, text)| json!({"role": if *user { "user" } else { "assistant" }, "content": text})));
        let mut waited = false;
        loop {
            let mut body = json!({"model": self.model, "messages": messages});
            if let Some(most) = self.max_tokens {
                body["max_tokens"] = json!(most);
            }
            match self.json {
                JsonMode::Schema => body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "translation", "strict": true, "schema": schema}}),
                JsonMode::Object => body["response_format"] = json!({"type": "json_object"}),
                JsonMode::Words => {}
            }
            let r = self.request(self.http.post(self.url("/chat/completions"))).timeout(self.timeout).json(&body).send().await.map_err(|e| anyhow!("cannot reach {name} ({e})"))?;
            let status = r.status().as_u16();
            let retry_after = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
            let text = r.text().await.unwrap_or_default();
            // Words of the film, so only when asked for (ANUVOX_LOG=anuvox_llm=trace); no key is in either.
            tracing::trace!("{name} was asked: {body}");
            tracing::trace!("{name} answered ({status}): {text}");
            // Too long for the model's context (llama.cpp: exceed_context_size_error; OpenAI:
            // context_length_exceeded): asked again as it is, it would fail the same way.
            let said = text.to_ascii_lowercase();
            if status == 400 && (said.contains("exceed_context_size") || said.contains("context_length_exceeded") || said.contains("context size")) {
                return Err(crate::translation::CutOff(format!("the lines are too long for {name}'s context: {}", failure(&name, status, &text))).into());
            }
            match status {
                400 if self.json != JsonMode::Words => {
                    self.json = if self.json == JsonMode::Schema { JsonMode::Object } else { JsonMode::Words };
                    tracing::info!("{name} refused the way a JSON answer was asked for; it is asked another way: {}", failure(&name, status, &text));
                    continue;
                }
                429 if !waited && retry_after.is_some_and(|s| s <= LONGEST_RETRY_AFTER) => {
                    waited = true;
                    tokio::time::sleep(std::time::Duration::from_secs(retry_after.unwrap_or(1))).await;
                    continue;
                }
                // No credit waits like a used-up plan; a limit of so many requests a minute is a
                // failure, which is tried again soon.
                402 => return Err(UsedUp(failure(&name, status, &text).to_string()).into()),
                300.. => return Err(failure(&name, status, &text)),
                _ => {}
            }
            let v: Value = serde_json::from_str(&text).with_context(|| format!("{name} answered in an unexpected form"))?;
            let choice = &v["choices"][0];
            // Asked again, the same lines end the same way, on the service's account: only another
            // model or service can help.
            match choice["finish_reason"].as_str() {
                Some("length") => return Err(crate::translation::CutOff(format!("{name}'s answer was cut off at the model's length limit; choose another model")).into()),
                Some("content_filter") => return Err(Hopeless(format!("{name} declined to translate these lines")).into()),
                _ => {}
            }
            if let Some(why) = choice["message"]["refusal"].as_str().filter(|w| !w.is_empty()) {
                return Err(Hopeless(format!("{name} declined to translate these lines: {why}")).into());
            }
            let tokens = crate::spending::Tokens { input: v["usage"]["prompt_tokens"].as_u64().unwrap_or(0), output: v["usage"]["completion_tokens"].as_u64().unwrap_or(0) };
            return choice["message"]["content"].as_str().map(|t| (t.to_string(), tokens)).with_context(|| format!("{name} gave no text"));
        }
    }

    /// The models the service offers (FR-AI-005), by name.
    pub async fn models(&self) -> Result<Vec<String>> {
        let r = self.request(self.http.get(self.url("/models"))).send().await.map_err(|e| anyhow!("cannot reach {} ({e})", self.provider.name))?;
        let status = r.status().as_u16();
        let text = r.text().await?;
        if status >= 300 {
            return Err(failure(&self.provider.name, status, &text));
        }
        let v: Value = serde_json::from_str(&text)?;
        let mut names: Vec<String> = v["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)).collect();
        names.sort();
        Ok(names)
    }
}

/// A call of a tool, put together from the pieces a stream brings.
#[derive(Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
}

#[async_trait]
impl Backend for OpenAi {
    fn id(&self) -> String {
        format!("{}:{}", self.provider.name, self.model)
    }

    async fn answer(&mut self, conversation: &Conversation, film: &Film, events_out: &UnboundedSender<Event>, _: &mut UnboundedReceiver<(String, Decision)>) -> Result<Answer> {
        let Some(question) = conversation.question() else { bail!("there is no question to answer") };
        let mut messages = vec![json!({"role": "system", "content": SYSTEM})];
        for s in &conversation.said[..conversation.said.len() - 1] {
            messages.push(json!({"role": if s.role == Role::User { "user" } else { "assistant" }, "content": s.text}));
        }
        messages.push(json!({"role": "user", "content": format!("{}\n{question}", film.context())}));
        let tools = json!([{"type": "function", "function": {"name": TRANSCRIPT_TOOL, "description": TRANSCRIPT_TOOL_ABOUT, "parameters": transcript_tool_schema()}}]);
        let mut with_tools = true;
        for _ in 0..TOOL_ROUNDS {
            let mut body = json!({"model": self.model, "messages": messages, "stream": true});
            if with_tools {
                body["tools"] = tools.clone();
            }
            let r = self.request(self.http.post(self.url("/chat/completions"))).json(&body).send().await.map_err(|e| anyhow!("cannot reach {} ({e})", self.provider.name))?;
            let status = r.status().as_u16();
            if status >= 300 {
                let said = r.text().await.unwrap_or_default();
                // Some local models cannot use tools at all: they answer without the transcript tool.
                if status == 400 && with_tools && said.to_lowercase().contains("tool") {
                    with_tools = false;
                    messages[0]["content"] = json!(format!("{SYSTEM} You cannot read the transcript in this conversation; say so when it is needed."));
                    continue;
                }
                return Err(failure(&self.provider.name, status, &said));
            }
            let (mut text, mut calls, mut finish) = (String::new(), BTreeMap::<u64, Call>::new(), String::new());
            events(r, |_, data| {
                if data == "[DONE]" {
                    return Ok(());
                }
                // Unknown fields are ignored; a piece that cannot be read is skipped.
                let Ok(v) = serde_json::from_str::<Value>(data) else { return Ok(()) };
                if let Some(e) = v["error"]["message"].as_str() {
                    bail!("{}: {e}", self.provider.name);
                }
                let choice = &v["choices"][0];
                if let Some(t) = choice["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                    text += t;
                    events_out.send(Event::Text(t.into())).ok();
                }
                for c in choice["delta"]["tool_calls"].as_array().into_iter().flatten() {
                    let call = calls.entry(c["index"].as_u64().unwrap_or(0)).or_default();
                    if let Some(id) = c["id"].as_str() {
                        call.id = id.into();
                    }
                    if let Some(n) = c["function"]["name"].as_str() {
                        call.name += n;
                    }
                    if let Some(a) = c["function"]["arguments"].as_str() {
                        call.arguments += a;
                    }
                }
                if let Some(f) = choice["finish_reason"].as_str() {
                    finish = f.into();
                }
                Ok(())
            })
            .await?;
            if calls.is_empty() {
                let end = match finish.as_str() {
                    "length" => End::CutOff,
                    "content_filter" => End::Refused(None),
                    _ => End::Answered,
                };
                return Ok(Answer { text, end });
            }
            let wanted: Vec<Value> = calls.values().map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}})).collect();
            messages.push(json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }, "tool_calls": wanted}));
            for c in calls.values() {
                let result = if c.name == TRANSCRIPT_TOOL {
                    events_out.send(Event::Working("Reads the transcript".into())).ok();
                    film.transcript_tool(&serde_json::from_str(&c.arguments).unwrap_or(json!({})))
                } else {
                    format!("There is no tool called {}.", c.name)
                };
                messages.push(json!({"role": "tool", "tool_call_id": c.id, "content": result}));
            }
        }
        bail!("{} kept asking for the transcript without answering", self.provider.name)
    }
}
