//! A stand-in for the services reached with a key, for tests and for trying the window with no
//! account and no cost: it answers OpenAI's chat API under `/openai/v1` and Anthropic's
//! Messages API under `/anthropic`, on this computer, and knows one key, `KEY`.
//!
//! It answers "You asked: …", asks for the transcript when a question mentions it and then
//! quotes its first line, declines a question that says "refuse", and keeps every request.
//!
//! Asked to translate (the instructions begin "You translate"), it answers every line of the
//! batch with "অনুবাদ ID" and the name Aiko = আইকো, as JSON. The model's name changes that:
//! `plain` refuses a schema for the answer (400), `fenced` wraps the answer in a Markdown fence,
//! `missing` leaves out the batch's last line, `cut` stops at the length limit, `refuse`
//! declines, `broke` has no credit (402), `busy` asks to wait (429), `small-room` stops at the
//! length limit when a batch has more than 8 lines.
//!
//! As a model on this computer (`anuvox-stand-in-server`), it answers OpenAI's chat API under
//! `/v1` with no key, and `/health`, as llama.cpp's server does.

use anyhow::Result;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};

pub const KEY: &str = "sk-stand-in-0123456789abcdef";

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub struct StandIn {
    pub address: String,
    pub seen: Arc<Mutex<Vec<Request>>>,
    task: JoinHandle<()>,
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl StandIn {
    pub async fn start() -> Result<StandIn> {
        Self::on("127.0.0.1:0").await
    }

    pub async fn on(address: &str) -> Result<StandIn> {
        let listener = TcpListener::bind(address).await?;
        let address = format!("http://{}", listener.local_addr()?);
        let seen: Arc<Mutex<Vec<Request>>> = Arc::default();
        let kept = seen.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let kept = kept.clone();
                tokio::spawn(async move {
                    if let Err(e) = serve(stream, &kept).await {
                        tracing::debug!("stand-in: {e:#}");
                    }
                });
            }
        });
        Ok(StandIn { address, seen, task })
    }

    pub fn openai(&self) -> String {
        format!("{}/openai/v1", self.address)
    }

    pub fn anthropic(&self) -> String {
        format!("{}/anthropic", self.address)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

async fn serve(stream: TcpStream, seen: &Mutex<Vec<Request>>) -> Result<()> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).await?;
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
    let mut headers = vec![];
    loop {
        line.clear();
        stream.read_line(&mut line).await?;
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((n, v)) = l.split_once(':') {
            headers.push((n.trim().to_string(), v.trim().to_string()));
        }
    }
    let length: usize = headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    let request = Request { method, path, headers, body: String::from_utf8_lossy(&body).into_owned() };
    seen.lock().unwrap_or_else(|e| e.into_inner()).push(request.clone());
    let (status, kind, out) = answer(&request);
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n");
    let stream = stream.get_mut();
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(out.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

/// What the stand-in says to a conversation: text, or a call of the transcript tool, or a refusal.
enum Reply {
    Text(String),
    Transcript,
    Refuse,
}

/// Decides from the last messages: (last user text, tool result if it is the last, earlier user turns).
fn reply(last_user: &str, tool_result: Option<&str>, earlier: usize) -> Reply {
    if let Some(r) = tool_result {
        let first = r.lines().nth(1).unwrap_or_default();
        return Reply::Text(format!("The transcript says: {first}"));
    }
    let question = last_user.lines().last().unwrap_or_default();
    if question.to_lowercase().contains("refuse") {
        Reply::Refuse
    } else if question.to_lowercase().contains("transcript") {
        Reply::Transcript
    } else {
        Reply::Text(format!("You asked: {question} Earlier questions: {earlier}."))
    }
}

fn halves(text: &str) -> [&str; 2] {
    let cut = text.find(' ').unwrap_or(text.len());
    [&text[..cut], &text[cut..]]
}

fn sse(events: &[(Option<&str>, Value)]) -> String {
    events.iter().map(|(kind, data)| kind.map_or(String::new(), |k| format!("event: {k}\n")) + &format!("data: {data}\n\n")).collect()
}

fn answer(r: &Request) -> (&'static str, &'static str, String) {
    let body: Value = serde_json::from_str(&r.body).unwrap_or(Value::Null);
    let model = body["model"].as_str().unwrap_or("stand-in").to_string();
    let path = r.path.split('?').next().unwrap_or_default();
    if path == "/health" {
        return ("200 OK", "application/json", json!({"status": "ok"}).to_string());
    }
    let local = path.starts_with("/v1/");
    if let Some(rest) = path.strip_prefix("/openai/v1").or_else(|| path.strip_prefix("/v1")) {
        if !local && r.header("authorization") != Some(&format!("Bearer {KEY}")) {
            return ("401 Unauthorized", "application/json", json!({"error": {"message": "Incorrect API key provided", "type": "invalid_request_error"}}).to_string());
        }
        return match (r.method.as_str(), rest) {
            ("GET", "/models") => (
                "200 OK",
                "application/json",
                json!({"object": "list", "data": [{"id": "stand-in-small", "object": "model"}, {"id": "stand-in-large", "object": "model"}]}).to_string(),
            ),
            ("POST", "/chat/completions") if body["messages"][0]["content"].as_str().is_some_and(|s| s.starts_with("You translate")) => openai_translation(&body, &model),
            ("POST", "/chat/completions") => ("200 OK", "text/event-stream", openai(&body, &model)),
            _ => ("404 Not Found", "application/json", json!({"error": {"message": "no such route"}}).to_string()),
        };
    }
    if let Some(rest) = path.strip_prefix("/anthropic") {
        // The official SDK sends the key as a bearer token; raw calls send it as x-api-key.
        if r.header("x-api-key") != Some(KEY) && r.header("authorization") != Some(&format!("Bearer {KEY}")) {
            return ("401 Unauthorized", "application/json", json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}).to_string());
        }
        return match (r.method.as_str(), rest) {
            ("GET", "/v1/models") => ("200 OK", "application/json", anthropic_models(r.path.contains("after_id"))),
            ("GET", one) if one.starts_with("/v1/models/") => match one.trim_start_matches("/v1/models/") {
                id @ ("stand-in-large" | "stand-in-small") => ("200 OK", "application/json", anthropic_model(id).to_string()),
                _ => ("404 Not Found", "application/json", json!({"type": "error", "error": {"type": "not_found_error", "message": "model not found"}}).to_string()),
            },
            ("POST", "/v1/messages") if system_of(&body).starts_with("You translate") => anthropic_translation(&body, &model),
            ("POST", "/v1/messages") => ("200 OK", "text/event-stream", anthropic(&body, &model)),
            _ => ("404 Not Found", "application/json", json!({"type": "error", "error": {"type": "not_found_error", "message": "no such route"}}).to_string()),
        };
    }
    ("404 Not Found", "text/plain", "no such route".into())
}

