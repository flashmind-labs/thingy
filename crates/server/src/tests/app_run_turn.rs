use super::*;
use crate::apps::permissions::{Approved, ServerHints};
use async_trait::async_trait;
use flashmind::types::tool::ToolContext;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Mutex, PoisonError},
};

/// A tool that records each call it runs.
struct Moving {
    name: &'static str,
    concurrent: bool,
    ran: Arc<Mutex<Vec<String>>>,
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
}

/// Outlook's move under ask first, with `approved` allowed once, beside a send and a serial tool.
fn fixture(approved: &[&str]) -> Fixture {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let tool = |name, concurrent| {
        Arc::new(Moving {
            name,
            concurrent,
            ran: ran.clone(),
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
    Fixture { registry, ran }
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
