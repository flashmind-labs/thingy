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
        Approved::on_resume(approved.iter().map(|&id| id.to_owned())),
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
async fn a_script_nobody_can_answer_fails_its_call_that_asks() {
    let mut fixture = fixture(&[]);
    tools::js::register(&mut fixture.registry, Arc::new(()), None);
    let code = "const args = { message_id: 'm', destination_id: 'archive' };
        const asked = await tools.outlook_send_email(args);
        const ran = await tools.alone(args);
        const missing = await tools.run_command({ command: 'ls' });
        return [asked.ok, ran.ok, missing.ok].join() + asked.output;";
    let script = ToolCall {
        id: "script".into(),
        name: tools::js::NAME.into(),
        arguments: json!({ "code": code }),
    };

    let result = fixture
        .registry
        .execute(&script, None, &CancellationToken::new())
        .await;

    let output = result.output();
    assert!(output.contains("false,true,false"), "{output}");
    assert!(output.contains("asks the user first"), "{output}");
    assert_eq!(fixture.ran.lock().expect("the calls").len(), 1);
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

/// Settles its own stop, as Meshy's paid tools do.
struct Settles(CancellationToken);

#[async_trait]
impl Tool for Settles {
    fn name(&self) -> &str {
        "generate_3d"
    }

    fn description(&self) -> &str {
        ""
    }

    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        self.0.cancelled().await;
        tokio::task::yield_now().await;
        Ok(ToolResult::failure(ctx.tool_call_id, "not charged"))
    }
}

/// Dropped half way, a paid 3D model would be charged and lost.
#[tokio::test]
async fn a_paid_model_is_left_to_settle_its_own_stop() {
    let token = CancellationToken::new();
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(Settles(token.clone())));

    let open = vec![call("m", "generate_3d")];
    let started = |_: &ToolCall| token.cancel();
    let (closed, _) = run_open_calls(&registry, open, Resume::Allowed, &token, started).await;

    assert_eq!(closed[0].1.output(), "not charged");
}

/// A question about what the user shows live.
mod live_watch {
    use crate::{
        account::user::User,
        app::{
            App, Draws, Message, ServerTools, Sight,
            testing::{WAIT, linked, with_mac_access},
        },
        protocol::{DeviceKind, LiveFrame, LiveSource, RunEvent, desktop::Access},
        store::CreateRun,
    };
    use async_trait::async_trait;
    use flashmind::types::{
        CompletionRequest, CompletionStream, FinishReason, LlmProvider, Model, ModelCapabilities,
        Provider, StreamEvent,
    };
    use std::sync::{Arc, Mutex, PoisonError};
    use tokio::{sync::Notify, time::timeout};
    use uuid::Uuid;