/// The instructions of a Messages API request, given as text or as blocks.
fn system_of(body: &Value) -> String {
    body["system"].as_str().map(String::from).unwrap_or_else(|| body["system"].as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect())
}

/// The translation of the batch in the last message, as JSON text, as `model` gives it.
fn translated(last: &str, model: &str) -> String {
    let inside = last.split("<transcript>").nth(1).and_then(|t| t.split("</transcript>").next()).unwrap_or_default();
    let mut ids: Vec<u64> = inside.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v["id"].as_u64()).collect();
    if model.contains("missing") {
        ids.pop();
    }
    let lines: Vec<Value> = ids.iter().map(|id| json!({"id": id, "text": format!("অনুবাদ {id}")})).collect();
    let answer = json!({"lines": lines, "names": [{"source": "Aiko", "target": "আইকো"}]}).to_string();
    if model.contains("fenced") { format!("Here is the translation:\n```json\n{answer}\n```") } else { answer }
}

/// The ways a translation can fail, by the model's name, as each API says them.
fn trouble(model: &str, anthropic: bool) -> Option<(&'static str, String)> {
    let error = |kind: &str, message: &str| {
        if anthropic { json!({"type": "error", "error": {"type": kind, "message": message}}) } else { json!({"error": {"message": message, "type": kind}}) }.to_string()
    };
    if model.contains("broke") {
        Some(("402 Payment Required", error("billing_error", "Your credit balance is too low")))
    } else if model.contains("busy") {
        Some(("429 Too Many Requests", error("rate_limit_error", "Too many requests")))
    } else {
        None
    }
}

