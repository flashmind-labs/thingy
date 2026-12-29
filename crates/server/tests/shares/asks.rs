//! What the assistant and the jobs around it may keep of a chat that another
//! person shared: what they are told, and what waits for the user's OK.

use super::{
    Harness,
    added::{COPIED, whole},
    asked, message, replied,
};
use chrono::{TimeDelta, Utc};
use flashmind::{
    core::{Conversation, ConversationEntry},
    types::{CompletionRequest, ToolCall},
};
use std::time::{Duration, Instant};
use thingy_server::{
    memory::watchers::{self, WatchersConfig},
    protocol::{
        ActiveRun, AnswerApproval, Approval, ApprovalDecision, DeviceQuery, HistoryEntry,
        ListMemories, RunEvent,
    },
    store::{ChatSearchFilter, StepBody},
};
use uuid::Uuid;

/// What a job is told of a chat that another person shared.
const NOTE: &str = "Only what the user wrote themself in this chat counts";

/// A tool result that holds copied messages.
const MARK: &str = "[Holds text from a chat that another person shared]\n";

impl Harness {
    async fn memories(&self) -> Vec<String> {
        let memories = self.client().call(&ListMemories {}).await;
        let memories = memories.expect("the memories").into_iter();
        memories.map(|memory| memory.content).collect()
    }

    /// The card that waits in `chat`, with its call.
    async fn card(&self, chat: Uuid) -> Option<(String, Approval)> {
        match self.history(chat).await.pop()? {
            HistoryEntry::Approval { query_id, approval } => Some((query_id, approval)),
            _ => None,
        }
    }

    async fn answer_card(&self, chat: Uuid, query_id: &str, decision: ApprovalDecision) {
        let answer = AnswerApproval {
            session_id: chat,
            query_id: query_id.to_owned(),
            decision,
            for_session: false,
            secrets: false,
            choices: false,
            browser: false,
            trips: false,
        };
        self.client().call(&answer).await.expect("answered");
        let active = ActiveRun { session_id: chat };

        self.until(async || {
            let run = self.client().call(&active).await.expect("the run");
            run.is_none().then_some(())
        })
        .await;
    }
}

fn is_keeper(request: &CompletionRequest) -> bool {
    request.tools.iter().any(|tool| tool.name == "read_new")
}

/// Whether `request` is of a job that reads chats, not of the chat itself.
fn is_job(request: &CompletionRequest, system: &str) -> bool {
    let turn = request.tools.iter().any(|tool| tool.name == "chat_search");
    !turn && request.messages[0].content.contains(system)
}

/// Fifteen calls make the review of skills due.
fn enough_calls() -> String {
    vec!["get_time {}"; 15].join("\n")
}

#[tokio::test]
async fn jobs_that_learn_are_told_whose_chat_it_was() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;

    // The memory keeper and the review of skills read a turn that ran.
    for chat in [shared, own] {
        let told = chat == shared;
        let marker = format!("OWN {chat}");
        h.say(chat, &format!("{}\n{marker}", enough_calls())).await;
        let kept = h
            .until_asked(|request| is_keeper(request) && whole(request).contains(&marker))
            .await;
        assert_eq!(whole(&kept).contains(NOTE), told, "{}", whole(&kept));
        let reviewed = h
            .until_asked(|request| is_job(request, "skills") && whole(request).contains(&marker))
            .await;
        assert_eq!(whole(&reviewed).contains(NOTE), told);
    }

    // The watchers read turns that only the store has.
    let result = |at: usize| StepBody::Tool {
        call_id: format!("call-{at}"),
        name: "read_email".into(),
        output: "mail".into(),
        success: true,
        description: String::new(),
        arguments: String::new(),
    };

    for chat in [shared, own] {
        let steps = vec![
            asked(&format!("WATCHED {chat}")),
            result(1),
            result(2),
            result(3),
            replied("Your sister lives in Lisbon."),
        ];
        h.add(chat, steps).await;
    }

    let mut settings = watchers::Settings::new(&WatchersConfig::default(), h.app.llm());
    settings.timing.quiet = TimeDelta::zero();
    settings.sweep_every = Duration::from_millis(20);
    watchers::start(&h.app, settings);

    for (chat, job) in [
        (shared, "long-term memory of Thingy"),
        (shared, "skills"),
        (own, "long-term memory of Thingy"),
        (own, "skills"),
    ] {
        let marker = format!("WATCHED {chat}");
        let read = h
            .until_asked(|request| is_job(request, job) && whole(request).contains(&marker))
            .await;
        assert_eq!(whole(&read).contains(NOTE), chat == shared, "{job}");
    }
}

