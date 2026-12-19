//! Anthropic's Messages API through the official SDK. One request shape for every model: no
//! sampling parameters, no thinking settings (each model thinks as it does by default), tool
//! choice left to the model; the effort is sent only where the Models API says the model has
//! that level. No model is named in this code (section 18).

use crate::chat::{Answer, Backend, Decision, End, Event, Film, SYSTEM, TRANSCRIPT_TOOL, TRANSCRIPT_TOOL_ABOUT, transcript_tool_schema};
use anthropic::{
    ApiErrorKind, CallError, Client, StreamError,
    types::messages::{ContentBlock, EffortLevel, JsonOutputFormat, MessageCreateParams, MessageParam, OutputConfig, StopDetails, StopReason, Tool, ToolInputSchema},
    types::models::{ModelInfo, ModelListParams, ModelRetrieveParams},
};
use anuvox_core::{
    chat::{Conversation, Role},
    config::Provider,
    engine::{Hopeless, UsedUp},
};
use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

const TOOL_ROUNDS: usize = 6;
/// Room for an answer when the Models API does not say the model's limit.
const MAX_TOKENS: i64 = 16_000;

pub struct AnthropicApi {
    provider: Provider,
    model: String,
    effort: String,
    client: Client,
    /// What the Models API said of the model, once asked.
    info: Option<Option<ModelInfo>>,
    /// The answer's form is given as a schema (structured outputs), until the service refuses
    /// that.
    structured: bool,
}

/// What a kind of API error means, in plain words.
fn meaning(name: &str, kind: ApiErrorKind) -> String {
    match kind {
        ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => format!("{name} did not accept the key"),
        ApiErrorKind::RateLimit | ApiErrorKind::PaymentRequired => format!("{name} asks to wait, or the account has no credit left"),
        ApiErrorKind::NotFound => format!("{name} does not know this model or address"),
        ApiErrorKind::InternalServerError | ApiErrorKind::ServiceUnavailable => format!("{name} has a problem at the moment"),
        _ => format!("{name} could not answer"),
    }
}

/// A failed call in plain words, by the SDK's kind of error, never by its wording. The SDK's
/// own sentence follows; it never holds the key.
fn call_failed(name: &str, e: &CallError) -> anyhow::Error {
    let why = match e {
        CallError::Api(a) => meaning(name, a.kind()),
        CallError::Timeout(_) => format!("{name} did not answer in time"),
        CallError::Connection(_) => format!("cannot reach {name}"),
        _ => format!("{name} could not answer"),
    };
    anyhow!("{why} ({e})")
}

fn stream_failed(name: &str, e: &StreamError) -> anyhow::Error {
    let why = match e {
        StreamError::Event(ev) => meaning(name, ev.kind()),
        StreamError::Timeout(_) => format!("{name} did not answer in time"),
        StreamError::Connection(_) => format!("cannot reach {name}"),
        _ => format!("{name} could not answer"),
    };
    anyhow!("{why} ({e})")
}

fn effort(level: &str) -> Option<EffortLevel> {
    Some(match level {
        "low" => EffortLevel::Low,
        "medium" => EffortLevel::Medium,
        "high" => EffortLevel::High,
        "xhigh" => EffortLevel::XHigh,
        "max" => EffortLevel::Max,
        _ => return None,
    })
}

impl AnthropicApi {
    pub fn on_this_computer(&self) -> bool {
        self.provider.on_this_computer()
    }

    pub fn new(provider: Provider, key: Option<String>, model: String, effort: String) -> Result<AnthropicApi> {
        let client = Client::builder().api_key(key.unwrap_or_default()).base_url(provider.base_url.trim_end_matches('/')).build().context("the Anthropic client cannot be made")?;
        Ok(AnthropicApi { provider, model, effort, client, info: None, structured: true })
    }

    /// The models the service offers (FR-AI-005), by name.
    pub async fn models(&self) -> Result<Vec<String>> {
        Ok(self.list().await?.into_iter().map(|m| m.id).collect())
    }

