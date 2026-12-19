//! Translation through a provider reached with a key (FR-AI-006): Anthropic's Messages API, or
//! any service that copies OpenAI's chat API, with the same instructions and answer as Claude
//! Code's translation. It gets no tools. Such a service keeps no conversation, so every batch
//! brings the names and terms chosen so far and the lines just before it with their
//! translations (FR-TR-003). The model on this computer is reached the same way, through the
//! server Anuvox starts for it (FR-FUT-002).

use crate::{
    anthropic_api::AnthropicApi,
    local_server::{self, LocalSpec, Server},
    openai::OpenAi,
    spending::{self, Meter},
    translation::{CutOff, PROMPT_VERSION, batch_message, read_answer, schema, system_prompt, take},
};
use anuvox_core::{
    config::{LocalModelConfig, Provider, ProviderKind, THIS_COMPUTER},
    engine::{Hopeless, TranslateItem, Translator, UsedUp},
    lang::Lang,
};
use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use serde_json::json;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::Duration,
};

/// Lines of earlier batches sent along with each batch, with their translations, to a provider.
const CONTEXT_LINES: usize = 120;
/// A batch from a provider may take this long; longer, and it is given up.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(300);
/// A batch cut off on this computer is asked again in halves, down to this many lines.
const SMALLEST_HALF: usize = 1;
/// The longest answer the model on this computer may give, in tokens: a line takes some 15 to
/// 60 (Bengali more than English), and a model that loops or thinks aloud is stopped soon and
/// asked again in halves instead of filling its whole context.
fn most_tokens(lines: usize) -> u32 {
    u32::try_from(256 + 160 * lines).unwrap_or(u32::MAX)
}

enum Via {
    OpenAi(OpenAi),
    Anthropic(Box<AnthropicApi>),
    /// The model on this computer, whose server is started at the first batch.
    Local {
        spec: LocalSpec,
        model: String,
        server: Option<Arc<Server>>,
        client: Option<OpenAi>,
    },
}

pub struct ApiTranslator {
    via: Via,
    id: String,
    target: Lang,
    context_lines: usize,
    timeout: Duration,
    /// Where what it costs is counted, the prices of its model, and the cap of this run.
    meter: Arc<Meter>,
    price: Option<(f64, f64)>,
    cap: f64,
    glossary: BTreeMap<String, String>,
    /// Earlier batches as asked and as answered, the newest last, with their number of lines.
    earlier: VecDeque<(String, String, usize)>,
}

impl ApiTranslator {
    /// `effort` is sent only to Anthropic's API, where the model has that level.
    pub fn new(provider: Provider, key: Option<String>, model: String, effort: String, target: Lang) -> Result<ApiTranslator> {
        let model = model.trim().to_string();
        if model.is_empty() {
            bail!("choose a model for {} to translate with", provider.name);
        }
        // A dub's description is read by its parts, which ` + ` and `:` separate
        // (`anuvox_core::engine::translated_by`).
        let name = provider.name.replace([':', '+'], "-");
        let (via, id) = match provider.kind {
            ProviderKind::Openai => (Via::OpenAi(OpenAi::new(provider, key, model.clone())), format!("api:{name}:{model}:v{PROMPT_VERSION}")),
            ProviderKind::Anthropic => {
                let id = if effort.is_empty() { format!("api:{name}:{model}:v{PROMPT_VERSION}") } else { format!("api:{name}:{model}:{effort}:v{PROMPT_VERSION}") };
                (Via::Anthropic(Box::new(AnthropicApi::new(provider, key, model, effort)?)), id)
            }
            ProviderKind::Local => bail!("the model on this computer is made with ApiTranslator::local"),
        };
        Ok(ApiTranslator {
            via,
            id,
            target,
            context_lines: CONTEXT_LINES,
            timeout: ANSWER_TIMEOUT,
            meter: spending::session(),
            price: None,
            cap: 0.0,
            glossary: BTreeMap::new(),
            earlier: VecDeque::new(),
        })
    }

    /// What its model costs, in dollars per million tokens read and written (0: not known), and
    /// the most this run of Anuvox may spend (0: no limit). Counted on `meter`.
    pub fn with_costs(mut self, price_in: f64, price_out: f64, cap: f64, meter: Arc<Meter>) -> ApiTranslator {
        self.price = (price_in > 0.0 || price_out > 0.0).then_some((price_in.max(0.0), price_out.max(0.0)));
        (self.cap, self.meter) = (cap.max(0.0), meter);
        self
    }

    /// What it sends stays on this computer.
    pub fn on_this_computer(&self) -> bool {
        match &self.via {
            Via::Local { .. } => true,
            Via::OpenAi(o) => o.on_this_computer(),
            Via::Anthropic(a) => a.on_this_computer(),
        }
    }

