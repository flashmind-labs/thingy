use super::*;
use crate::apps::permissions::{Approved, ServerHints};
use async_trait::async_trait;
use flashmind::types::tool::ToolContext;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// A tool that records each call it runs and how many ran at once.
struct Moving {
    name: &'static str,
    concurrent: bool,
    ran: Arc<Mutex<Vec<String>>>,
    running: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Moving {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        ""
    }

    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(10)).await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        self.ran
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ctx.tool_call_id.to_owned());
        Ok(ToolResult::success(ctx.tool_call_id, "moved"))
    }

    fn concurrent(&self) -> bool {
        self.concurrent
    }
}

struct Fixture {
    registry: ToolRegistry,
    ran: Arc<Mutex<Vec<String>>>,
    most: Arc<AtomicUsize>,
}

/// Outlook's move under ask first, with `approved` allowed once, beside a send and a serial tool.
fn fixture(approved: &[&str]) -> Fixture {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let tool = |name, concurrent| {
        Arc::new(Moving {
            name,
            concurrent,
            ran: ran.clone(),
            running: running.clone(),
            most: most.clone(),
        }) as Arc<dyn Tool>
    };
    let tools = bound::wrap(vec![
        tool("outlook_move_message", true),
        tool("outlook_send_email", true),
    ]);
    let mut registry = ToolRegistry::new();

    for tool in permissions::guard(
        tools,
        Rules::default(),
        Approved(approved.iter().map(|&id| id.to_owned()).collect()),
        &HashSet::new(),
        &ServerHints::new(),
        None,
    ) {
        registry.register(tool);
    }

    registry.register(tool("alone", false));
    Fixture {
        registry,
        ran,
        most,
    }
}

fn call(id: &str, name: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: json!({"message_id": id, "destination_id": "archive"}),
    }
}

fn moves(count: usize) -> Vec<ToolCall> {
    (0..count)
        .map(|n| call(&format!("m{n}"), "outlook_move_message"))
        .collect()
}

fn ids(closed: &[(ToolCall, ToolResult)]) -> Vec<&str> {
    closed.iter().map(|(call, _)| call.id.as_str()).collect()
}

#[tokio::test]
async fn an_allowed_card_runs_every_move_it_listed_a_few_at_a_time_in_order() {
    let open = moves(22);
    let covered: Vec<&str> = open.iter().map(|call| call.id.as_str()).collect();
    let fixture = fixture(&covered);
    let token = CancellationToken::new();
    let started = AtomicUsize::new(0);

    let (closed, parked) = run_open_calls(
        &fixture.registry,
        open.clone(),
        Resume::Allowed,
        &token,
        |_| {
            started.fetch_add(1, Ordering::SeqCst);
        },
    )
    .await;

    assert!(parked.is_none());
    assert_eq!(ids(&closed), covered);
    assert!(closed.iter().all(|(_, result)| result.output() == "moved"));
    assert_eq!(started.load(Ordering::SeqCst), 22);
    assert_eq!(fixture.most.load(Ordering::SeqCst), bound::AT_ONCE);
}

#[tokio::test]
async fn a_call_the_card_did_not_cover_asks_again_and_stops_later_batches() {
    // The send was not on the moves' card, and the serial tool comes after it.
    let open = vec![
        call("a", "outlook_move_message"),
        call("send", "outlook_send_email"),
        call("b", "outlook_move_message"),
        call("after", "alone"),
    ];
    let fixture = fixture(&["a", "b"]);
    let token = CancellationToken::new();

    let (closed, parked) =
        run_open_calls(&fixture.registry, open, Resume::Allowed, &token, |_| {}).await;

    assert_eq!(parked.map(|parked| parked.call_id).as_deref(), Some("send"));
    assert_eq!(ids(&closed), ["a", "b"]);
    let mut ran = fixture
        .ran
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    ran.sort();
    assert_eq!(ran, ["a", "b"]);
}

#[tokio::test]
async fn a_denied_card_runs_none_it_covered_and_a_new_message_runs_none() {
    let open = moves(3);
    let covered: HashSet<String> = ["m0", "m1", "m2"].map(str::to_owned).into();
    let fixture = fixture(&[]);
    let token = CancellationToken::new();

    let (closed, parked) = run_open_calls(
        &fixture.registry,
        open.clone(),
        Resume::Denied(&covered),
        &token,
        |_| panic!("nothing runs"),
    )
    .await;

    assert!(parked.is_none());
    assert!(
        closed
            .iter()
            .all(|(_, result)| result.output() == permissions::DENIED)
    );

    let (closed, _) = run_open_calls(&fixture.registry, open, Resume::Skipped, &token, |_| {
        panic!("nothing runs")
    })
    .await;

    assert_eq!(ids(&closed), ["m0", "m1", "m2"]);
    assert!(
        closed
            .iter()
            .all(|(_, result)| result.output() == permissions::SKIPPED)
    );
    assert!(
        fixture
            .ran
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
}

#[test]
fn a_serial_call_runs_alone_between_batches() {
    let fixture = fixture(&[]);
    let open = vec![
        call("a", "outlook_move_message"),
        call("b", "outlook_move_message"),
        call("mid", "alone"),
        call("c", "outlook_move_message"),
    ];
    let batches: Vec<Vec<String>> = resumed_batches(&fixture.registry, open)
        .into_iter()
        .map(|batch| batch.into_iter().map(|call| call.id).collect())
        .collect();

    assert_eq!(batches, [vec!["a", "b"], vec!["mid"], vec!["c"]]);
}
