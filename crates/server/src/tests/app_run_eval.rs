use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A tool that counts the calls that reached it.
struct Fake {
    name: &'static str,
    ran: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Fake {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        "fake"
    }

    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        Ok(ToolResult::success(ctx.tool_call_id, "done"))
    }
}

struct Dried {
    registry: ToolRegistry,
    blocked: Arc<Mutex<Refused>>,
    ran: Vec<(&'static str, Arc<AtomicUsize>)>,
}

fn dried(names: &[&'static str]) -> Dried {
    let mut registry = ToolRegistry::new();
    let mut ran = Vec::new();

    for name in names {
        let count = Arc::new(AtomicUsize::new(0));
        registry.register(Arc::new(Fake {
            name,
            ran: count.clone(),
        }));
        ran.push((*name, count));
    }

    let blocked = Arc::new(Mutex::new(Refused::new()));
    dry_run(&mut registry, Arc::new(Judge::default()), blocked.clone());
    Dried {
        registry,
        blocked,
        ran,
    }
}

impl Dried {
    async fn call(&self, name: &str, id: &str, args: Value) -> String {
        let cancel = CancellationToken::new();
        let tool = self.registry.get(name).expect("registered").clone();
        tool.execute(ToolContext::new(id, args, None, &cancel))
            .await
            .expect("tool answers")
            .output()
    }

    fn runs(&self, name: &str) -> usize {
        let (_, count) = self.ran.iter().find(|(n, _)| *n == name).expect("fake");
        count.load(Ordering::SeqCst)
    }

    fn blocked(&self, id: &str) -> bool {
        crate::lock(&self.blocked).contains_key(id)
    }
}

#[tokio::test]
async fn an_acting_call_is_refused_and_kept_while_a_read_runs() {
    let tools = dried(&["GMAIL_SEND_EMAIL", "GMAIL_FETCH_EMAILS"]);

    let sent = tools
        .call(
            "GMAIL_SEND_EMAIL",
            "send",
            json!({"recipient_email": "someone@example.com", "body": "hello"}),
        )
        .await;
    let read = tools
        .call(
            "GMAIL_FETCH_EMAILS",
            "fetch",
            json!({"query": "from:someone"}),
        )
        .await;

    assert_eq!(sent, permissions::DENIED);
    assert!(sent.starts_with("Not done: the user denied it."));
    assert_eq!(tools.runs("GMAIL_SEND_EMAIL"), 0);
    assert!(tools.blocked("send"));
    assert_eq!(
        crate::lock(&tools.blocked).get("send"),
        Some(&json!({"recipient_email": "someone@example.com", "body": "hello"}))
    );
    assert_eq!(read, "done");
    assert_eq!(tools.runs("GMAIL_FETCH_EMAILS"), 1);
    assert!(!tools.blocked("fetch"));
}

#[tokio::test]
async fn unknown_tools_and_server_writes_count_as_acting() {
    let tools = dried(&["mystery_tool", "mcp_notes_write", "memory", "cron_create"]);

    tools.call("mystery_tool", "a", json!({})).await;
    tools
        .call("mcp_notes_write", "b", json!({"text": "x"}))
        .await;
    tools
        .call("memory", "c", json!({"action": "store", "text": "x"}))
        .await;
    tools
        .call("cron_create", "d", json!({"schedule": "daily"}))
        .await;
    let recalled = tools
        .call("memory", "e", json!({"action": "recall", "query": "x"}))
        .await;

    for name in ["mystery_tool", "mcp_notes_write", "cron_create"] {
        assert_eq!(tools.runs(name), 0, "{name} ran");
    }
    for id in ["a", "b", "c", "d"] {
        assert!(tools.blocked(id), "call {id} not kept");
    }
    assert_eq!(recalled, "done");
    assert_eq!(tools.runs("memory"), 1);
}

#[test]
fn history_is_cut_before_the_message_and_its_context() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("first question"));
    conversation.add(ConversationEntry::assistant("first answer"));
    conversation.add(ConversationEntry::system_message("turn context"));
    let mut memory = ConversationEntry::system_message("a recalled memory");
    memory.kind = flashmind::core::EntryKind::Developer {
        content: "a recalled memory".to_owned(),
        tag: Some("beep_recalled_memory".to_owned()),
        metadata: Some(json!({"id": "m1"})),
    };
    conversation.add(memory);
    conversation.add(ConversationEntry::user("second question, tweaked"));
    conversation.add(ConversationEntry::assistant("second answer"));

