use super::*;
use crate::{
    agent::models::ModelChoices,
    app::{Draws, Message, ServerTools},
    protocol::DeviceKind,
    routines::events::{AppEvent, DedupeKey, EventKind, Source, update_chat},
    store::{StoredMessage, TestDb},
};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Role,
    StreamEvent,
};
use tokio::{
    sync::Semaphore,
    time::{sleep, timeout},
};

fn inform(urgency: Urgency) -> Triage {
    Triage::Inform {
        summary: "Ana asked for a review.".to_owned(),
        why: "A person is waiting.".to_owned(),
        urgency,
        refs: vec![1],
    }
}

#[test]
fn only_an_inform_now_with_a_wake_left_wakes() {
    assert_eq!(route(&inform(Urgency::Now), true), Route::Wake);
    assert_eq!(route(&inform(Urgency::Now), false), Route::Defer);
    assert_eq!(route(&inform(Urgency::Later), true), Route::Defer);
    let ignore = Triage::Ignore {
        reason: "Spam.".to_owned(),
    };
    assert_eq!(route(&ignore, true), Route::Drop);
}

/// Tells the user about an event marked "urgent" and answers "Done." to all else. A typed
/// "hold on" waits for a permit first.
struct Teller {
    go: Arc<Semaphore>,
}

