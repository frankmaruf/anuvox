//! Services that copy OpenAI's chat API (FR-LLM-002): OpenAI, DeepSeek, Moonshot, OpenRouter, a
//! server on this computer. One implementation; the settings give the address and the quirks.
//! They get only Anuvox's own read-only tool, the transcript (FR-SEC-004).

use crate::chat::{Answer, Backend, Decision, End, Event, Film, SYSTEM, TRANSCRIPT_TOOL, TRANSCRIPT_TOOL_ABOUT, transcript_tool_schema};
use anuvox_core::{
    chat::{Conversation, Role},
    config::Provider,
};
use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// Rounds of tool use before an answer must come.
const TOOL_ROUNDS: usize = 6;

pub struct OpenAi {
    provider: Provider,
    key: Option<String>,
    model: String,
    http: reqwest::Client,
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
        OpenAi { provider, key, model, http: reqwest::Client::new() }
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