    /// Every page of the list.
    async fn list(&self) -> Result<Vec<ModelInfo>> {
        let first = self.client.models().list(ModelListParams::default()).await.map_err(|e| call_failed(&self.provider.name, &e))?;
        let (mut all, mut pager) = (vec![], first.into_auto_pager());
        while let Some(m) = pager.try_next().await.map_err(|e| call_failed(&self.provider.name, &e))? {
            all.push(m);
        }
        Ok(all)
    }

    /// One answer that should be a JSON object of `schema`, for translating (FR-AI-006): no
    /// tools. `turns` alternate, the user's first. The form is given as a schema; a service that
    /// refuses that (400) is told it in words only, from then on.
    pub(crate) async fn complete_json(&mut self, system: &str, turns: &[(bool, String)], schema: &serde_json::Value) -> Result<(String, crate::spending::Tokens)> {
        let name = self.provider.name.clone();
        let messages: Vec<MessageParam> = turns.iter().map(|(user, t)| if *user { MessageParam::user(t.clone()) } else { MessageParam::assistant(t.clone()) }).collect();
        let effort = self.effort().await;
        let max_tokens = self.info.as_ref().and_then(|i| i.as_ref()).and_then(|i| i.max_tokens).map_or(MAX_TOKENS, |m| m.min(64_000));
        loop {
            let mut params = MessageCreateParams::new(self.model.clone(), messages.clone(), max_tokens).system(system.to_string());
            if effort.is_some() || self.structured {
                let mut out = OutputConfig::new();
                if let Some(level) = effort.clone() {
                    out = out.effort(level);
                }
                if self.structured {
                    out = out.format(JsonOutputFormat::new(anthropic::json_schema::transform(schema.clone())));
                }
                params = params.output_config(out);
            }
            let reply = match self.client.messages().create_stream(&params).accumulate().await {
                Ok(mut stream) => {
                    while stream.try_next().await.map_err(|e| stream_failed(&name, &e))?.is_some() {}
                    stream.final_message().await.map_err(|e| stream_failed(&name, &e))?
                }
                Err(CallError::Api(e)) if e.kind() == ApiErrorKind::BadRequest && self.structured => {
                    self.structured = false;
                    tracing::info!("{name} refused the answer's form as a schema; it is told in words: {e}");
                    continue;
                }
                // No credit waits like a used-up plan; the SDK itself asks again after a rate limit.
                Err(e @ CallError::Api(_)) if matches!(&e, CallError::Api(a) if a.kind() == ApiErrorKind::PaymentRequired) => {
                    return Err(UsedUp(call_failed(&name, &e).to_string()).into());
                }
                Err(e) => return Err(call_failed(&name, &e)),
            };
            // Asked again, the same lines end the same way, on the service's account: only another
            // model or service can help.
            return match reply.stop_reason {
                Some(StopReason::Refusal) => {
                    let why = match &reply.stop_details {
                        Some(StopDetails::Refusal(d)) => d.explanation.clone(),
                        _ => None,
                    };
                    Err(Hopeless(format!("{name} declined to translate these lines{}", why.map(|w| format!(": {w}")).unwrap_or_default())).into())
                }
                Some(StopReason::MaxTokens) => Err(crate::translation::CutOff(format!("{name}'s answer was cut off at the model's length limit; choose another model")).into()),
                _ => {
                    let u = &reply.usage;
                    let read = u.input_tokens + u.cache_creation_input_tokens.unwrap_or(0) + u.cache_read_input_tokens.unwrap_or(0);
                    let tokens = crate::spending::Tokens { input: u64::try_from(read).unwrap_or(0), output: u64::try_from(u.output_tokens).unwrap_or(0) };
                    Ok((reply.text(), tokens))
                }
            };
        }
    }

