use super::*;
use crate::store::TestDb;
use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, CompletionStream, FinishReason, LlmProvider, Message, Provider,
    ProviderSort, StreamEvent, TokenUsage, ToolDefinition,
};
use futures::StreamExt;
use leaks::{Holdback, LeakedCall, Pushed, parse};
use serde_json::json;
use std::sync::Mutex;

fn tool(name: &str, required: &[&str]) -> ToolDefinition {
    ToolDefinition {
        name: name.to_owned(),
        description: String::new(),
        parameters: json!({ "type": "object", "required": required }),
        deferred: false,
    }
}

fn tools() -> Vec<ToolDefinition> {
    vec![tool("notify_user", &["message"]), tool("screenshot", &[])]
}

/// Pushes `deltas` and returns what was shown and the markup, if any.
fn hold(deltas: &[&str]) -> (String, Option<String>) {
    let mut holdback = Holdback::default();
    let mut shown = String::new();
    let mut markup: Option<String> = None;

    for delta in deltas {
        if let Some(markup) = &mut markup {
            markup.push_str(delta);
            continue;
        }

        match holdback.push(delta) {
            Pushed::Text(text) => shown.push_str(&text),
            Pushed::Leak { before, markup: m } => {
                shown.push_str(&before);
                markup = Some(m);
            }
        }
    }

    if markup.is_none() {
        shown.push_str(&holdback.finish());
    }

    (shown, markup)
}

#[test]
fn a_marker_split_across_deltas_never_shows() {
    let (shown, markup) = hold(&[
        "Looking now…<",
        "｜DS",
        "ML｜ invoke name=\"x\">",
        "</｜DSML｜ invoke>",
    ]);
    assert_eq!(shown, "Looking now…");
    assert_eq!(
        markup.as_deref(),
        Some("<｜DSML｜ invoke name=\"x\"></｜DSML｜ invoke>")
    );

    let (shown, markup) = hold(&["a <|tool", "▁calls▁begin|>"]);
    assert_eq!((shown.as_str(), markup.is_some()), ("a ", true));
}

#[test]
fn text_that_only_looks_like_a_marker_is_shown_whole() {
    assert_eq!(
        hold(&["1 <", " 2 and <b>bold</b>"]),
        ("1 < 2 and <b>bold</b>".to_owned(), None)
    );
    // A held `<` at the very end is released when the reply ends.
    assert_eq!(hold(&["ends with <"]), ("ends with <".to_owned(), None));
    assert_eq!(hold(&["<tool", "box>"]), ("<toolbox>".to_owned(), None));
}

#[test]
fn well_formed_dsml_reads_back_as_calls() {
    let markup = "<｜DSML｜function_calls>\n<｜DSML｜invoke name=\"notify_user\">\n<｜DSML｜parameter name=\"message\" string=\"true\">Done</｜DSML｜parameter>\n<｜DSML｜parameter name=\"urgent\" string=\"false\">true</｜DSML｜parameter>\n</｜DSML｜invoke>\n<｜DSML｜invoke name=\"screenshot\">\n</｜DSML｜invoke>\n</｜DSML｜function_calls>";
    assert_eq!(
        parse(markup, &tools()),
        Some(vec![
            LeakedCall {
                name: "notify_user".into(),
                arguments: json!({ "message": "Done", "urgent": true }),
            },
            LeakedCall {
                name: "screenshot".into(),
                arguments: json!({}),
            },
        ])
    );
}

#[test]
fn malformed_or_unknown_markup_does_not_read_back() {
    // A value with no named parameter around it.
    let stray = "<｜DSML｜ calls> <｜DSML｜ invoke name=\"screenshot\" string=\"true\">the inbox</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>";
    assert_eq!(parse(stray, &tools()), None);
    // A required argument is missing.
    let empty = "<｜DSML｜ invoke name=\"notify_user\">\n\n</｜DSML｜ invoke>";
    assert_eq!(parse(empty, &tools()), None);
    // A tool the request does not offer, and a call cut off mid-way.
    let unknown = "<｜DSML｜invoke name=\"rm_rf\"></｜DSML｜invoke>";
    assert_eq!(parse(unknown, &tools()), None);
    let cut = "<｜DSML｜invoke name=\"screenshot\">";
    assert_eq!(parse(cut, &tools()), None);
}