    /// How the model of the main turn behaves.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Answers {
        AtOnce,
        /// Starts writing and never ends.
        Forever,
        Fails,
    }

    struct Watcher {
        sees: bool,
        answers: Answers,
        requests: Arc<Mutex<Vec<CompletionRequest>>>,
        writing: Arc<Notify>,
    }

    #[async_trait]
    impl LlmProvider for Watcher {
        fn name(&self) -> &str {
            "test"
        }
        fn provider(&self) -> Provider {
            Provider::OpenAi
        }
        async fn capabilities(&self, _model: &Model) -> ModelCapabilities {
            ModelCapabilities {
                images: self.sees,
                ..ModelCapabilities::default()
            }
        }
        fn complete(&self, request: CompletionRequest) -> CompletionStream {
            let main = request.tools.iter().any(|tool| tool.name == "memory");
            self.requests
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(request);
            let answers = if main { self.answers } else { Answers::AtOnce };
            let writing = self.writing.clone();
            Box::pin(async_stream::stream! {
                if answers == Answers::Fails {
                    yield Err(anyhow::anyhow!("API error 400: broken"));
                    return;
                }

                yield Ok(StreamEvent::ContentDelta("Press Save.".into()));

                if answers == Answers::Forever {
                    writing.notify_one();
                    std::future::pending::<()>().await;
                }

                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            })
        }
    }

    fn frame(mark: u8, age_ms: u32) -> LiveFrame {
        LiveFrame {
            jpeg: vec![0xff, 0xd8, 0xff, mark, mark, mark],
            age_ms,
        }
    }

    fn asked(session_id: Uuid, spoken: bool) -> Message {
        Message {
            session_id,
            request_id: Uuid::new_v4(),
            message: "what do I press?".into(),
            bot_id: None,
            cron_id: None,
            scheduled: None,
            always_sent: false,
            woken: None,
            images: Vec::new(),
            files: Vec::new(),
            voice: None,
            spoken,
            screen: None,
            answer: None,
            model: None,
            thinking: None,
            origin: DeviceKind::Desktop {},
            platform: None,
            draws: Draws::default(),
            handed: None,
            sight: Some(Sight {
                source: LiveSource::Screen,
                frames: vec![frame(1, 1500), frame(2, 0)],
            }),
            resumed: false,
            untrusted: false,
        }
    }

    /// What a live turn sent to models, and what the chat kept of it.
    struct Seen {
        requests: Vec<CompletionRequest>,
        context: String,
        messages: String,
        /// What the run told the app went wrong.
        errors: Vec<String>,
    }

    impl Seen {
        /// The main turn's first request, as JSON.
        fn main(&self) -> String {
            let request = self
                .requests
                .iter()
                .find(|request| request.tools.iter().any(|tool| tool.name == "memory"))
                .expect("the main turn asked the model");
            format!("{:?}", request.messages)
        }
    }

    async fn watch(sees: bool, answers: Answers, spoken: bool) -> Seen {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let writing = Arc::new(Notify::new());
        let watcher = Watcher {
            sees,
            answers,
            requests: requests.clone(),
            writing: writing.clone(),
        };
        let linked = linked(Arc::new(watcher), ServerTools::default()).await;
        let (user, _mac, _sessions) = with_mac_access(&linked, Access::ALL).await;
        let chat = Uuid::new_v4();
        let errors = run(&linked.app, &user, asked(chat, spoken), answers, &writing).await;
        let context = user.context(chat).await.expect("the context reads");
        let messages = user.session_messages(chat).await.expect("messages read");
        Seen {
            requests: std::mem::take(&mut *requests.lock().unwrap_or_else(PoisonError::into_inner)),
            context: context
                .map(|context| format!("{:?}", context.conversation.entries()))
                .unwrap_or_default(),
            messages: format!("{messages:?}"),
            errors,
        }
    }

    async fn run(
        app: &Arc<App>,
        user: &Arc<User>,
        message: Message,
        answers: Answers,
        writing: &Notify,
    ) -> Vec<String> {
        let CreateRun::Created(run) = app.submit(user, message).await.expect("submitted") else {
            panic!("the run was not created");
        };
        let live = app.live(&run.id).await.expect("the run is live");

        if answers == Answers::Forever {
            timeout(WAIT, writing.notified())
                .await
                .expect("the reply starts");
            app.cancel(&run.id).await;
        }

        timeout(WAIT, live.done.cancelled())
            .await
            .expect("the run finishes");
        live.since(0)
            .into_iter()
            .filter_map(|event| match event.event {
                RunEvent::Error { message } => Some(message),
                _ => None,
            })
            .collect()
    }

    /// `frame(1, _)` and `frame(2, _)` as the model gets them.
    const OLDER: &str = "/9j/AQEB";
    const NEWER: &str = "/9j/AgIC";

    #[tokio::test]
    async fn live_turn_sends_frames_oldest_first_with_ages() {
        let seen = watch(true, Answers::AtOnce, false).await;
        let main = seen.main();
        let at = |text: &str| {
            main.find(text)
                .unwrap_or_else(|| panic!("no {text} in {main}"))
        };

        assert!(at("The screen 1.5 s ago:") < at(OLDER));
        assert!(at(OLDER) < at("The screen now:"));
        assert!(at("The screen now:") < at(NEWER));
        assert!(main.contains("Answer from the newest picture"));
    }

    #[tokio::test]
    async fn live_turn_skips_the_planner_and_mac_screen_tools() {
        let seen = watch(true, Answers::AtOnce, true).await;

        // The planner would have answered by itself, with no main turn.
        assert!(seen.main().contains("what do I press?"));

        for request in &seen.requests {
            assert!(
                !request
                    .tools
                    .iter()
                    .any(|tool| tool.name.starts_with("mac_") || tool.name.starts_with("chrome_"))
            );
        }
    }

    #[tokio::test]
    async fn live_turn_runs_on_the_chat_model() {
        let seen = watch(true, Answers::AtOnce, true).await;
        let main = seen
            .requests
            .iter()
            .find(|request| request.tools.iter().any(|tool| tool.name == "memory"))
            .expect("the main turn asked the model");

        assert_eq!(main.model.to_string(), "openai:test");
    }

    #[tokio::test]
    async fn live_turn_keeps_no_pictures() {
        let (done, stopped, failed) = tokio::join!(
            watch(true, Answers::AtOnce, false),
            watch(true, Answers::Forever, false),
            watch(true, Answers::Fails, false),
        );

        for seen in [&done, &stopped, &failed] {
            assert!(
                seen.context.contains("what do I press?"),
                "{}",
                seen.context
            );

            for kept in [&seen.context, &seen.messages] {
                assert!(!kept.contains(OLDER) && !kept.contains(NEWER), "{kept}");
                assert!(!kept.contains("The screen now:"), "{kept}");
            }

            // Only the main turn saw them: nothing described or summed them up.
            let saw = seen.requests.iter().filter(|request| {
                !request.tools.iter().any(|tool| tool.name == "memory")
                    && format!("{:?}", request.messages).contains(NEWER)
            });
            assert_eq!(saw.count(), 0);
        }

        assert!(done.context.contains("Press Save."));
    }

    #[tokio::test]
    async fn live_turn_needs_a_model_that_sees() {
        let seen = watch(false, Answers::AtOnce, false).await;

        assert!(
            !seen
                .requests
                .iter()
                .any(|request| request.tools.iter().any(|tool| tool.name == "memory")),
            "a model that cannot see is not asked"
        );
        assert_eq!(seen.errors, [crate::app::run::LIVE_BLIND]);
    }

    /// A live turn carried on, as after an approval or a restart, still only watches.
    #[tokio::test]
    async fn a_live_turn_carried_on_reaches_nothing_on_the_mac() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let writing = Arc::new(Notify::new());
        let watcher = Watcher {
            sees: true,
            answers: Answers::AtOnce,
            requests: requests.clone(),
            writing: writing.clone(),
        };
        let linked = linked(Arc::new(watcher), ServerTools::default()).await;
        let (user, _mac, _sessions) = with_mac_access(&linked, Access::ALL).await;
        let chat = Uuid::new_v4();
        let on_mac = |requests: &Mutex<Vec<CompletionRequest>>| {
            std::mem::take(&mut *requests.lock().unwrap_or_else(PoisonError::into_inner))
                .iter()
                .flat_map(|request| &request.tools)
                .any(|tool| tool.name == "mac_look")
        };
        let next = |resumed| Message {
            sight: None,
            resumed,
            ..asked(chat, false)
        };

        run(
            &linked.app,
            &user,
            asked(chat, false),
            Answers::AtOnce,
            &writing,
        )
        .await;
        run(&linked.app, &user, next(true), Answers::AtOnce, &writing).await;
        assert!(!on_mac(&requests));

        // An ordinary message in the same chat has its tools, also when carried on.
        run(&linked.app, &user, next(false), Answers::AtOnce, &writing).await;
        assert!(on_mac(&requests));
        run(&linked.app, &user, next(true), Answers::AtOnce, &writing).await;
        assert!(on_mac(&requests));
    }
}