    /// The effort to send: the chosen one, where the model has it.
    async fn effort(&mut self) -> Option<EffortLevel> {
        let level = effort(&self.effort)?;
        if self.info.is_none() {
            let found = self.client.models().retrieve(ModelRetrieveParams::new(self.model.clone())).await;
            self.info = Some(found.map_err(|e| tracing::info!("{}: no capabilities known for {}: {e}", self.provider.name, self.model)).ok());
        }
        let caps = self.info.as_ref()?.as_ref()?.capabilities.as_ref()?;
        let e = &caps.effort;
        let has = match level {
            EffortLevel::Low => e.low.supported,
            EffortLevel::Medium => e.medium.supported,
            EffortLevel::High => e.high.supported,
            EffortLevel::Max => e.max.supported,
            EffortLevel::XHigh => e.xhigh.as_ref().is_some_and(|x| x.supported),
            _ => false,
        };
        (e.supported && has).then_some(level)
    }
}

#[async_trait]
impl Backend for AnthropicApi {
    fn id(&self) -> String {
        format!("{}:{}", self.provider.name, self.model)
    }

    async fn answer(&mut self, conversation: &Conversation, film: &Film, events: &UnboundedSender<Event>, _: &mut UnboundedReceiver<(String, Decision)>) -> Result<Answer> {
        let Some(question) = conversation.question() else { bail!("there is no question to answer") };
        let mut messages: Vec<MessageParam> = conversation.said[..conversation.said.len() - 1]
            .iter()
            .filter(|s| !s.text.is_empty())
            .map(|s| if s.role == Role::User { MessageParam::user(s.text.clone()) } else { MessageParam::assistant(s.text.clone()) })
            .collect();
        messages.push(MessageParam::user(format!("{}\n{question}", film.context())));
        let schema = ToolInputSchema::try_from(transcript_tool_schema()).map_err(|e| anyhow!("the transcript tool: {e}"))?;
        let tool = Tool::new(TRANSCRIPT_TOOL, schema).description(TRANSCRIPT_TOOL_ABOUT);
        let max_tokens = self.info.as_ref().and_then(|i| i.as_ref()).and_then(|i| i.max_tokens).map_or(MAX_TOKENS, |m| m.min(64_000));
        let mut params = MessageCreateParams::new(self.model.clone(), messages, max_tokens).system(SYSTEM).add_tool(tool);
        if let Some(level) = self.effort().await {
            params = params.output_config(OutputConfig::new().effort(level));
        }
        let mut text = String::new();
        for _ in 0..TOOL_ROUNDS {
            let mut stream = self.client.messages().create_stream(&params).accumulate().await.map_err(|e| call_failed(&self.provider.name, &e))?;
            while let Some(event) = stream.try_next().await.map_err(|e| stream_failed(&self.provider.name, &e))? {
                if let Some(t) = event.text_delta() {
                    text += t;
                    events.send(Event::Text(t.into())).ok();
                }
            }
            let mut reply = stream.final_message().await.map_err(|e| stream_failed(&self.provider.name, &e))?;
            match reply.stop_reason {
                Some(StopReason::ToolUse) => {
                    let results: Vec<_> = reply
                        .tool_uses()
                        .map(|call| {
                            if call.name == TRANSCRIPT_TOOL {
                                events.send(Event::Working("Reads the transcript".into())).ok();
                                let input = serde_json::to_value(&call.input).unwrap_or_default();
                                call.result(film.transcript_tool(&input))
                            } else {
                                call.error_result(format!("There is no tool called {}.", call.name))
                            }
                        })
                        .collect();
                    // The API refuses empty text in a request.
                    reply.content.retain(|b| !matches!(b, ContentBlock::Text(t) if t.text.is_empty()));
                    params = params.add_message(reply).add_message(MessageParam::user(results));
                    text.clear();
                }
                Some(StopReason::Refusal) => {
                    let why = match &reply.stop_details {
                        Some(StopDetails::Refusal(d)) => d.explanation.clone(),
                        _ => None,
                    };
                    return Ok(Answer { text: reply.text(), end: End::Refused(why) });
                }
                Some(StopReason::MaxTokens) => return Ok(Answer { text: reply.text(), end: End::CutOff }),
                _ => return Ok(Answer { text: reply.text(), end: End::Answered }),
            }
        }
        bail!("{} kept asking for the transcript without answering", self.provider.name)
    }
}