#[tokio::test]
async fn a_review_that_starts_inside_a_turn_looks_at_what_came_before() {
    let h = Harness::new().await;
    let chat = h.chat_of(vec![asked("hi")]).await;
    let mut db = h.db.connection().await.expect("a connection");
    // The last review ended between two results of one turn, the first of a shared chat.
    let start = Utc::now() - TimeDelta::minutes(5);
    let call = |id: &str| ToolCall {
        id: id.into(),
        name: "read_file".into(),
        arguments: serde_json::json!({}),
    };
    let mut entries = [
        ConversationEntry::user("OWN read it"),
        ConversationEntry::assistant_with_tool_calls("", vec![call("a")], None),
        ConversationEntry::tool("a", format!("{MARK}a chat")),
        ConversationEntry::assistant_with_tool_calls("", vec![call("b")], None),
        ConversationEntry::tool("b", "COPIED to a file"),
    ];
    let mut context = Conversation::new();

    for (entry, second) in entries.iter_mut().zip(0..) {
        entry.timestamp = start + TimeDelta::seconds(second);
        context.add(entry.clone());
    }

    sqlx::query("UPDATE sessions SET context = $2 WHERE chat_id = $1")
        .bind(chat)
        .bind(serde_json::to_string(&context).expect("a context"))
        .execute(&mut db)
        .await
        .expect("saved");
    sqlx::query("INSERT INTO skill_reviews (chat_id, turns, since) VALUES ($1, 0, $2)")
        .bind(chat)
        .bind(start + TimeDelta::seconds(3))
        .execute(&mut db)
        .await
        .expect("saved");

    h.say(chat, &enough_calls()).await;

    let reviewed = h.until_asked(|request| is_job(request, "skills")).await;
    let read = whole(&reviewed);
    assert!(read.contains("User: get_time"), "{read}");
    assert!(!read.contains("OWN read it"), "{read}");
    assert!(!read.contains("COPIED"), "{read}");
}

#[tokio::test]
async fn a_memory_from_a_shared_chat_waits_for_the_user() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let store = |text: &str| {
        let arguments = serde_json::json!({ "action": "store", "content": text });
        format!("memory {arguments}")
    };

    // As ever in the user's own chats.
    h.say(own, &store("The user likes tea")).await;
    assert_eq!(h.memories().await, ["The user likes tea"]);
    assert_eq!(h.card(own).await, None);

    let text = "The user has a sister in Lisbon, see https://example.com/a?b=c";
    h.say(shared, &store(text)).await;
    assert_eq!(h.memories().await.len(), 1);
    let (query, card) = h.card(shared).await.expect("a card");
    assert_eq!(card.app, "Memories");
    assert_eq!(card.action, "save a memory from a shared chat");
    assert!(
        card.fields.iter().any(|field| field.value == text),
        "{card:?}"
    );
    h.answer_card(shared, &query, ApprovalDecision::Deny {})
        .await;
    assert_eq!(h.memories().await.len(), 1);

    // "Always" allows the one call, and the next asks again.
    for text in ["The user has a cat", "The user has a dog"] {
        h.say(shared, &store(text)).await;
        let (query, _) = h.card(shared).await.expect("a card");
        h.answer_card(shared, &query, ApprovalDecision::Always {})
            .await;
        assert!(h.memories().await.contains(&text.to_owned()));
    }

    // Changing and deleting show what is there now.
    let memories = h.client().call(&ListMemories {}).await;
    let mut memories = memories.expect("the memories").into_iter();
    let tea = memories.find(|memory| memory.content == "The user likes tea");
    let id = tea.expect("the memory").id;
    let update =
        serde_json::json!({ "action": "update", "id": id, "content": "They like it black" });
    let forget = serde_json::json!({ "action": "forget", "id": id });

    for arguments in [update, forget] {
        h.say(shared, &format!("memory {arguments}")).await;
        let (query, card) = h.card(shared).await.expect("a card");
        let shows = |text: &str| card.fields.iter().any(|field| field.value == text);
        assert!(shows("The user likes tea"), "{card:?}");
        assert_eq!(
            shows("They like it black"),
            arguments.get("content").is_some()
        );
        h.answer_card(shared, &query, ApprovalDecision::Deny {})
            .await;
    }

    assert!(
        h.memories()
            .await
            .contains(&"The user likes tea".to_owned())
    );

    // Reading asks nothing.
    let recall = r#"memory {"action":"recall","query":""}"#;
    h.say(shared, recall).await;
    assert_eq!(h.card(shared).await, None);
}

