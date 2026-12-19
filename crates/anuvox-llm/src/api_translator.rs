//! Translation through a provider reached with a key (FR-AI-006): Anthropic's Messages API, or
//! any service that copies OpenAI's chat API, with the same instructions and answer as Claude
//! Code's translation. It gets no tools. Such a service keeps no conversation, so every batch
//! brings the names and terms chosen so far and the lines just before it with their
//! translations (FR-TR-003).

use crate::{
    anthropic_api::AnthropicApi,
    openai::OpenAi,
    translation::{PROMPT_VERSION, batch_message, read_answer, schema, system_prompt, take},
};
use anuvox_core::{
    config::{Provider, ProviderKind},
    engine::{TranslateItem, Translator},
    lang::Lang,
};
use anyhow::{Result, bail};
use async_trait::async_trait;
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};

/// Lines of earlier batches sent along with each batch, with their translations.
const CONTEXT_LINES: usize = 120;
/// A batch from a model on this computer can be slow; longer than this, and it is given up.
const ANSWER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

enum Via {
    OpenAi(OpenAi),
    Anthropic(Box<AnthropicApi>),
}

pub struct ApiTranslator {
    via: Via,
    id: String,
    target: Lang,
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
        };
        Ok(ApiTranslator { via, id, target, glossary: BTreeMap::new(), earlier: VecDeque::new() })
    }
}

#[async_trait]
impl Translator for ApiTranslator {
    fn id(&self) -> String {
        self.id.clone()
    }

    async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
        // The schema as the services can enforce it: every object closed, every field required.
        let form = anthropic::json_schema::transform(schema());
        let system = format!("{} Answer with one JSON object and nothing else, of this form: {form}", system_prompt(self.target, &self.glossary));
        let message = batch_message(items, self.target);
        let mut turns: Vec<(bool, String)> = self.earlier.iter().flat_map(|(asked, answered, _)| [(true, asked.clone()), (false, answered.clone())]).collect();
        turns.push((true, message.clone()));
        let asked = async {
            match &mut self.via {
                Via::OpenAi(o) => o.complete_json(&system, &turns, &form).await,
                Via::Anthropic(a) => a.complete_json(&system, &turns, &form).await,
            }
        };
        let text = tokio::time::timeout(ANSWER_TIMEOUT, asked).await.map_err(|_| anyhow::anyhow!("no answer came in {} s", ANSWER_TIMEOUT.as_secs()))??;
        let rows = take(read_answer(&text)?, items, &mut self.glossary);
        let answered = json!({"lines": rows.iter().map(|(id, text)| json!({"id": id, "text": text})).collect::<Vec<_>>(), "names": []});
        self.earlier.push_back((message, answered.to_string(), items.len()));
        while self.earlier.iter().map(|e| e.2).sum::<usize>() > CONTEXT_LINES {
            self.earlier.pop_front();
        }
        Ok(rows)
    }

    fn terms(&self) -> BTreeMap<String, String> {
        self.glossary.clone()
    }

    fn learn(&mut self, terms: BTreeMap<String, String>) {
        self.glossary = terms;
    }
}
