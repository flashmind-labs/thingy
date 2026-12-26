use super::*;
use crate::{
    app::{
        ServerTools,
        testing::{Linked, dial_mac_as, linked},
    },
    protocol::desktop::{Access, Push, write_frame},
    routines::cron::{Start, run_job},
};
use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider, Role, StreamEvent,
};
use iroh::SecretKey;
use std::time::Duration;
use tokio::time::{sleep, timeout};

const LEFT: &str = "Mail read. Left: file statement 42 in the bank folder";
const WAIT: Duration = Duration::from_secs(30);

/// Waits for the Mac on a routine's run, unless the run finishes earlier work. Keeps the prompt
/// of each run.
#[derive(Default)]
struct Waiter {
    runs: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl LlmProvider for Waiter {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let offered = request.tools.iter().any(|tool| tool.name == WAIT_FOR_USER);
        let last = request.messages.last();
        let after_tool = last.is_some_and(|message| message.role == Role::Tool);
        let prompt = format!("{:?}", request.messages);
        let waits = offered && !after_tool && !prompt.contains(LEFT);

        if offered && !after_tool {
            crate::lock(&self.runs).push(prompt);
        }

        Box::pin(async_stream::stream! {
            if waits {
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-1".into(),
                    name: WAIT_FOR_USER.into(),
                });
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: json!({"until": "mac_connected", "left_to_do": LEFT}).to_string(),
                });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            } else {
                yield Ok(StreamEvent::ContentDelta("Done.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

struct Fixture {
    linked: Linked,
    user: Arc<User>,
    key: SecretKey,
    job: CronJob,
    runs: Arc<Mutex<Vec<String>>>,
}

impl Fixture {
    /// A routine whose run found no Mac and waits for it. With `once`, a reminder, which is
    /// deleted before it runs.
    async fn waiting(once: bool) -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let model = Waiter::default();
        let runs = model.runs.clone();
        let linked = linked(Arc::new(model), ServerTools::default()).await;
        let key = SecretKey::generate();
        let user = linked
            .app
            .sign_in(&key.public())
            .await
            .unwrap()
            .unwrap()
            .user;
        let id: Uuid = user
            .create_cron("Statements", "0 9 * * *", "File bank statements")
            .await
            .unwrap()
            .parse()
            .unwrap();
        let mut job = linked.app.store.cron_job(id, None).await.unwrap().unwrap();

        if once {
            job.once = true;
            assert!(user.delete_cron(&id.to_string()).await.unwrap());
        }

        let run = run_job(&linked.app, &user, &job, Start::Due).await.unwrap();
        assert!(run.is_some());
        let fixture = Self {
            linked,
            user,
            key,
            job,
            runs,
        };
        fixture.until("the run saves its wait", 1).await;
        fixture
    }

    async fn waits(&self) -> usize {
        self.user
            .routine_waits(WaitFor::MacConnected, self.job.id)
            .await
            .unwrap()
            .len()
    }

    async fn until(&self, what: &str, waits: usize) {
        timeout(WAIT, async {
            while self.waits().await != waits {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"));
    }

    async fn until_runs(&self, count: usize) {
        timeout(WAIT, async {
            while crate::lock(&self.runs).len() < count {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the run starts");
    }

    /// Links the Mac, which says it allows `commands`.
    async fn link(&self, commands: bool) -> (iroh::Endpoint, Connection) {
        let (_, endpoint, connection) = dial_mac_as(&self.linked, self.key.clone()).await;
        allow(&connection, commands).await;
        (endpoint, connection)
    }
}

async fn allow(connection: &Connection, commands: bool) {
    let mut push = connection.open_uni().await.unwrap();
    let access = Access {
        commands,
        ..Access::ALL
    };
    write_frame(&mut push, &Push::Access(access)).await.unwrap();
    push.finish().unwrap();
}

#[tokio::test]
async fn a_waiting_routine_finishes_by_itself_when_the_mac_links() {
    let fixture = Fixture::waiting(false).await;

    let _mac = fixture.link(true).await;
    fixture.until("the wait is taken", 0).await;
    fixture.until_runs(2).await;

    let runs = crate::lock(&fixture.runs).clone();
    assert!(runs[1].contains("File bank statements"), "{}", runs[1]);
    assert!(runs[1].contains(LEFT), "{}", runs[1]);
}

#[tokio::test]
async fn a_one_time_reminder_that_waits_finishes_too() {
    let fixture = Fixture::waiting(true).await;

    let _mac = fixture.link(true).await;
    fixture.until("the wait is taken", 0).await;
    fixture.until_runs(2).await;
}

#[tokio::test]
async fn a_mac_that_allows_no_commands_starts_nothing_until_it_does() {
    let fixture = Fixture::waiting(false).await;

    let (_endpoint, connection) = fixture.link(false).await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(fixture.waits().await, 1);
    assert_eq!(crate::lock(&fixture.runs).len(), 1);

    allow(&connection, true).await;
    fixture.until("the wait is taken", 0).await;
    fixture.until_runs(2).await;
}

#[tokio::test]
async fn a_mac_that_has_not_said_what_it_allows_starts_nothing() {
    let fixture = Fixture::waiting(false).await;
    let (_, _endpoint, connection) = dial_mac_as(&fixture.linked, fixture.key.clone()).await;

    // As when a run ends just after the Mac linked.
    resume_on_mac(&fixture.linked.app, &fixture.user).await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(fixture.waits().await, 1);
    assert_eq!(crate::lock(&fixture.runs).len(), 1);

    allow(&connection, true).await;
    fixture.until("the wait is taken", 0).await;
    fixture.until_runs(2).await;
}

#[tokio::test]
async fn a_routine_deleted_while_it_waits_is_dropped() {
    let fixture = Fixture::waiting(false).await;
    let id = fixture.job.id.to_string();
    assert!(fixture.user.delete_cron(&id).await.unwrap());

    let _mac = fixture.link(true).await;
    fixture.until("the wait is dropped", 0).await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(crate::lock(&fixture.runs).len(), 1);
}

#[test]
fn a_routine_being_resumed_is_not_taken_twice() {
    let resuming = Resuming::default();
    let routine = Uuid::new_v4();
    let first = resuming.take(routine);

    assert!(first.is_some());
    assert!(resuming.take(routine).is_none());
    assert!(resuming.take(routine).is_none(), "a refusal frees nothing");

    drop(first);
    assert!(resuming.take(routine).is_some());
}

#[tokio::test]
async fn several_waits_of_a_routine_finish_in_one_run() {
    let fixture = Fixture::waiting(false).await;
    let mut second = fixture
        .user
        .routine_waits(WaitFor::MacConnected, fixture.job.id)
        .await
        .unwrap()
        .remove(0);
    second.id = Uuid::new_v4();
    second.left_to_do = "Left: file statement 43".to_owned();
    fixture
        .user
        .add_routine_wait(WaitFor::MacConnected, &second)
        .await
        .unwrap();

    let _mac = fixture.link(true).await;
    fixture.until("both waits are taken", 0).await;
    fixture.until_runs(2).await;
    sleep(Duration::from_millis(500)).await;

    let runs = crate::lock(&fixture.runs).clone();
    assert_eq!(runs.len(), 2);
    assert!(runs[1].contains(LEFT), "{}", runs[1]);
    assert!(runs[1].contains("file statement 43"), "{}", runs[1]);
}