#[test]
fn special_token_and_tagged_json_calls_read_back() {
    let deepseek = "<｜tool▁calls▁begin｜><｜tool▁call▁begin｜>function<｜tool▁sep｜>notify_user\n```json\n{\"message\": \"hi\"}\n```<｜tool▁call▁end｜><｜tool▁calls▁end｜>";
    let newer = "<｜tool▁calls▁begin｜><｜tool▁call▁begin｜>notify_user<｜tool▁sep｜>{\"message\": \"hi\"}<｜tool▁call▁end｜><｜tool▁calls▁end｜>";
    let kimi = "<|tool_calls_section_begin|><|tool_call_begin|>functions.notify_user:0<|tool_call_argument_begin|>{\"message\": \"hi\"}<|tool_call_end|><|tool_calls_section_end|>";
    let hermes =
        "<tool_call>{\"name\": \"notify_user\", \"arguments\": {\"message\": \"hi\"}}</tool_call>";
    let expected = Some(vec![LeakedCall {
        name: "notify_user".into(),
        arguments: json!({ "message": "hi" }),
    }]);

    for markup in [deepseek, newer, kimi, hermes] {
        assert_eq!(parse(markup, &tools()), expected, "{markup}");
    }
}

#[test]
fn ignores_join_the_request_routing_or_the_defaults() {
    let defaults = ProviderPreferences {
        zdr: Some(true),
        sort: Some(ProviderSort::Throughput),
        ..Default::default()
    };
    let leaked = vec!["Leaky".to_owned()];

    // None keeps zero data retention from the defaults.
    let routing = with_ignored(None, &defaults, &leaked).unwrap();
    assert_eq!(
        (routing.zdr, routing.ignore.clone()),
        (Some(true), leaked.clone())
    );
    // The request's own routing keeps its fields and its ignores.
    let own = ProviderPreferences {
        order: vec!["Fast".into()],
        ignore: vec!["Leaky".into(), "Slow".into()],
        ..Default::default()
    };
    let routing = with_ignored(Some(own), &defaults, &leaked).unwrap();
    assert_eq!(routing.order, ["Fast"]);
    assert_eq!(routing.ignore, ["Leaky", "Slow"]);
    // Nothing to skip leaves no routing as none.
    assert!(with_ignored(None, &defaults, &[]).is_none());
}

/// One scripted reply: its text deltas and the provider that served it.
struct Reply {
    deltas: Vec<&'static str>,
    provider: &'static str,
}

/// A provider that answers each call with the next scripted reply and keeps
/// the routing each call went out with.
struct Scripted {
    replies: Mutex<Vec<Reply>>,
    routing: Mutex<Vec<Option<ProviderPreferences>>>,
}

impl Scripted {
    fn new(replies: Vec<Reply>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies),
            routing: Mutex::new(Vec::new()),
        })
    }

    fn routing(&self) -> Vec<Option<ProviderPreferences>> {
        self.routing.lock().unwrap().clone()
    }
}

