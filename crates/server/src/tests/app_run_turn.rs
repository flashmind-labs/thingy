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

/// Outlook's move under ask first, beside a send and a serial tool.
fn fixture() -> Fixture {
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
        Approved::default(),
        &HashSet::new(),
        &ServerHints::new(),
        None,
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
    let mut fixture = fixture();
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
    let fixture = fixture();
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
            mentions: Vec::new(),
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
            read_shared: false,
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
        /// The main turn's first request.
        fn asked(&self) -> &CompletionRequest {
            self.requests
                .iter()
                .find(|request| request.tools.iter().any(|tool| tool.name == "memory"))
                .expect("the main turn asked the model")
        }

        /// The messages of [`Self::asked`], as text.
        fn main(&self) -> String {
            format!("{:?}", self.asked().messages)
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
        let live = app.live(&run.id).expect("the run is live");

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
    async fn live_turn_runs_on_the_chat_model_without_the_planner_or_mac_screen_tools() {
        let seen = watch(true, Answers::AtOnce, true).await;

        // The planner would have answered by itself, with no main turn.
        assert!(seen.main().contains("what do I press?"));
        assert_eq!(seen.asked().model.to_string(), "openai:test");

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
        let (user, mac, _sessions) = with_mac_access(&linked, Access::ALL).await;
        let chat = Uuid::new_v4();
        let take = |requests: &Mutex<Vec<CompletionRequest>>| {
            std::mem::take(&mut *requests.lock().unwrap_or_else(PoisonError::into_inner))
        };
        let has_tool = |batch: &[CompletionRequest], name: &str| {
            batch
                .iter()
                .flat_map(|request| &request.tools)
                .any(|tool| tool.name == name)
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
        let _ = take(&requests);
        run(&linked.app, &user, next(true), Answers::AtOnce, &writing).await;
        assert!(!has_tool(&take(&requests), "mac_look"));

        // An ordinary message in the same chat has its tools, also when carried on.
        run(&linked.app, &user, next(false), Answers::AtOnce, &writing).await;
        assert!(has_tool(&take(&requests), "mac_look"));
        run(&linked.app, &user, next(true), Answers::AtOnce, &writing).await;
        assert!(has_tool(&take(&requests), "mac_look"));

        // A phone turn reaches the online Mac's tools and desktop skills until the Mac goes offline.
        let phone = || Message {
            request_id: Uuid::new_v4(),
            origin: DeviceKind::Phone {},
            sight: None,
            ..asked(Uuid::new_v4(), false)
        };
        run(&linked.app, &user, phone(), Answers::AtOnce, &writing).await;
        let online = take(&requests);
        for tool in ["mac_look", "run_command", "command_session", "ask_secret"] {
            assert!(
                has_tool(&online, tool),
                "missing {tool} while Mac is online"
            );
        }
        let main = online
            .iter()
            .find(|request| request.tools.iter().any(|tool| tool.name == "memory"))
            .expect("the main turn request");
        let online_text = format!("{:?}", main.messages);
        assert!(online_text.contains("Their computer is connected too"));
        assert!(online_text.contains("openui:"));

        mac.close().await;
        timeout(WAIT, async {
            while linked.app.mac_of(user.id()).is_some() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the server drops the closed Mac link");
        run(&linked.app, &user, phone(), Answers::AtOnce, &writing).await;
        let offline = take(&requests);
        assert!(!has_tool(&offline, "mac_look"));
        assert!(!has_tool(&offline, "ask_secret"));
    }
}

/// `read_file` on a picture on the user's Mac.
mod pictures_on_disk {
    use crate::{
        app::{
            Draws, Message, ServerTools,
            testing::{WAIT, dial_mac, linked},
        },
        protocol::{
            DeviceKind,
            desktop::{Access, MacFile, Push, Reply, Request, read_frame, write_frame},
        },
        store::CreateRun,
    };
    use async_trait::async_trait;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flashmind::types::{
        CompletionRequest, CompletionStream, ContentPart, FinishReason, LlmProvider, Model,
        ModelCapabilities, Provider, StreamEvent,
    };
    use image::{ImageFormat, Rgb, RgbImage};
    use serde_json::json;
    use std::{
        io::Cursor,
        sync::{Arc, Mutex, PoisonError},
    };
    use tokio::time::timeout;
    use uuid::Uuid;

    /// A model that opens the picture, then a part on its right, then one outside it.
    struct Opens {
        sees: bool,
        requests: Arc<Mutex<Vec<CompletionRequest>>>,
    }

    #[async_trait]
    impl LlmProvider for Opens {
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
            let main = request.tools.iter().any(|tool| tool.name == "read_file");
            let mut requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);

            if main {
                requests.push(request);
            }

            let crop = match (main, requests.len()) {
                (true, 1) => Some(json!(null)),
                (true, 2) => Some(json!({"x": 2300, "y": 0, "width": 400, "height": 50})),
                (true, 3) => Some(json!({"x": 2400, "y": 0, "width": 10, "height": 10})),
                _ => None,
            };
            Box::pin(async_stream::stream! {
                let Some(crop) = crop else {
                    yield Ok(StreamEvent::ContentDelta("It is blue.".into()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                    return;
                };
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: Uuid::new_v4().to_string(),
                    name: "read_file".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: json!({"path": "~/shot.png", "device": "mac", "crop": crop})
                        .to_string(),
                });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            })
        }
    }

    /// 2400 by 1200 pixels, red with a blue right half.
    fn shot() -> Vec<u8> {
        let picture = RgbImage::from_fn(2400, 1200, |x, _| match x < 1200 {
            true => Rgb([255, 0, 0]),
            false => Rgb([0, 0, 255]),
        });
        let mut png = Cursor::new(Vec::new());
        picture
            .write_to(&mut png, ImageFormat::Png)
            .expect("the picture encodes");
        png.into_inner()
    }

    /// What the main turn asked the model, one request per step.
    async fn open(sees: bool) -> Vec<CompletionRequest> {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let model = Opens {
            sees,
            requests: requests.clone(),
        };
        let linked = linked(Arc::new(model), ServerTools::default()).await;
        let (user, _mac, connection) = dial_mac(&linked).await;
        let mut push = connection.open_uni().await.expect("a push stream opens");
        write_frame(&mut push, &Push::Access(Access::ALL))
            .await
            .expect("the access is pushed");
        push.finish().expect("the push stream finishes");
        let mac = tokio::spawn(async move {
            while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                while let Ok(Some(request)) = read_frame::<Request>(&mut recv).await {
                    let reply = match request {
                        Request::ReadFile { .. } => Reply::File(MacFile {
                            name: "shot.png".into(),
                            data: shot(),
                        }),
                        _ => Reply::Done {
                            detail: String::new(),
                        },
                    };

                    if write_frame(&mut send, &reply).await.is_err() {
                        break;
                    }
                }
            }
        });
        let message = Message {
            mentions: Vec::new(),
            session_id: Uuid::new_v4(),
            request_id: Uuid::new_v4(),
            message: "what colour is the right of shot.png?".into(),
            bot_id: None,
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
            draws: Draws::default(),
            handed: None,
            sight: None,
            resumed: false,
            untrusted: false,
            read_shared: false,
        };
        let CreateRun::Created(run) = linked.app.submit(&user, message).await.expect("submitted")
        else {
            panic!("the run was not created");
        };
        let live = linked.app.live(&run.id).expect("the run is live");
        timeout(WAIT, live.done.cancelled())
            .await
            .expect("the run finishes");
        mac.abort();

        std::mem::take(&mut *requests.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn pictures(request: &CompletionRequest) -> Vec<RgbImage> {
        request
            .messages
            .iter()
            .filter_map(|message| message.parts.as_ref())
            .flatten()
            .filter_map(|part| match part {
                ContentPart::Image { data, .. } => {
                    let jpeg = STANDARD.decode(data).expect("the picture is base64");
                    let picture = image::load_from_memory(&jpeg).expect("the picture decodes");
                    Some(picture.into_rgb8())
                }
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_model_sees_a_picture_file_and_a_part_of_it_at_full_size() {
        let requests = open(true).await;
        let [_, whole, part, outside] = &requests[..] else {
            panic!("expected four requests, got {}", requests.len());
        };

        let [shown] = &pictures(whole)[..] else {
            panic!("the whole picture is shown");
        };
        assert_eq!(shown.dimensions(), (2048, 1024));
        assert!(format!("{:?}", whole.messages).contains("The full picture is 2400x1200"));

        // The part reaches past the right edge, so it is cut there.
        let shown = pictures(part);
        let part = shown.last().expect("the part is shown");
        assert_eq!(part.dimensions(), (100, 50));
        let [red, _, blue] = part.get_pixel(50, 25).0;
        assert!(red < 60 && blue > 200, "the part is from the right half");

        let said = format!("{:?}", outside.messages);
        assert!(said.contains("the crop is outside the picture, which is 2400x1200 pixels"));
    }

    #[tokio::test]
    async fn a_model_without_vision_gets_no_picture() {
        let requests = open(false).await;
        assert_eq!(requests.len(), 4);

        for request in &requests {
            assert!(pictures(request).is_empty());
        }

        let said = format!("{:?}", requests[1].messages);
        assert!(said.contains("No model here can see pictures"));
        assert!(said.contains("It is kept as file"));
    }
}
