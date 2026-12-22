use super::{CompactionWatch, Pass, recovery_compacts};
use crate::{
    agent::{live::LiveRun, models::ModelChoices},
    app::{App, Draws, Message, ServerTools, run::steer},
    apps::shelf::Shelf,
    protocol::{DeviceKind, Steered},
    store::{Account, CreateRun, StoredBody, TestDb},
};
use async_trait::async_trait;
use flashmind::{
    core::{Agent, CancellationToken, Checkpoint, Conversation, ConversationEntry},
    types::{
        AgentEvent, AgentInput, AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason,
        LlmProvider, Provider, Role, StreamEvent, TokenUsage, ToolCall,
    },
};
use futures::StreamExt;
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Semaphore, time::timeout};
use uuid::Uuid;

const ASKED: &str = "What events can wake you?";
const STEERED: &str = "Only the mail ones, please.";

/// Its first answer waits for a permit, then lists the event topics; the
/// next ones answer. It keeps the roles and texts each request was sent.
struct Lister {
    started: Arc<Semaphore>,
    go: Arc<Semaphore>,
    requests: Mutex<Vec<Vec<(Role, String)>>>,
}

#[async_trait]
impl LlmProvider for Lister {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");
        let first = main && {
            let mut requests = self.requests.lock().expect("the requests are available");
            let sent = request
                .messages
                .iter()
                .map(|message| (message.role, message.content.clone()));
            requests.push(sent.collect());
            requests.len() == 1
        };
        let (started, go) = (self.started.clone(), self.go.clone());
        Box::pin(async_stream::stream! {
            if first {
                started.add_permits(1);
                let _permit = go.acquire().await;
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-1".into(),
                    name: "event_topics".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: json!({}).to_string() });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            } else {
                yield Ok(StreamEvent::ContentDelta(if main { "Mail wakes me." } else { "{}" }.into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

fn message(session_id: Uuid) -> Message {
    Message {
        session_id,
        request_id: Uuid::new_v4(),
        message: ASKED.into(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        forget_prior: false,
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
        resumed: false,
    }
}

#[tokio::test]
async fn a_message_sent_during_a_run_reaches_the_model_after_its_tool_calls() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let (started, go) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
    let provider = Arc::new(Lister {
        started: started.clone(),
        go: go.clone(),
        requests: Mutex::new(Vec::new()),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider.clone(),
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let CreateRun::Created(run) = app.submit(&user, message(chat)).await.expect("submitted") else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.expect("the run is live");
    let _ = timeout(Duration::from_secs(30), started.acquire())
        .await
        .expect("the model starts");

    // Sent while the model works on its tool calls: it waits for them.
    let taken = live.steer(STEERED.into());
    go.add_permits(1);
    let taken = timeout(Duration::from_secs(30), taken)
        .await
        .expect("the run takes the message")
        .expect("the run answers");
    assert_eq!(taken, Steered::Taken {});
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run finishes");

    // The model read it after the call's result, as the user's last word.
    let requests = provider
        .requests
        .lock()
        .expect("the requests are available")
        .clone();
    assert_eq!(requests.len(), 2, "one more model step: {requests:?}");
    let second = &requests[1];
    let steered = second
        .iter()
        .position(|(role, content)| *role == Role::User && content == STEERED)
        .expect("the second step reads the message");
    let result = second
        .iter()
        .position(|(role, _)| *role == Role::Tool)
        .expect("the second step reads the call's result");
    assert!(
        result < steered,
        "the message comes after the result: {second:?}"
    );
    assert_eq!(second.last().map(|(role, _)| *role), Some(Role::User));

    // The chat keeps it as the user's message, in order.
    let kept = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's");
    let users: Vec<usize> = kept
        .iter()
        .enumerate()
        .filter(|(_, message)| matches!(message.body, StoredBody::User { .. }))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(users.len(), 2, "the prompt and the message: {kept:?}");
    assert!(
        matches!(&kept[users[1]].body, StoredBody::User { content, .. } if content == STEERED),
        "{kept:?}"
    );
    let tool = kept
        .iter()
        .position(|message| matches!(message.body, StoredBody::Tool { .. }))
        .expect("the call is kept");
    let reply = kept
        .iter()
        .rposition(|message| matches!(&message.body, StoredBody::Assistant { content } if content == "Mail wakes me."))
        .expect("the reply is kept");
    assert!(
        users[0] < tool && tool < users[1] && users[1] < reply,
        "{kept:?}"
    );

    // Once the run ended, a message is the app's to send as a prompt.
    assert_eq!(
        live.steer("And calendar?".into()).await.expect("answered"),
        Steered::Ended {}
    );
}

/// A message sent as soon as the run starts, while it still prepares (or runs the
/// calls an approval allowed), waits for the model's first step instead of ending.
#[tokio::test]
async fn a_message_sent_before_the_first_model_step_is_taken() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let (started, go) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
    let provider = Arc::new(Lister {
        started: started.clone(),
        go: go.clone(),
        requests: Mutex::new(Vec::new()),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider.clone(),
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let CreateRun::Created(run) = app
        .submit(&user, message(Uuid::new_v4()))
        .await
        .expect("submitted")
    else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.expect("the run is live");

    let taken = live.steer(STEERED.into());
    let _ = timeout(Duration::from_secs(30), started.acquire())
        .await
        .expect("the model starts");
    go.add_permits(1);
    let taken = timeout(Duration::from_secs(30), taken)
        .await
        .expect("the run takes the message")
        .expect("the run answers");
    assert_eq!(taken, Steered::Taken {});
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run finishes");

    // The model read it with the prompt, on its first step.
    let requests = provider
        .requests
        .lock()
        .expect("the requests are available")
        .clone();
    assert!(
        requests[0]
            .iter()
            .any(|(role, content)| *role == Role::User && content == STEERED),
        "{requests:?}"
    );
}

#[tokio::test]
async fn a_run_that_takes_no_messages_answers_ended() {
    let live = crate::agent::live::LiveRun::new(Default::default());
    assert_eq!(
        live.steer("Hello".into()).await.expect("answered"),
        Steered::Ended {}
    );

    live.open_steering();
    let waiting = live.steer("First".into());
    let abandoned = live.steer("Gone".into());
    drop(abandoned);
    let late = live.steer("Second".into());
    let taken: Vec<String> = live
        .take_steers()
        .into_iter()
        .map(|steer| {
            let message = steer.message.clone();
            steer.taken();
            message
        })
        .collect();
    assert_eq!(
        taken,
        ["First", "Second"],
        "in order, without the one nobody waits for"
    );
    assert_eq!(waiting.await.expect("answered"), Steered::Taken {});
    assert_eq!(late.await.expect("answered"), Steered::Taken {});

    let left = live.steer("Third".into());
    assert!(live.has_steers());
    live.close_steering();
    assert_eq!(left.await.expect("answered"), Steered::Ended {});
    assert!(!live.has_steers());
}

/// Its first answer writes a line, then waits for a permit before it ends;
/// the next ones answer. It keeps the roles and texts each request was sent.
struct Writer {
    started: Arc<Semaphore>,
    go: Arc<Semaphore>,
    requests: Mutex<Vec<Vec<(Role, String)>>>,
}

#[async_trait]
impl LlmProvider for Writer {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");
        let first = main && {
            let mut requests = self.requests.lock().expect("the requests are available");
            let sent = request
                .messages
                .iter()
                .map(|message| (message.role, message.content.clone()));
            requests.push(sent.collect());
            requests.len() == 1
        };
        let (started, go) = (self.started.clone(), self.go.clone());
        Box::pin(async_stream::stream! {
            if first {
                yield Ok(StreamEvent::ContentDelta("Mail, calendar and GitHub.".into()));
                started.add_permits(1);
                let _permit = go.acquire().await;
            } else {
                yield Ok(StreamEvent::ContentDelta(if main { "Mail wakes me." } else { "{}" }.into()));
            }
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

#[tokio::test]
async fn a_message_sent_as_the_model_ends_keeps_the_turn_going() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let (started, go) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
    let provider = Arc::new(Writer {
        started: started.clone(),
        go: go.clone(),
        requests: Mutex::new(Vec::new()),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider.clone(),
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let CreateRun::Created(run) = app.submit(&user, message(chat)).await.expect("submitted") else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.expect("the run is live");
    let _ = timeout(Duration::from_secs(30), started.acquire())
        .await
        .expect("the model writes");

    // The model has no tool calls left: the message keeps the turn going.
    let taken = live.steer(STEERED.into());
    go.add_permits(1);
    let taken = timeout(Duration::from_secs(30), taken)
        .await
        .expect("the run takes the message")
        .expect("the run answers");
    assert_eq!(taken, Steered::Taken {});
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run finishes");

    let requests = provider
        .requests
        .lock()
        .expect("the requests are available")
        .clone();
    assert_eq!(
        requests.len(),
        2,
        "the model answers the message: {requests:?}"
    );
    let second = &requests[1];
    assert_eq!(
        second.last(),
        Some(&(Role::User, STEERED.to_owned())),
        "{second:?}"
    );
    assert!(
        second
            .iter()
            .any(|(role, content)| *role == Role::Assistant
                && content == "Mail, calendar and GitHub."),
        "the first answer comes before it: {second:?}"
    );

    let kept = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's");
    let said: Vec<&str> = kept
        .iter()
        .filter_map(|message| match &message.body {
            StoredBody::User { content, .. } | StoredBody::Assistant { content } => {
                Some(content.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        said,
        [
            ASKED,
            "Mail, calendar and GitHub.",
            STEERED,
            "Mail wakes me."
        ]
    );
}

/// Answers every request, the summary of a compaction too, with `Done.`,
/// saying the request took `prompt_tokens`.
struct Measured {
    prompt_tokens: u32,
}

#[async_trait]
impl LlmProvider for Measured {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        let prompt_tokens = self.prompt_tokens;
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta("Done.".into()));
            yield Ok(StreamEvent::Usage(TokenUsage {
                prompt_tokens,
                completion_tokens: 10,
                total_tokens: prompt_tokens + 10,
                ..TokenUsage::default()
            }));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// An agent on `Measured` that compacts past 1000 tokens, summarizing everything.
async fn sized_agent(prompt_tokens: u32) -> Agent {
    Agent::builder(Arc::new(Measured { prompt_tokens }))
        .llm(AgentLlmConfig::new(
            "openai:test".parse().expect("a model name"),
        ))
        .compact_at_tokens(Some(1000))
        .keep_recent_tokens(0)
        .build()
        .await
}

/// A chat with some history to summarize.
fn long_chat() -> Conversation {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Plan my week."));
    conversation.add(ConversationEntry::assistant("Monday is free."));
    conversation
}

/// What a turn on `agent` streams, `Compacting` as the text `compacting`.
async fn passes(agent: &mut Agent, conversation: &mut Conversation) -> Vec<String> {
    let live = LiveRun::new(CancellationToken::new());
    let input = AgentInput::User {
        content: "And Tuesday?".into(),
        context: None,
        parts: None,
    };
    let shelf = Shelf::default();
    let stream = steer::run(
        agent,
        conversation,
        CancellationToken::new(),
        input,
        &live,
        &shelf,
        chrono::Utc::now(),
    );
    tokio::pin!(stream);
    let mut seen = Vec::new();

    while let Some(pass) = timeout(Duration::from_secs(30), stream.next())
        .await
        .expect("the turn goes on")
    {
        seen.push(match pass {
            Pass::Compacting => "compacting".to_owned(),
            Pass::Agent(AgentEvent::Compacted(_)) => "compacted".to_owned(),
            Pass::Agent(AgentEvent::Done(_)) => "done".to_owned(),
            Pass::Agent(AgentEvent::TextDelta(text)) => text,
            Pass::Agent(_) | Pass::Steered(_) | Pass::Checkpoint(_) => continue,
        });
    }

    seen
}

#[tokio::test]
async fn a_reply_past_the_compaction_trigger_says_it_compacts_before_it_does() {
    let mut agent = sized_agent(5000).await;
    let mut conversation = long_chat();

    let seen = passes(&mut agent, &mut conversation).await;

    assert_eq!(seen, ["Done.", "compacting", "compacted", "done"]);
}

#[tokio::test]
async fn a_reply_under_the_trigger_does_not_compact() {
    let mut agent = sized_agent(500).await;
    let mut conversation = long_chat();

    let seen = passes(&mut agent, &mut conversation).await;

    assert_eq!(seen, ["Done.", "done"]);
}

#[tokio::test]
async fn a_tool_round_that_grows_the_context_past_the_trigger_compacts_next() {
    let agent = sized_agent(900).await;
    let mut conversation = long_chat();
    let mut watch = CompactionWatch::default();
    watch.event(&AgentEvent::Usage(TokenUsage {
        prompt_tokens: 900,
        completion_tokens: 10,
        ..TokenUsage::default()
    }));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "call-1".into(),
            name: "web_search".into(),
            arguments: json!({}),
        }],
        None,
    ));

    // A short result keeps it under the trigger.
    watch.tools(conversation.entries().len());
    conversation.add(ConversationEntry::tool("call-1", "Sunny."));
    assert!(!watch.due(Checkpoint::Tools, &agent, &conversation));

    // A long one passes it: the next step compacts.
    watch.tools(conversation.entries().len());
    conversation.add(ConversationEntry::tool("call-1", "x".repeat(3000)));
    assert!(watch.due(Checkpoint::Tools, &agent, &conversation));
}

#[test]
fn recovery_that_summarizes_says_so() {
    let summarizing =
        AgentEvent::Status("Context limit reached; summarizing conversation...".into());
    let retrying = AgentEvent::Status("Retrying in 2s (1/3).".into());

    assert!(recovery_compacts(&summarizing));
    assert!(!recovery_compacts(&retrying));
}

#[tokio::test]
async fn a_message_taken_back_before_the_run_takes_it_answers_ended() {
    let live = crate::agent::live::LiveRun::new(Default::default());
    assert!(!live.drop_steer("Hello"), "nothing waits in a closed run");

    live.open_steering();
    let first = live.steer("Same".into());
    let second = live.steer("Same".into());
    let other = live.steer("Other".into());
    assert!(live.drop_steer("Same"), "the oldest one is taken back");
    assert_eq!(first.await.expect("answered"), Steered::Ended {});
    assert!(!live.drop_steer("Missing"));

    let taken: Vec<String> = live
        .take_steers()
        .into_iter()
        .map(|steer| {
            let message = steer.message.clone();
            steer.taken();
            message
        })
        .collect();
    assert_eq!(taken, ["Same", "Other"]);
    assert_eq!(second.await.expect("answered"), Steered::Taken {});
    assert_eq!(other.await.expect("answered"), Steered::Taken {});

    assert!(!live.drop_steer("Same"), "one the run took stays taken");
    assert!(!live.has_steers());
}

#[tokio::test]
async fn a_message_taken_back_during_the_tool_calls_never_reaches_the_model() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let (started, go) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
    let provider = Arc::new(Lister {
        started: started.clone(),
        go: go.clone(),
        requests: Mutex::new(Vec::new()),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider.clone(),
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let CreateRun::Created(run) = app.submit(&user, message(chat)).await.expect("submitted") else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.expect("the run is live");
    let _ = timeout(Duration::from_secs(30), started.acquire())
        .await
        .expect("the model starts");

    let dropped = live.steer(STEERED.into());
    assert!(live.drop_steer(STEERED));
    assert_eq!(dropped.await.expect("answered"), Steered::Ended {});
    go.add_permits(1);
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run finishes");

    let requests = provider
        .requests
        .lock()
        .expect("the requests are available")
        .clone();
    assert!(
        requests
            .iter()
            .flatten()
            .all(|(_, content)| content != STEERED),
        "{requests:?}"
    );
    let kept = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's");
    assert!(
        !kept
            .iter()
            .any(|message| matches!(&message.body, StoredBody::User { content, .. } if content == STEERED)),
        "{kept:?}"
    );
}

#[tokio::test]
async fn cancelling_a_run_answers_waiting_steers_ended() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let (started, go) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
    let provider = Arc::new(Lister {
        started: started.clone(),
        go: go.clone(),
        requests: Mutex::new(Vec::new()),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let CreateRun::Created(run) = app.submit(&user, message(chat)).await.expect("submitted") else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.expect("the run is live");
    let _ = timeout(Duration::from_secs(30), started.acquire())
        .await
        .expect("the model starts");

    let waiting = live.steer(STEERED.into());
    app.cancel(&run.id).await;
    assert_eq!(
        timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the waiting steer settled")
            .expect("answered"),
        Steered::Ended {}
    );
    go.add_permits(1);
}
