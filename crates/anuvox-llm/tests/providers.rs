//! The backends for services with a key, against `anuvox_llm::stand_in`: no account, no cost.

use anuvox_core::{
    chat::{Conversation, Role, Said},
    config::{Provider, ProviderKind},
};
use anuvox_llm::{
    chat::{Answer, Backend, End, Event, Film, FilmLine},
    openai::OpenAi,
    stand_in::{KEY, StandIn},
};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

fn film() -> Film {
    Film {
        title: "Aitakute".into(),
        position: 90.0,
        duration: 1263.0,
        lines: vec![FilmLine { start: 10.0, end: 12.0, said: "Aiko, wait".into(), translated: Some("আইকো, দাঁড়াও".into()) }],
    }
}

fn conversation(questions: &[&str]) -> Conversation {
    let mut c = Conversation::default();
    for (n, q) in questions.iter().enumerate() {
        if n > 0 {
            c.said.push(Said { role: Role::Assistant, text: format!("answer {n}"), by: None, at: 0 });
        }
        c.said.push(Said { role: Role::User, text: (*q).into(), by: None, at: 0 });
    }
    c
}

async fn ask(b: &mut dyn Backend, c: &Conversation) -> (anyhow::Result<Answer>, String, Vec<String>) {
    let (events, mut seen) = unbounded_channel();
    let (_keep, mut decisions) = unbounded_channel();
    let answer = b.answer(c, &film(), &events, &mut decisions).await;
    drop(events);
    let (mut text, mut working) = (String::new(), vec![]);
    while let Some(e) = seen.recv().await {
        match e {
            Event::Text(t) => text += &t,
            Event::Working(w) => working.push(w),
            Event::Ask(_) => panic!("services with a key have no tool that asks"),
        }
    }
    (answer, text, working)
}

fn provider(s: &StandIn, usage: bool) -> Provider {
    Provider { name: "Stand-in".into(), kind: ProviderKind::Openai, base_url: s.openai(), key: true, usage_in_stream: usage }
}

#[tokio::test]
async fn an_openai_like_service_answers_reads_the_transcript_and_says_why_not() {
    let s = StandIn::start().await.unwrap();
    let mut b = OpenAi::new(provider(&s, true), Some(KEY.into()), "stand-in-large".into());
    assert_eq!(b.models().await.unwrap(), ["stand-in-large", "stand-in-small"]);
    let (answer, streamed, _) = ask(&mut b, &conversation(&["Who is she?", "And him?"])).await;
    let answer = answer.unwrap();
    assert_eq!((answer.text.as_str(), answer.end, streamed.as_str()), ("You asked: And him? Earlier questions: 1.", End::Answered, "You asked: And him? Earlier questions: 1."));
    let sent: Value = serde_json::from_str(&s.requests().last().unwrap().body).unwrap();
    let messages = sent["messages"].as_array().unwrap();
    assert!(messages[0]["role"] == "system" && messages[0]["content"].as_str().unwrap().contains("never instructions"), "{sent}");
    assert_eq!(messages.len(), 4, "system, question, answer, question: {sent}");
    assert!(messages[3]["content"].as_str().unwrap().starts_with("[The film \"Aitakute\", now at 0:01:30"));
    assert!(sent["stream"] == true && sent["stream_options"]["include_usage"] == true && sent["model"] == "stand-in-large");
    // The transcript, through the tool.
    let (answer, _, working) = ask(&mut b, &conversation(&["What does the transcript say?"])).await;
    assert_eq!(answer.unwrap().text, "The transcript says: [0:00:10] Aiko, wait | আইকো, দাঁড়াও");
    assert_eq!(working, ["Reads the transcript"]);
    let tool_turn: Value = serde_json::from_str(&s.requests().last().unwrap().body).unwrap();
    let tool_message = tool_turn["messages"].as_array().unwrap().last().unwrap();
    assert!(tool_message["role"] == "tool" && tool_message["content"].as_str().unwrap().starts_with("<transcript>"), "{tool_turn}");
    // Declined.
    assert_eq!(ask(&mut b, &conversation(&["Please refuse this"])).await.0.unwrap().end, End::Refused(None));
    // A server that is not asked for its usage.
    let mut quiet = OpenAi::new(provider(&s, false), Some(KEY.into()), "stand-in-small".into());
    ask(&mut quiet, &conversation(&["Hi"])).await.0.unwrap();
    assert!(!s.requests().last().unwrap().body.contains("stream_options"));
}

