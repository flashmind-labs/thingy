use crate::{
    agent::live::SteerMessage,
    agent::models::ModelChoices,
    app::{App, Draws, Message, ServerTools},
    protocol::{DeviceKind, Mention, MentionKind, Steered},
    store::{Account, CreateRun, StoredBody, TestDb},
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, ContentPart, FinishReason, LlmProvider,
    Provider, Role, StreamEvent,
};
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
    /// What came with the messages of the last request, by their text.
    parts: Mutex<Vec<(String, Vec<ContentPart>)>>,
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
            *self.parts.lock().expect("the parts are available") = request
                .messages
                .iter()
                .filter_map(|message| Some((message.content.clone(), message.parts.clone()?)))
                .collect();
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
        mentions: Vec::new(),
        session_id,
        request_id: Uuid::new_v4(),
        message: ASKED.into(),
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
        parts: Mutex::default(),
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
    let live = app.live(&run.id).expect("the run is live");
    let _ = timeout(Duration::from_secs(30), started.acquire())
        .await
        .expect("the model starts");

    // Sent while the model works on its tool calls: it waits for them.
    let taken = live.steer(SteerMessage {
        text: STEERED.into(),
        mentions: vec![Mention {
            kind: MentionKind::App,
            id: "gmail".into(),
            name: "Gmail".into(),
        }],
        ..SteerMessage::default()
    });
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

    // What the user picked in it goes with it.
    let parts = provider
        .parts
        .lock()
        .expect("the parts are available")
        .clone();
    let picked = parts.iter().any(|(text, parts)| {
        text == STEERED
            && parts.iter().any(
                |part| matches!(part, ContentPart::Text { text } if text.contains("\"Gmail\"")),
            )
    });
    assert!(picked, "{parts:?}");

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