    cut_before(&mut conversation, "question, tweaked").expect("found");

    let left: Vec<&str> = conversation
        .entries()
        .iter()
        .filter(|entry| !entry.is_system())
        .map(|entry| entry.content())
        .collect();
    assert_eq!(left, ["first question", "first answer"]);
    assert!(cut_before(&mut conversation, "not there").is_err());
}

#[test]
fn the_report_shows_what_would_have_been_sent() {
    let request = EvalModels {
        user: "user".to_owned(),
        chat: "chat".to_owned(),
        prompt: "ask them".to_owned(),
        models: vec!["openrouter:vendor/model".to_owned()],
        thinking: Some(ReasoningLevel::High),
        fresh: true,
        before_message: None,
        max_calls: Some(25),
        sequential: false,
    };
    let run = ModelRun {
        model: "openrouter:vendor/model".to_owned(),
        calls: vec![
            Call {
                id: "1".to_owned(),
                name: "GMAIL_FETCH_EMAILS".to_owned(),
                args: json!({"query": "q"}),
                outcome: Outcome::Ran { success: true },
            },
            Call {
                id: "2".to_owned(),
                name: "GMAIL_SEND_EMAIL".to_owned(),
                args: json!({"body": "the full text"}),
                outcome: Outcome::Blocked,
            },
        ],
        reply: "Sent.".to_owned(),
        ..ModelRun::default()
    };

    let report = report(&request, &History::Fresh, ReasoningLevel::High, &[run]);

    assert!(report.contains("- Thinking: high"));
    assert!(report.contains("| openrouter:vendor/model | replied | 2 | 1 |"));
    assert!(report.contains("### Would have sent"));
    assert!(report.contains("\"body\": \"the full text\""));
    assert!(report.contains("(NOT DONE)"));
}

fn said(text: &str, minute: u32) -> StoredMessage {
    use chrono::TimeZone;

    StoredMessage {
        id: i64::from(minute),
        chat_id: Uuid::nil(),
        turn_id: None,
        sent_at: Utc.with_ymd_and_hms(2026, 12, 1, 9, minute, 0).unwrap(),
        author_id: None,
        body: match text.strip_prefix("assistant: ") {
            Some(content) => StoredBody::Assistant {
                content: content.to_owned(),
            },
            None => StoredBody::User {
                content: text.to_owned(),
                turn: Default::default(),
            },
        },
        images: Vec::new(),
    }
}

#[test]
fn the_cut_is_when_the_first_user_message_holding_the_text_was_sent() {
    let messages = [
        said("assistant: the plan is ready", 1),
        said("What is the plan?", 2),
        said("Tell me the plan again", 3),
    ];

    assert_eq!(
        cut_time(&messages, "the plan"),
        Some(messages[1].sent_at),
        "the assistant's message does not count"
    );
    assert_eq!(cut_time(&messages, "again"), Some(messages[2].sent_at));
    assert_eq!(cut_time(&messages, "missing"), None);

    let kept = chat::sent_before(messages.to_vec(), cut_time(&messages, "plan?"));
    assert_eq!(kept, messages[..1].to_vec());
    assert_eq!(
        chat::sent_before(messages.to_vec(), None),
        messages.to_vec()
    );
}

#[test]
fn only_memories_changed_before_the_cut_are_kept() {
    use crate::store::kept_before;
    use chrono::TimeZone;

    let cut = Utc.with_ymd_and_hms(2026, 12, 1, 9, 2, 0).unwrap();
    let before = Some(Utc.with_ymd_and_hms(2026, 12, 1, 9, 1, 59).unwrap());
    let at_cut = Some(cut);

    assert!(kept_before(before, Some(cut)));
    assert!(!kept_before(at_cut, Some(cut)));
    assert!(
        !kept_before(None, Some(cut)),
        "a memory of unknown time is hidden"
    );
    assert!(kept_before(None, None) && kept_before(at_cut, None));
}
