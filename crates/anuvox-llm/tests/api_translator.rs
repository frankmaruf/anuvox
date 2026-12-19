//! Translation through a provider (FR-AI-006), against `anuvox_llm::stand_in`: no account, no
//! key of anybody's, no cost.

use anuvox_core::{
    config::{Provider, ProviderKind},
    engine::{Hopeless, TranslateItem, Translator, UsedUp, translated_by},
    lang,
};
use anuvox_llm::{
    api_translator::ApiTranslator,
    stand_in::{KEY, StandIn},
};
use serde_json::Value;

fn items(ids: std::ops::Range<u32>) -> Vec<TranslateItem> {
    ids.map(|id| TranslateItem { id, text: format!("line {id}"), seconds: 2.0, too_long: None }).collect()
}

fn translator(s: &StandIn, kind: ProviderKind, model: &str, effort: &str) -> ApiTranslator {
    let (name, base_url) = match kind {
        ProviderKind::Openai => ("Stand-in", s.openai()),
        ProviderKind::Anthropic => ("Stand-in Claude", s.anthropic()),
        ProviderKind::Local => unreachable!("tests/local_model.rs"),
    };
    let provider = Provider { name: name.into(), kind, base_url, key: true };
    ApiTranslator::new(provider, Some(KEY.into()), model.into(), effort.into(), lang::target("bn").unwrap()).unwrap()
}

/// The bodies of the translation requests the stand-in got, in order.
fn asked(s: &StandIn) -> Vec<Value> {
    s.requests().iter().filter(|r| r.method == "POST").filter_map(|r| serde_json::from_str(&r.body).ok()).collect()
}

fn system(body: &Value) -> String {
    body["system"].as_str().map(String::from).unwrap_or_else(|| body["messages"][0]["content"].as_str().unwrap_or_default().to_string())
}

#[tokio::test]
async fn an_openai_like_service_translates_with_the_names_and_lines_before() {
    let s = StandIn::start().await.unwrap();
    let mut t = translator(&s, ProviderKind::Openai, "stand-in-large", "low");
    assert_eq!(t.id(), "api:Stand-in:stand-in-large:v1", "no effort is sent, so none is in the id");
    assert_eq!(translated_by(&format!("{} + omnivoice:x", t.id())), Some("Stand-in"));
    assert_eq!((translated_by("claude-code:m:low:v1 + omnivoice:x"), translated_by("as written + x")), (None, None));
    assert_eq!(t.translate(&items(1..3)).await.unwrap(), [(1, "অনুবাদ 1".to_string()), (2, "অনুবাদ 2".to_string())]);
    assert_eq!(t.terms().get("Aiko").map(String::as_str), Some("আইকো"));
    t.translate(&items(3..4)).await.unwrap();
    let bodies = asked(&s);
    let second = &bodies[1];
    assert_eq!(second["response_format"]["type"], "json_schema");
    assert_eq!(second["response_format"]["json_schema"]["schema"]["additionalProperties"], false);
    assert!(system(second).contains("Aiko = আইকো") && system(second).contains("JSON"), "the names chosen so far");
    let turns = second["messages"].as_array().unwrap();
    assert_eq!(turns.len(), 4, "instructions, the batch before, its answer, this batch: {turns:?}");
    assert!(turns[1]["content"].as_str().unwrap().contains("line 1") && turns[2]["content"].as_str().unwrap().contains("অনুবাদ 2"));
    assert!(second.get("tools").is_none() && second["stream"].is_null(), "no tools, no stream");

    // Only so many lines before go along.
    for n in 0..5u32 {
        t.translate(&items(10 + n * 40..50 + n * 40)).await.unwrap();
    }
    let last = asked(&s).pop().unwrap();
    let earlier = last["messages"].as_array().unwrap().len() - 2;
    assert_eq!(earlier, 6, "three batches of 40 before, as asked and as answered");
}

#[tokio::test]
async fn services_differ_in_how_an_answer_comes_and_each_is_read() {
    let s = StandIn::start().await.unwrap();
    // A service that takes no schema is asked for any JSON object, and keeps to that.
    let mut t = translator(&s, ProviderKind::Openai, "stand-in-plain", "");
    assert_eq!(t.translate(&items(1..3)).await.unwrap().len(), 2);
    t.translate(&items(3..5)).await.unwrap();
    let kinds: Vec<Value> = asked(&s).iter().map(|b| b["response_format"]["type"].clone()).collect();
    assert_eq!(kinds, ["json_schema", "json_object", "json_object"]);
    // Wrapped in a fence, or a line short: what is there is taken; the line left out is asked
    // for again by the dub.
    assert_eq!(translator(&s, ProviderKind::Openai, "stand-in-fenced", "").translate(&items(1..3)).await.unwrap().len(), 2);
    assert_eq!(translator(&s, ProviderKind::Openai, "stand-in-missing", "").translate(&items(1..4)).await.unwrap(), [(1, "অনুবাদ 1".to_string()), (2, "অনুবাদ 2".to_string())]);
}