fn openai_translation(body: &Value, model: &str) -> (&'static str, &'static str, String) {
    if let Some((status, said)) = trouble(model, false) {
        return (status, "application/json", said);
    }
    let asked = body["messages"].as_array().and_then(|m| m.last()).and_then(|m| m["content"].as_str()).unwrap_or_default();
    if model.contains("tiny-context") && asked.split("<transcript>").nth(1).map_or(0, |t| t.lines().filter(|l| l.contains("\"id\"")).count()) > 8 {
        // As llama.cpp's server is believed to refuse a request longer than its context (not seen yet).
        let said = json!({"error": {"code": 400, "message": "the request exceeds the available context size, try increasing it", "type": "exceed_context_size_error"}});
        return ("400 Bad Request", "application/json", said.to_string());
    }
    if model.contains("plain") && body["response_format"]["type"] == "json_schema" {
        return ("400 Bad Request", "application/json", json!({"error": {"message": "response_format json_schema is not supported", "type": "invalid_request_error"}}).to_string());
    }
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let last = messages.last().and_then(|m| m["content"].as_str()).unwrap_or_default();
    let lines = last.split("<transcript>").nth(1).map_or(0, |t| t.lines().filter(|l| l.contains("\"id\"")).count());
    let (content, finish) = if model.contains("refuse") {
        (Value::Null, "content_filter")
    } else if model.contains("cut") || (model.contains("small-room") && lines > 8) {
        (json!(translated(last, model).chars().take(30).collect::<String>()), "length")
    } else {
        (json!(translated(last, model)), "stop")
    };
    // As services count them: here a thousand tokens read, and ten written for each line.
    let usage = json!({"prompt_tokens": 1000, "completion_tokens": 10 * lines, "total_tokens": 1000 + 10 * lines});
    let reply = json!({"id": "chatcmpl-2", "object": "chat.completion", "model": model, "choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": finish}], "usage": usage});
    ("200 OK", "application/json", reply.to_string())
}

fn anthropic_translation(body: &Value, model: &str) -> (&'static str, &'static str, String) {
    if let Some((status, said)) = trouble(model, true) {
        return (status, "application/json", said);
    }
    if model.contains("plain") && !body["output_config"]["format"].is_null() {
        return (
            "400 Bad Request",
            "application/json",
            json!({"type": "error", "error": {"type": "invalid_request_error", "message": "output_config.format: not supported"}}).to_string(),
        );
    }
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let last = messages
        .last()
        .map(|m| m["content"].as_str().map(String::from).unwrap_or_else(|| m["content"].as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect()))
        .unwrap_or_default();
    let start = json!({"type": "message_start", "message": {"id": "msg_stand_in", "type": "message", "role": "assistant", "model": model, "content": [], "stop_reason": null, "stop_sequence": null,
        "usage": {"input_tokens": 50, "output_tokens": 1, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}});
    let mut out = vec![(Some("message_start"), start)];
    let stop = if model.contains("refuse") {
        json!({"stop_reason": "refusal", "stop_sequence": null, "stop_details": {"type": "refusal", "category": "cyber", "explanation": "The stand-in declines."}})
    } else {
        let text = translated(&last, model);
        let (text, reason) = if model.contains("cut") { (text.chars().take(30).collect(), "max_tokens") } else { (text, "end_turn") };
        out.push((Some("content_block_start"), json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})));
        out.push((Some("content_block_delta"), json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})));
        out.push((Some("content_block_stop"), json!({"type": "content_block_stop", "index": 0})));
        json!({"stop_reason": reason, "stop_sequence": null})
    };
    out.push((Some("message_delta"), json!({"type": "message_delta", "delta": stop, "usage": {"output_tokens": 9}})));
    out.push((Some("message_stop"), json!({"type": "message_stop"})));
    ("200 OK", "text/event-stream", sse(&out))
}