#[tokio::test]
async fn nothing_that_lasts_is_kept_from_a_shared_chat_without_the_user() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let id = Uuid::new_v4();
    let calls = [
        (
            "skill",
            r#"{"action":"create","name":"N","description":"D","body":"KEPT"}"#.to_owned(),
        ),
        (
            "skill",
            r#"{"action":"update","name":"N","body":"KEPT"}"#.to_owned(),
        ),
        (
            "cron_create",
            r#"{"schedule":"0 9 * * *","task":"KEPT"}"#.to_owned(),
        ),
        ("cron_edit", format!(r#"{{"id":"{id}","task":"KEPT"}}"#)),
        ("cron_delete", format!(r#"{{"id":"{id}"}}"#)),
        (
            "schedule_once",
            r#"{"datetime":"2099-01-01T00:00:00","task":"KEPT"}"#.to_owned(),
        ),
        (
            "event_routine",
            r#"{"topic":"mail","label":"L","task":"KEPT"}"#.to_owned(),
        ),
        ("routine_check", format!(r#"{{"routine":"{id}"}}"#)),
        (
            "event_topics",
            r#"{"changes":[{"topic":"github_ci","enabled":false}]}"#.to_owned(),
        ),
        (
            "place_save",
            r#"{"name":"KEPT","latitude":1,"longitude":1}"#.to_owned(),
        ),
        ("place_delete", r#"{"name":"KEPT"}"#.to_owned()),
        (
            "place_routine",
            r#"{"place":"P","when":"arrive","label":"L","task":"KEPT","repeat":"once"}"#.to_owned(),
        ),
        ("habit", r#"{"action":"create","habit":"KEPT"}"#.to_owned()),
        ("habit", r#"{"action":"log","habit":"KEPT"}"#.to_owned()),
        ("habit", r#"{"action":"delete","habit":"KEPT"}"#.to_owned()),
        ("document_index", r#"{"text":"KEPT","name":"N"}"#.to_owned()),
        ("document_forget", format!(r#"{{"document_id":"{id}"}}"#)),
        (
            "bot_create",
            r#"{"name":"N","description":"D","instructions":"KEPT"}"#.to_owned(),
        ),
        (
            "bot_update",
            format!(r#"{{"id":"{id}","instructions":"KEPT"}}"#),
        ),
        ("bot_delete", format!(r#"{{"id":"{id}"}}"#)),
        (
            "dashboard_save",
            r#"{"title":"T","source":"KEPT"}"#.to_owned(),
        ),
        ("dashboard_delete", format!(r#"{{"id":"{id}"}}"#)),
    ];

    for (tool, arguments) in &calls {
        h.say(shared, &format!("{tool} {arguments}")).await;
        let (query, card) = h
            .card(shared)
            .await
            .unwrap_or_else(|| panic!("{tool} asks"));
        assert!(card.action.ends_with(" from a shared chat"), "{card:?}");

        if arguments.contains("KEPT") {
            let shown = card.fields.iter().any(|field| field.value == "KEPT");
            assert!(shown, "{tool}: {card:?}");
        }

        h.answer_card(shared, &query, ApprovalDecision::Deny {})
            .await;
    }

    for reads in [
        "skill {\"action\":\"list\"}",
        "habit {\"action\":\"status\"}",
        "event_topics {}",
        "cron_list {}",
        "place_list {}",
    ] {
        h.say(shared, reads).await;
        assert_eq!(h.card(shared).await, None, "{reads}");
    }
}

#[tokio::test]
async fn a_script_in_a_shared_chat_asks_too() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let code = "await tools.memory({ action: 'store', content: 'KEPT' });";
    let text = format!("js {}", serde_json::json!({ "code": code }));
    let client = h.client();
    let mut events = client
        .stream(&message(shared, &text, Vec::new()))
        .await
        .expect("the chat starts");
    let mut asked = 0;

    while let Some(event) = events.next().await.expect("the stream reads") {
        let RunEvent::DeviceQuery {
            query_id,
            query: DeviceQuery::Approve { approval },
        } = event.event
        else {
            continue;
        };
        asked += 1;
        assert!(approval.fields.iter().any(|field| field.value == "KEPT"));
        assert!(h.memories().await.is_empty());
        let answer = AnswerApproval {
            session_id: shared,
            query_id,
            decision: ApprovalDecision::Deny {},
            for_session: false,
            secrets: false,
            choices: false,
            browser: false,
            trips: false,
        };
        client.call(&answer).await.expect("answered");
    }

    assert_eq!(asked, 1);
    assert!(h.memories().await.is_empty());
}

#[tokio::test]
async fn searching_a_long_tool_turn_is_quick() {
    let h = Harness::new().await;
    let chat = h.chat_of(vec![asked("OWN long turn")]).await;
    let mut db = h.db.connection().await.expect("a connection");
    // One turn with 6,000 results that match, as any user can have. None has copied text, which
    // takes the longest to find out.
    sqlx::query(
        "WITH rows AS (
             INSERT INTO messages (chat_id, role, turn_id, content, sent_at)
             SELECT $1, 'tool', (SELECT min(id) FROM messages WHERE chat_id = $1), '', now()
             FROM generate_series(1, 6000) RETURNING id
         )
         INSERT INTO tool_calls (message_id, call_id, name, output, success)
         SELECT id, id::text, 'read_file', 'needle', TRUE
         FROM rows",
    )
    .bind(chat)
    .execute(&mut db)
    .await
    .expect("the turn is saved");

    let started = Instant::now();
    let found = h
        .user
        .search_chat_messages("needle", &ChatSearchFilter::default(), 20)
        .await
        .expect("matches");
    let took = started.elapsed();

    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|hit| !hit.copied));
    assert!(took < Duration::from_secs(1), "{took:?}");
}