#[tokio::test]
async fn failures_are_told_plainly_and_no_credit_waits() {
    let s = StandIn::start().await.unwrap();
    for kind in [ProviderKind::Openai, ProviderKind::Anthropic] {
        // Asking again would end the same way: only another model can help.
        let e = translator(&s, kind, "stand-in-cut", "").translate(&items(1..3)).await.unwrap_err();
        assert!(e.to_string().contains("cut off") && e.is::<Hopeless>(), "{kind:?}: {e:#}");
        let e = translator(&s, kind, "stand-in-refuse", "").translate(&items(1..3)).await.unwrap_err();
        assert!(e.to_string().contains("declined") && e.is::<Hopeless>(), "{kind:?}: {e:#}");
        let e = translator(&s, kind, "stand-in-broke", "").translate(&items(1..3)).await.unwrap_err();
        assert!(e.is::<UsedUp>() && e.to_string().contains("no credit"), "{kind:?}: {e:#}");
    }
    // A limit of requests a minute is tried again soon, not waited for like no credit.
    let e = translator(&s, ProviderKind::Openai, "stand-in-busy", "").translate(&items(1..3)).await.unwrap_err();
    assert!(!e.is::<UsedUp>() && e.to_string().contains("asks to wait"), "{e:#}");
    let provider = Provider { name: "Stand-in".into(), kind: ProviderKind::Openai, base_url: s.openai(), key: true };
    let mut wrong = ApiTranslator::new(provider.clone(), Some("sk-wrong".into()), "stand-in-large".into(), String::new(), lang::target("bn").unwrap()).unwrap();
    let e = wrong.translate(&items(1..3)).await.unwrap_err();
    assert!(e.to_string().contains("did not accept the key") && !e.is::<UsedUp>() && !e.to_string().contains("sk-wrong"), "{e:#}");
    let none = ApiTranslator::new(provider, Some(KEY.into()), " ".into(), String::new(), lang::target("bn").unwrap());
    assert!(none.err().unwrap().to_string().contains("choose a model"));
}

#[tokio::test]
async fn anthropics_api_translates_with_a_schema_and_the_effort_where_the_model_has_it() {
    let s = StandIn::start().await.unwrap();
    let mut t = translator(&s, ProviderKind::Anthropic, "stand-in-large", "low");
    assert_eq!(t.id(), "api:Stand-in Claude:stand-in-large:low:v1");
    t.learn([("Ren".to_string(), "রেন".to_string())].into());
    assert_eq!(t.translate(&items(1..3)).await.unwrap().len(), 2);
    let body = asked(&s).pop().unwrap();
    assert_eq!(body["output_config"]["effort"], "low");
    assert_eq!(body["output_config"]["format"]["schema"]["additionalProperties"], false);
    assert!(system(&body).contains("Ren = রেন") && body.get("tools").is_none(), "{body}");
    assert_eq!(t.terms().len(), 2);
    // A service that takes no schema is told the form in words, from then on.
    let mut plain = translator(&s, ProviderKind::Anthropic, "stand-in-plain", "");
    assert_eq!(plain.translate(&items(1..3)).await.unwrap().len(), 2);
    plain.translate(&items(3..4)).await.unwrap();
    let formats: Vec<bool> = asked(&s).iter().rev().take(3).map(|b| b["output_config"]["format"].is_null()).collect();
    assert_eq!(formats, [true, true, false], "newest first");
}

#[tokio::test]
async fn what_translating_costs_is_counted_and_a_limit_pauses_it() {
    use anuvox_llm::spending::{Meter, Tokens};
    let s = StandIn::start().await.unwrap();
    let meter = std::sync::Arc::new(Meter::default());
    // A thousand tokens read per batch and ten written per line, at $0.50 and $2 per million.
    let mut t = translator(&s, ProviderKind::Openai, "stand-in-large", "").with_costs(0.5, 2.0, 0.0012, meter.clone());
    t.translate(&items(1..5)).await.unwrap();
    let spent = meter.now();
    assert_eq!(spent.tokens, Tokens { input: 1000, output: 40 });
    assert!((spent.dollars - 0.00058).abs() < 1e-9 && (spent.film_seconds - 8.0).abs() < 1e-9, "{spent:?}");
    t.translate(&items(5..9)).await.unwrap();
    // $0.00116 so far, under the limit of $0.0012: one more batch is asked, and then no more.
    t.translate(&items(9..13)).await.unwrap();
    let before = asked(&s).len();
    let e = t.translate(&items(13..17)).await.unwrap_err();
    assert!(e.is::<UsedUp>() && e.to_string().contains("raise it in Settings"), "{e:#}");
    assert_eq!(asked(&s).len(), before, "nothing asked over the limit");
    // Anthropic's API counts the same way; with no price the tokens are counted, not dollars.
    let other = std::sync::Arc::new(Meter::default());
    let mut a = translator(&s, ProviderKind::Anthropic, "stand-in-large", "").with_costs(0.0, 0.0, 0.0, other.clone());
    a.translate(&items(1..3)).await.unwrap();
    assert_eq!((other.now().tokens, other.now().dollars, other.now().unpriced), (Tokens { input: 50, output: 9 }, 0.0, true));
    // A limit with no price could never be reached: nothing is asked until one is given.
    let none = std::sync::Arc::new(Meter::default());
    let before = asked(&s).len();
    let e = translator(&s, ProviderKind::Openai, "stand-in-large", "").with_costs(0.0, 0.0, 1.0, none).translate(&items(1..3)).await.unwrap_err();
    assert!(e.is::<Hopeless>() && e.to_string().contains("no price"), "{e:#}");
    assert_eq!(asked(&s).len(), before);
}