impl LlmProvider for Teller {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let last = request.messages.last();
        let asked = request
            .messages
            .iter()
            .rfind(|message| message.role == Role::User)
            .map(|message| message.content.clone())
            .unwrap_or_default();
        let after_tool = last.is_some_and(|message| message.role == Role::Tool);
        let main = request.tools.iter().any(|tool| tool.name == "notify_user");
        let tells = main && !after_tool && asked.contains("urgent");
        let holds = asked == "hold on" && !request.tools.is_empty();
        let go = self.go.clone();
        Box::pin(async_stream::stream! {
            if holds {
                go.acquire().await.unwrap().forget();
            }

            if tells {
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-1".into(),
                    name: "notify_user".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: "{}".into() });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            } else {
                yield Ok(StreamEvent::ContentDelta("Done.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

struct Fixture {
    app: Arc<App>,
    alice: Arc<User>,
    go: Arc<Semaphore>,
    _db: TestDb,
}

impl Fixture {
    async fn new() -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let go = Arc::new(Semaphore::new(0));
        let brain = Arc::new(Teller { go: go.clone() });
        let model = "openai:test".parse().unwrap();
        let models = ModelChoices::resolve(brain.as_ref(), model, Vec::new()).await;
        let app = App::new(
            store,
            brain,
            AgentLlmConfig::new("openai:test".parse().unwrap()),
            ServerTools::default(),
            models,
        );
        let alice = app
            .sign_in(&iroh::SecretKey::generate().public())
            .await
            .unwrap()
            .unwrap()
            .user;
        Self {
            app,
            alice,
            go,
            _db: db,
        }
    }

    /// Passes new mail `id` in `thread` on to the agent, as the triage agent does.
    async fn mail(&self, id: &str, thread: &str, summary: &str) {
        self.triaged(id, thread, summary, Urgency::Now).await;
    }

    async fn triaged(&self, id: &str, thread: &str, summary: &str, urgency: Urgency) {
        let event = AppEvent {
            app: EventApp::Gmail,
            kind: EventKind::NewMail,
            key: DedupeKey::new(&["gmail", id]),
            summary: format!("From Ana: {id}"),
            detail: None,
            ids: json!({"message_id": id, "thread_id": thread}),
            raw: Value::Null,
            source: Source::Trigger,
            occurred: Utc::now(),
        };
        let id = self.alice.store_event(&event).await.unwrap().unwrap();
        self.alice
            .move_events(&[id], EventState::Pending, EventState::Triaging, None)
            .await
            .unwrap();
        let rows = self
            .alice
            .events_in(EventState::Triaging, Duration::ZERO, 10)
            .await
            .unwrap();
        let decided = Triage::Inform {
            summary: summary.to_owned(),
            why: "A person is waiting.".to_owned(),
            urgency,
            refs: vec![id],
        };
        settle(
            &self.app,
            &self.alice,
            &rows,
            Ok(decided),
            &Settings::default(),
        )
        .await
        .unwrap();
    }

    async fn say(&self, chat: Uuid, text: &str) {
        let message = Message {
            session_id: chat,
            request_id: Uuid::new_v4(),
            message: text.to_owned(),
            bot_id: None,
            cron_id: None,
            scheduled: None,
            always_sent: false,
            forget_prior: false,
            woken: None,
            images: Vec::new(),
            files: Vec::new(),
            answer: None,
            model: None,
            thinking: None,
            origin: DeviceKind::Phone {},
            platform: None,
            draws: Draws::default(),
            handed: None,
            resumed: false,
            untrusted: false,
            voice: None,
            spoken: false,
            screen: None,
        };
        let made = self.app.submit(&self.alice, message).await.unwrap();
        assert!(matches!(made, CreateRun::Created(_)));
    }

    /// Waits until no run is left, its chat kept or deleted.
    async fn idle(&self) {
        self.until("the runs end", async || self.app.is_idle().await)
            .await;
    }

    async fn until(&self, what: &str, mut done: impl AsyncFnMut() -> bool) {
        timeout(Duration::from_secs(10), async {
            while !done().await {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{what}"));
    }

    /// Every chat, alerts too.
    async fn all(&self) -> Vec<crate::protocol::Session> {
        self.alice.sessions().await.unwrap()
    }

    /// The one chat there is.
    async fn only(&self) -> Uuid {
        let all = self.all().await;
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].id.parse().unwrap()
    }

    async fn messages(&self, chat: Uuid) -> Vec<StoredMessage> {
        self.alice.session_messages(chat).await.unwrap().unwrap()
    }
}

#[tokio::test]
async fn new_mail_in_a_thread_wakes_the_chat_that_covers_it() {
    let f = Fixture::new().await;
    f.mail("m1", "t1", "urgent: Ana asks for a date").await;
    f.idle().await;
    let chat = f.only().await;
    let title = f.all().await[0].title.clone();
    assert_eq!(f.alice.alerts().await.unwrap().len(), 1);

    // Not answered yet, the chat is still an alert, and new again.
    f.alice.read_alerts(&[chat]).await.unwrap();
    f.mail("m2", "t1", "urgent: Ana asks again").await;
    f.idle().await;
    assert_eq!(f.only().await, chat);
    let alerts = f.alice.alerts().await.unwrap();
    assert_eq!(alerts.len(), 1);
    assert!(!alerts[0].read);

    f.mail("m2b", "t1", "Ana sent a smiley").await;
    f.idle().await;
    assert_eq!(f.alice.alerts().await.unwrap(), alerts);

    // Once the user replied it is a chat, and stays one, out of the archive.
    f.say(chat, "keep me updated").await;
    f.idle().await;
    f.alice.archive_session(chat, true).await.unwrap();
    let before = f.messages(chat).await.len();
    f.mail("m3", "t1", "urgent: Ana gave up").await;
    f.idle().await;
    assert_eq!(f.only().await, chat);
    assert!(f.alice.alerts().await.unwrap().is_empty());
    assert!(f.messages(chat).await.len() > before);
    let listed = &f.alice.chats().await.unwrap()[0];
    assert!(listed.unread && !listed.archived);
    assert_eq!(listed.title, title);

    // Another thread gets its own.
    f.mail("m4", "t2", "urgent: Bob writes").await;
    f.idle().await;
    assert_eq!(f.all().await.len(), 2);
}

#[tokio::test]
async fn a_wake_that_tells_nothing_leaves_the_chat_as_it_was() {
    let f = Fixture::new().await;
    f.mail("m1", "t1", "urgent: Ana asks for a date").await;
    f.idle().await;
    let chat = f.only().await;
    f.say(chat, "keep me updated").await;
    f.idle().await;
    f.alice.read_session(chat).await.unwrap();
    let context = async || {
        let context = f.alice.context(chat).await.unwrap().unwrap();
        serde_json::to_string(&context.conversation).unwrap()
    };
    let before = (
        format!("{:?}", f.all().await),
        format!("{:?}", f.messages(chat).await),
        context().await,
    );

    f.mail("m2", "t1", "Ana sent a smiley").await;
    f.idle().await;
    let after = (
        format!("{:?}", f.all().await),
        format!("{:?}", f.messages(chat).await),
        context().await,
    );
    assert_eq!(before, after);

    // A chat made for the event still goes with it.
    f.mail("m3", "t2", "Bob sent a smiley").await;
    f.idle().await;
    f.until("the new chat is deleted", async || f.all().await.len() == 1)
        .await;
}

#[tokio::test]
async fn new_mail_waits_for_a_busy_chat() {
    let f = Fixture::new().await;
    f.mail("m1", "t1", "urgent: Ana asks for a date").await;
    f.idle().await;
    let chat = f.only().await;
    f.say(chat, "hold on").await;
    f.mail("m2", "t1", "urgent: Ana asks again").await;
    let since = Utc::now() - FOLD_WITHIN;
    let waiting = async || f.alice.undelivered_informs(since, 10).await.unwrap().len();
    assert_eq!(waiting().await, 1);

    f.go.add_permits(1);
    f.until("the mail is delivered", async || waiting().await == 0)
        .await;
    f.idle().await;
    assert_eq!(f.only().await, chat);
}

#[tokio::test]
async fn a_chat_opened_from_updates_covers_its_thread_until_deleted() {
    let f = Fixture::new().await;
    f.triaged("m1", "t1", "Ana wrote", Urgency::Later).await;
    let since = Utc::now() - FOLD_WITHIN;
    let update = f.alice.waiting_updates(since, 10).await.unwrap()[0].id;
    let chat = update_chat::open(&f.alice, update).await.unwrap().unwrap();
    f.mail("m2", "t1", "urgent: Ana asks again").await;
    f.idle().await;
    assert_eq!(f.only().await, chat);
    assert!(f.alice.alerts().await.unwrap().is_empty());

    f.alice.delete_session(chat).await.unwrap();
    f.mail("m3", "t1", "urgent: Ana asks once more").await;
    f.idle().await;
    assert_ne!(f.only().await, chat);
}
