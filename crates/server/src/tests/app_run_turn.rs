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

mod mac_access {
    use crate::{
        app::{
            Draws, Message, ServerTools,
            testing::{WAIT, linked, with_mac_access},
        },
        protocol::{DeviceKind, desktop::Access},
        store::CreateRun,
    };
    use async_trait::async_trait;
    use flashmind::types::{
        CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider, StreamEvent,
    };
    use std::fmt::Write;
    use std::sync::{Arc, Mutex, PoisonError};
    use tokio::time::timeout;
    use uuid::Uuid;

    /// What the main turn offered: its system prompt and its tools' names.
    #[derive(Default)]
    struct Offered {
        system: String,
        tools: Vec<String>,
        definitions: Vec<flashmind::types::ToolDefinition>,
    }

    /// Answers at once, keeping what the main turn offered.
    #[derive(Default)]
    struct Recorder(Arc<Mutex<Offered>>);

    #[async_trait]
    impl LlmProvider for Recorder {
        fn name(&self) -> &str {
            "test"
        }
        fn provider(&self) -> Provider {
            Provider::OpenAi
        }
        fn complete(&self, request: CompletionRequest) -> CompletionStream {
            if request.tools.iter().any(|tool| tool.name == "memory") {
                let mut offered = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                offered.system = request.messages[0].content.to_string();
                offered.tools = request.tools.iter().map(|tool| tool.name.clone()).collect();
                offered.definitions = request.tools.clone();
            }

            Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("Done.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            })
        }
    }

    fn typed(session_id: Uuid) -> Message {
        Message {
            session_id,
            request_id: Uuid::new_v4(),
            message: "tidy my downloads".into(),
            cron_id: None,
            scheduled: None,
            always_sent: false,
            woken: None,
            images: Vec::new(),
            files: Vec::new(),
            voice: None,
            spoken: false,
            screen: None,
            answer: None,
            model: None,
            thinking: None,
            origin: DeviceKind::Desktop {},
            platform: None,
            draws: Draws {
                charts: true,
                cards: true,
                sources: true,
                secrets: true,
                choices: true,
            },
            handed: None,
            resumed: false,
        }
    }

    /// The tools and prompt a typed turn gets from a Mac that allows `access`.
    async fn offered(access: Access) -> Offered {
        let recorder = Recorder::default();
        let seen = recorder.0.clone();
        // Keys nothing uses: the recorder never calls a tool, but the web tools are offered.
        let tools = ServerTools {
            search: Some(Arc::new(
                crate::tools::search::SearchTool::new("unused".into()).expect("a search tool"),
            )),
            firecrawl_key: Some("unused".to_owned().into()),
            ..ServerTools::default()
        };
        let linked = linked(Arc::new(recorder), tools).await;
        let (user, _mac, _sessions) = with_mac_access(&linked, access).await;
        let CreateRun::Created(run) = linked
            .app
            .submit(&user, typed(Uuid::new_v4()))
            .await
            .expect("submitted")
        else {
            panic!("the run was not created");
        };
        let live = linked.app.live(&run.id).await.expect("the run is live");
        timeout(WAIT, live.done.cancelled())
            .await
            .expect("the run finishes");

        std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner))
    }

    const SCREEN: &[&str] = &["mac_look", "mac_screenshot", "mac_click", "chrome_read"];
    const COMMANDS: &[&str] = &["run_command", "read_file", "send_file"];

    fn has(offered: &Offered, names: &[&str]) -> bool {
        names
            .iter()
            .all(|name| offered.tools.iter().any(|tool| tool == name))
    }

    fn has_none(offered: &Offered, names: &[&str]) -> bool {
        !names
            .iter()
            .any(|name| offered.tools.iter().any(|tool| tool == name))
    }

    #[tokio::test]
    async fn a_mac_that_allows_only_commands_gets_no_screen_tools() {
        let offered = offered(Access {
            commands: true,
            screen: false,
        })
        .await;

        assert!(has(&offered, COMMANDS), "{:?}", offered.tools);
        assert!(has_none(&offered, SCREEN), "{:?}", offered.tools);
        assert!(offered.system.contains("run_command"));
        assert!(offered.system.contains("does not let you see the screen"));
        assert!(!offered.system.contains("mac_look"));
    }

    #[tokio::test]
    async fn a_mac_that_allows_only_the_screen_runs_no_commands() {
        let offered = offered(Access {
            commands: false,
            screen: true,
        })
        .await;

        assert!(has(&offered, SCREEN), "{:?}", offered.tools);
        assert!(offered.system.contains("mac_look"));
        assert!(offered.system.contains("does not let you run commands"));
        assert!(!offered.system.contains("run_command"));
    }

    #[tokio::test]
    async fn a_mac_that_allows_both_gets_every_tool() {
        let offered = offered(Access::ALL).await;

        assert!(has(&offered, SCREEN), "{:?}", offered.tools);
        assert!(has(&offered, COMMANDS), "{:?}", offered.tools);
        assert!(!offered.system.contains("does not let you"));
    }

    #[tokio::test]
    async fn a_mac_that_allows_nothing_gets_no_mac_tools_or_prompt() {
        let offered = offered(Access {
            commands: false,
            screen: false,
        })
        .await;

        assert!(has_none(&offered, SCREEN), "{:?}", offered.tools);
        assert!(has_none(&offered, &["run_command"]), "{:?}", offered.tools);
        assert!(!offered.system.contains("user's Mac"));
    }

    /// Every capability the test server has, with the Mac on and off: the prompt and every
    /// tool's description and arguments. `THINGY_PROMPT_OUT` names a file to write them to,
    /// to read the whole of what the model gets.
    #[tokio::test]
    async fn nothing_the_model_reads_names_a_stale_tool() {
        let mut everything = String::new();

        for access in [
            Access::ALL,
            Access {
                commands: false,
                screen: false,
            },
        ] {
            let offered = offered(access).await;
            let _ = write!(everything, "{}\n\n# Tools\n", offered.system);

            for tool in &offered.definitions {
                let _ = write!(
                    everything,
                    "\n## {}\n\n{}\n\n```json\n{}\n```\n",
                    tool.name, tool.description, tool.parameters
                );
            }
            everything.push_str("\n---\n\n");
        }

        for stale in crate::app::run::prompt::tests::STALE {
            assert!(!everything.contains(stale), "{stale} is named");
        }

        if let Ok(path) = std::env::var("THINGY_PROMPT_OUT") {
            std::fs::write(path, everything).expect("the prompt is written");
        }
    }
}