    /// The model on this computer, as the settings describe it. Its server starts at the first
    /// batch, and ends when this translator and every other user of it are gone.
    pub fn local(spec: LocalSpec, settings: &LocalModelConfig, target: Lang) -> ApiTranslator {
        // Named by its file, without the folder: the same file moved is the same model.
        let model = spec.model.file_stem().map(|s| s.to_string_lossy().replace([':', '+'], "-")).unwrap_or_default();
        let id = format!("api:{THIS_COMPUTER}:{model}:v{PROMPT_VERSION}");
        ApiTranslator {
            via: Via::Local { spec, model, server: None, client: None },
            id,
            target,
            context_lines: settings.context_lines,
            timeout: Duration::from_secs(settings.answer_seconds.max(1)),
            meter: spending::session(),
            price: None,
            cap: 0.0,
            glossary: BTreeMap::new(),
            earlier: VecDeque::new(),
        }
    }

    /// One batch, asked once.
    async fn once(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
        let paid = !matches!(self.via, Via::Local { .. });
        let spent = self.meter.now().dollars;
        if paid && self.cap > 0.0 && self.price.is_none() {
            return Err(Hopeless(
                "a limit for spending is set, but no price for this model, so nothing can be counted against it: enter the price in Settings, Dubbing, or remove the limit".into(),
            )
            .into());
        }
        if paid && self.cap > 0.0 && spent >= self.cap {
            return Err(
                UsedUp(format!("${spent:.2} spent on translating in this run of Anuvox, which reaches its limit of ${:.2}: raise it in Settings, Dubbing", self.cap)).into()
            );
        }
        // The schema as the services can enforce it: every object closed, every field required.
        let form = anthropic::json_schema::transform(schema());
        let system = format!("{} Answer with one JSON object and nothing else, of this form: {form}", system_prompt(self.target, &self.glossary));
        let message = batch_message(items, self.target);
        let mut turns: Vec<(bool, String)> = self.earlier.iter().flat_map(|(asked, answered, _)| [(true, asked.clone()), (false, answered.clone())]).collect();
        turns.push((true, message.clone()));
        let timeout = self.timeout;
        let asked = async {
            match &mut self.via {
                Via::OpenAi(o) => o.complete_json(&system, &turns, &form).await,
                Via::Anthropic(a) => a.complete_json(&system, &turns, &form).await,
                Via::Local { spec, model, server, client } => {
                    // Started at the first batch, and again if it stopped by itself.
                    if server.as_ref().is_none_or(|s| s.gone()) {
                        *client = None;
                        let started = local_server::get(spec).await?;
                        let at = Provider { base_url: started.base_url(), ..Provider::this_computer() };
                        *client = Some(OpenAi::new(at, None, model.clone()).with_timeout(timeout));
                        *server = Some(started);
                    }
                    let client = client.as_mut().ok_or_else(|| anyhow!("the model on this computer did not start"))?;
                    client.set_max_tokens(Some(most_tokens(items.len())));
                    let answer = client.complete_json(&system, &turns, &form).await;
                    if answer.is_err() && server.as_ref().is_some_and(|s| s.gone()) {
                        return Err(anyhow!("the model on this computer stopped (see {})", spec.log.display()));
                    }
                    answer
                }
            }
        };
        let (text, tokens) = tokio::time::timeout(timeout, asked).await.map_err(|_| anyhow!("no answer came in {} s", timeout.as_secs()))??;
        if paid {
            self.meter.add(tokens, self.price, items.iter().map(|i| i.seconds).sum());
        }
        let rows = take(read_answer(&text)?, items, &mut self.glossary);
        let answered = json!({"lines": rows.iter().map(|(id, text)| json!({"id": id, "text": text})).collect::<Vec<_>>(), "names": []});
        self.earlier.push_back((message, answered.to_string(), items.len()));
        while self.earlier.iter().map(|e| e.2).sum::<usize>() > self.context_lines {
            self.earlier.pop_front();
        }
        Ok(rows)
    }
}

#[async_trait]
impl Translator for ApiTranslator {
    fn id(&self) -> String {
        self.id.clone()
    }

    async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
        match self.once(items).await {
            // On this computer a smaller batch costs nothing to try: it is asked in halves.
            Err(e) if e.is::<CutOff>() && matches!(self.via, Via::Local { .. }) && items.len() >= 2 * SMALLEST_HALF => {
                tracing::info!("the answer for {} lines was cut off; they are asked in halves", items.len());
                let (first, second) = items.split_at(items.len() / 2);
                let mut rows = self.translate(first).await?;
                rows.extend(self.translate(second).await?);
                Ok(rows)
            }
            Err(e) if e.is::<CutOff>() => {
                let why = if matches!(self.via, Via::Local { .. }) { format!("{e}: give it more room (context in [local_model] of the settings)") } else { e.to_string() };
                Err(Hopeless(why).into())
            }
            other => other,
        }
    }

    fn terms(&self) -> BTreeMap<String, String> {
        self.glossary.clone()
    }

    fn learn(&mut self, terms: BTreeMap<String, String>) {
        self.glossary = terms;
    }
}