fn openai(body: &Value, model: &str) -> String {
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let last = messages.last().cloned().unwrap_or(Value::Null);
    let tool = (last["role"] == "tool").then(|| last["content"].as_str().unwrap_or_default().to_string());
    let users: Vec<&Value> = messages.iter().filter(|m| m["role"] == "user").collect();
    let question = users.last().and_then(|m| m["content"].as_str()).unwrap_or_default();
    let chunk = |delta: Value, finish: Value| json!({"id": "chatcmpl-1", "object": "chat.completion.chunk", "model": model, "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
    let mut out = vec![(None, chunk(json!({"role": "assistant", "content": ""}), Value::Null))];
    match reply(question, tool.as_deref(), users.len().saturating_sub(1)) {
        Reply::Text(t) => {
            for piece in halves(&t) {
                out.push((None, chunk(json!({"content": piece}), Value::Null)));
            }
            out.push((None, chunk(json!({}), json!("stop"))));
        }
        Reply::Transcript => {
            out.push((None, chunk(json!({"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "transcript", "arguments": ""}}]}), Value::Null)));
            for piece in ["{\"from\":", " 0}"] {
                out.push((None, chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": piece}}]}), Value::Null)));
            }
            out.push((None, chunk(json!({}), json!("tool_calls"))));
        }
        Reply::Refuse => out.push((None, chunk(json!({}), json!("content_filter")))),
    }
    sse(&out) + "data: [DONE]\n\n"
}

/// The models, a page at a time as the Models API gives them: the large one, then the small.
fn anthropic_models(second: bool) -> String {
    let (id, more) = if second { ("stand-in-small", false) } else { ("stand-in-large", true) };
    json!({"data": [anthropic_model(id)], "has_more": more, "first_id": id, "last_id": id}).to_string()
}

fn anthropic_model(id: &str) -> Value {
    // As the Models API answers: every capability, each with `supported`. The small model knows
    // no effort levels, so it is never sent one.
    let yes = |s: bool| json!({"supported": s});
    let caps = |effort: bool| {
        json!({"batch": yes(true), "citations": yes(true), "code_execution": yes(false), "image_input": yes(true), "pdf_input": yes(true), "structured_outputs": yes(true),
            "context_management": {"supported": false, "clear_thinking_20251015": null, "clear_tool_uses_20250919": null, "compact_20260112": null},
            "effort": {"supported": effort, "low": yes(effort), "medium": yes(effort), "high": yes(effort), "max": yes(false)},
            "thinking": {"supported": true, "types": {"adaptive": yes(true), "enabled": yes(false)}}})
    };
    json!({"type": "model", "id": id, "display_name": id, "created_at": "2026-01-01T00:00:00Z", "deprecated_at": null, "lifecycle": "active", "line": null,
        "max_input_tokens": 200000, "max_tokens": 64000, "retires_at": null, "capabilities": caps(id == "stand-in-large")})
}

fn anthropic(body: &Value, model: &str) -> String {
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let last = messages.last().cloned().unwrap_or(Value::Null);
    let blocks = |m: &Value| -> Vec<Value> {
        if let Some(s) = m["content"].as_str() { vec![json!({"type": "text", "text": s})] } else { m["content"].as_array().cloned().unwrap_or_default() }
    };
    let tool = blocks(&last).into_iter().find(|b| b["type"] == "tool_result").map(|b| {
        b["content"].as_str().map(String::from).unwrap_or_else(|| b["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join(""))
    });
    let questions: Vec<String> = messages
        .iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| blocks(m).into_iter().find(|b| b["type"] == "text").and_then(|b| b["text"].as_str().map(String::from)))
        .collect();
    let question = questions.last().cloned().unwrap_or_default();
    let start = json!({"type": "message_start", "message": {"id": "msg_stand_in", "type": "message", "role": "assistant", "model": model, "content": [], "stop_reason": null, "stop_sequence": null,
        "usage": {"input_tokens": 50, "output_tokens": 1, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}});
    let mut out = vec![(Some("message_start"), start)];
    let stop = match reply(&question, tool.as_deref(), questions.len().saturating_sub(1)) {
        Reply::Text(t) => {
            out.push((Some("content_block_start"), json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})));
            for piece in halves(&t) {
                out.push((Some("content_block_delta"), json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": piece}})));
            }
            out.push((Some("content_block_stop"), json!({"type": "content_block_stop", "index": 0})));
            json!({"stop_reason": "end_turn", "stop_sequence": null})
        }
        Reply::Transcript => {
            out.push((
                Some("content_block_start"),
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "transcript", "input": {}}}),
            ));
            for piece in ["{\"from\":", " 0}"] {
                out.push((Some("content_block_delta"), json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": piece}})));
            }
            out.push((Some("content_block_stop"), json!({"type": "content_block_stop", "index": 0})));
            json!({"stop_reason": "tool_use", "stop_sequence": null})
        }
        Reply::Refuse => {
            json!({"stop_reason": "refusal", "stop_sequence": null, "stop_details": {"type": "refusal", "category": "cyber", "explanation": "The stand-in declines."}})
        }
    };
    out.push((Some("message_delta"), json!({"type": "message_delta", "delta": stop, "usage": {"output_tokens": 9}})));
    out.push((Some("message_stop"), json!({"type": "message_stop"})));
    sse(&out)
}