#[async_trait]
impl LlmProvider for Scripted {
    fn name(&self) -> &str {
        "scripted"
    }

    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.routing
            .lock()
            .unwrap()
            .push(request.provider_preferences.clone());
        let reply = self.replies.lock().unwrap().remove(0);
        Box::pin(async_stream::stream! {
            for delta in reply.deltas {
                yield Ok(StreamEvent::ContentDelta(delta.to_owned()));
            }
            yield Ok(StreamEvent::Usage(TokenUsage {
                provider: Some(reply.provider.to_owned()),
                ..Default::default()
            }));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

fn request() -> CompletionRequest {
    let mut request = CompletionRequest::new(
        "openrouter:vendor/model".parse().unwrap(),
        vec![Message::user("hi")],
    );
    request.tools = tools();
    request.user = Some("alice".into());
    request
}

fn defaults() -> ProviderPreferences {
    ProviderPreferences {
        zdr: Some(true),
        ..Default::default()
    }
}

/// The text shown, the tool calls as (name, arguments) and the finish reason.
async fn drain(stream: CompletionStream) -> (String, Vec<(String, String)>, Option<FinishReason>) {
    let events: Vec<_> = stream.collect().await;
    let mut text = String::new();
    let mut calls = Vec::new();
    let mut finished = None;

    for event in events {
        match event.unwrap() {
            StreamEvent::ContentDelta(delta) => text.push_str(&delta),
            StreamEvent::ToolCallStart { name, .. } => calls.push((name, String::new())),
            StreamEvent::ToolCallDelta { arguments, .. } => {
                calls.last_mut().unwrap().1.push_str(&arguments)
            }
            StreamEvent::Finished(reason) => {
                assert!(finished.is_none(), "one finish only");
                finished = Some(reason);
            }
            _ => {}
        }
    }

    (text, calls, finished)
}

#[tokio::test]
async fn markup_that_reads_back_becomes_a_tool_call_and_the_provider_is_skipped_after() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let learned = LearnedIgnores::load(store.clone()).await.unwrap();
    let inner = Scripted::new(vec![
        Reply {
            deltas: vec![
                "On it. <｜DSML｜invoke name=\"notify_user\"><｜DSML｜parameter name=\"message\" string=\"true\">Done",
                "</｜DSML｜parameter></｜DSML｜invoke>",
            ],
            provider: "Leaky",
        },
        Reply {
            deltas: vec!["Fine."],
            provider: "Good",
        },
    ]);
    let routed = Routed::new(inner.clone(), learned.clone(), defaults());

    let (text, calls, finished) = drain(routed.complete(request())).await;
    assert_eq!(text, "On it. ");
    assert_eq!(
        calls,
        [("notify_user".to_owned(), r#"{"message":"Done"}"#.to_owned())]
    );
    assert_eq!(finished, Some(FinishReason::ToolCalls));

    // The next call to the model skips it, on the defaults' routing, and
    // the server remembers it after a restart.
    assert_eq!(drain(routed.complete(request())).await.0, "Fine.");
    let sent = inner.routing();
    assert!(sent[0].is_none());
    let second = sent[1].clone().unwrap();
    assert_eq!(
        (second.zdr, second.ignore),
        (Some(true), vec!["Leaky".to_owned()])
    );
    let reloaded = LearnedIgnores::load(store).await.unwrap();
    assert_eq!(reloaded.of("vendor/model"), ["Leaky"]);
    assert!(reloaded.of("vendor/other").is_empty());

    assert!(reloaded.forget("vendor/model", "Leaky").await.unwrap());
    assert!(reloaded.of("vendor/model").is_empty());
}

#[tokio::test]
async fn markup_that_does_not_read_back_is_retried_without_its_provider() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let learned = LearnedIgnores::load(store).await.unwrap();
    let inner = Scripted::new(vec![
        Reply {
            deltas: vec![
                "Checking first…",
                "<｜DSML｜ invoke name=\"notify_user\">\n\n</｜DSML｜ invoke>",
            ],
            provider: "Leaky",
        },
        Reply {
            deltas: vec!["Checking ", "first… All clear."],
            provider: "Good",
        },
    ]);
    let routed = Routed::new(inner.clone(), learned.clone(), defaults());

    let (text, calls, finished) = drain(routed.complete(request())).await;
    // The retry's repeat of the shown text is left out.
    assert_eq!(text, "Checking first… All clear.");
    assert!(calls.is_empty());
    assert_eq!(finished, Some(FinishReason::Stop));
    let sent = inner.routing();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].as_ref().unwrap().ignore, ["Leaky"]);
    assert_eq!(learned.of("vendor/model"), ["Leaky"]);
}

#[tokio::test]
async fn a_retry_that_leaks_again_ends_without_the_markup() {
    let db = TestDb::new().await.unwrap();
    let learned = LearnedIgnores::load(db.store().await.unwrap())
        .await
        .unwrap();
    let inner = Scripted::new(vec![
        Reply {
            deltas: vec!["<｜DSML｜ calls>x"],
            provider: "Leaky",
        },
        Reply {
            deltas: vec!["Sure. <|tool▁calls▁begin|>junk"],
            provider: "Worse",
        },
    ]);
    let routed = Routed::new(inner.clone(), learned.clone(), defaults());

    let (text, calls, finished) = drain(routed.complete(request())).await;
    assert_eq!(text, "Sure. ");
    assert!(calls.is_empty());
    assert_eq!(finished, Some(FinishReason::Stop));
    assert_eq!(inner.routing().len(), 2);
    assert_eq!(learned.of("vendor/model"), ["Leaky", "Worse"]);
}