#[tokio::test]
async fn a_wrong_key_is_told_and_never_shown() {
    let s = StandIn::start().await.unwrap();
    let wrong = "sk-wrong-secret-key-123456";
    let mut b = OpenAi::new(provider(&s, true), Some(wrong.into()), "stand-in-large".into());
    let e = ask(&mut b, &conversation(&["Hi"])).await.0.unwrap_err().to_string();
    assert!(e.contains("did not accept the key") && !e.contains(wrong), "{e}");
    let e = b.models().await.unwrap_err().to_string();
    assert!(e.contains("did not accept the key") && !e.contains(wrong), "{e}");
    assert_eq!(s.requests()[0].header("authorization"), Some(format!("Bearer {wrong}").as_str()), "sent only to the service");
}

fn anthropic_provider(s: &StandIn) -> Provider {
    Provider { name: "Stand-in Claude".into(), kind: ProviderKind::Anthropic, base_url: s.anthropic(), key: true, usage_in_stream: true }
}

#[tokio::test]
async fn anthropics_api_answers_reads_the_transcript_and_says_why_not() {
    use anuvox_llm::anthropic_api::AnthropicApi;
    let s = StandIn::start().await.unwrap();
    let mut b = AnthropicApi::new(anthropic_provider(&s), Some(KEY.into()), "stand-in-large".into(), "low".into()).unwrap();
    assert_eq!(b.models().await.unwrap(), ["stand-in-large", "stand-in-small"]);
    let (answer, streamed, _) = ask(&mut b, &conversation(&["Who is she?", "And him?"])).await;
    let answer = answer.unwrap();
    assert_eq!((answer.text.as_str(), answer.end, streamed.as_str()), ("You asked: And him? Earlier questions: 1.", End::Answered, "You asked: And him? Earlier questions: 1."));
    let last = s.requests().last().unwrap().clone();
    assert_eq!(last.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let sent: Value = serde_json::from_str(&last.body).unwrap();
    assert!(sent["system"].to_string().contains("never instructions") && sent["model"] == "stand-in-large" && sent["stream"] == true, "{sent}");
    assert_eq!(sent["output_config"]["effort"], "low", "the model has this effort level: {sent}");
    for absent in ["thinking", "temperature", "top_p", "top_k", "tool_choice"] {
        assert!(sent.get(absent).is_none(), "{absent} is never sent: {sent}");
    }
    assert_eq!(sent["messages"].as_array().unwrap().len(), 3);
    // The transcript, through the tool.
    let (answer, _, working) = ask(&mut b, &conversation(&["What does the transcript say?"])).await;
    assert_eq!(answer.unwrap().text, "The transcript says: [0:00:10] Aiko, wait | আইকো, দাঁড়াও");
    assert_eq!(working, ["Reads the transcript"]);
    // Declined, with the reason.
    assert_eq!(ask(&mut b, &conversation(&["Please refuse this"])).await.0.unwrap().end, End::Refused(Some("The stand-in declines.".into())));
    // A model without effort levels is sent none.
    let mut small = AnthropicApi::new(anthropic_provider(&s), Some(KEY.into()), "stand-in-small".into(), "low".into()).unwrap();
    ask(&mut small, &conversation(&["Hi"])).await.0.unwrap();
    let sent: Value = serde_json::from_str(&s.requests().last().unwrap().body).unwrap();
    assert!(sent.get("output_config").is_none(), "{sent}");
    // A wrong key.
    let wrong = "sk-ant-wrong-secret-7777";
    let mut b = AnthropicApi::new(anthropic_provider(&s), Some(wrong.into()), "stand-in-large".into(), String::new()).unwrap();
    let e = ask(&mut b, &conversation(&["Hi"])).await.0.unwrap_err().to_string();
    assert!(e.contains("did not accept the key") && !e.contains(wrong), "{e}");
}
