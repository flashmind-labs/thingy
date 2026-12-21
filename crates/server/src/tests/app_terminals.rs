//! Command sessions and secret cards through a real app: a secret typed for
//! a server session reaches its input, and no tool result, event or log of
//! the chat shows it.

use super::*;
use crate::{
    agent::live::LiveRun,
    app::{ServerTools, testing},
    protocol::SecretText,
    tools::{
        Devices, MacAccess, RunCommandTool, ServerAccess,
        sessions::{self, CommandSessionTool, Place},
        shell::Call,
    },
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    core::CancellationToken,
    types::{
        CompletionRequest, CompletionStream, LlmProvider, Provider,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use serde_json::{Value, json};
use thingy_terminal::MARK;

struct NoModel;

#[async_trait]
impl LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("these tests make no model calls")
    }
}

const RUN: &str = "run-1";

/// An app with a running turn `RUN` of chat `owner`, and where its sessions go.
async fn app() -> (testing::Linked, Arc<LiveRun>, Place) {
    let linked = testing::linked(Arc::new(NoModel), ServerTools::default()).await;
    let live = Arc::new(LiveRun::new(CancellationToken::new()));
    linked
        .app
        .runs
        .lock()
        .await
        .insert(RUN.to_owned(), live.clone());
    let place = Place {
        app: linked.app.clone(),
        owner: ChatKey {
            user: "user-1".to_owned(),
            chat: Uuid::from_u128(7),
        },
        server: true,
        mac: None,
    };
    (linked, live, place)
}

fn call(command: &str) -> Call {
    Call {
        command: command.to_owned(),
        cwd: Some("/tmp".into()),
        timeout_secs: 60,
        device: None,
        secrets: Vec::new(),
    }
}

/// The number of the session a start's report names.
fn number(started: &str) -> u32 {
    let at = started.find("server-").expect("a session") + "server-".len();
    started[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("a number")
}

async fn run(tool: &Arc<dyn Tool>, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call-1", args, None, &cancel))
        .await
        .expect("the tool runs")
}

/// Reads `session` through the chat's scrubbed tools until `done` holds.
async fn read_until(tool: &Arc<dyn Tool>, session: &str, done: impl Fn(&str) -> bool) -> String {
    let mut all = String::new();

    for _ in 0..10 {
        let result = run(
            tool,
            json!({"session": session, "action": "read", "wait_secs": 3}),
        )
        .await;
        all.push_str(&result.output());

        if done(&all) {
            break;
        }
    }

    all
}

/// Asks for a secret for `session` and answers the card with `secret`.
async fn enter(
    app: &Arc<App>,
    live: &LiveRun,
    owner: &ChatKey,
    session: CommandSession,
    secret: &str,
) -> SecretOutcome {
    let mut events = live.subscribe(0);
    let asking = {
        let (app, owner) = (app.clone(), owner.clone());
        tokio::spawn(async move {
            app.ask_secret(
                RUN,
                &owner,
                session,
                "Your password",
                Duration::from_secs(30),
            )
            .await
        })
    };

    let query_id = loop {
        let event = events.live.recv().await.expect("an event");
        if let RunEvent::DeviceQuery {
            query_id,
            query: DeviceQuery::Secret { ask },
        } = event.event
        {
            assert_eq!(ask.session, session);
            assert!(!ask.command.is_empty());
            break query_id;
        }
    };

    let answered = app
        .answer_secret(
            &owner.user,
            RUN,
            &query_id,
            SecretAnswer::Typed {
                secret: SecretText::new(secret),
            },
        )
        .await;
    assert_eq!(answered, Ok(true));

    asking
        .await
        .expect("the ask ends")
        .expect("the user answered")
}

#[tokio::test]
async fn an_interactive_command_reads_a_secret_and_says_its_length() {
    let (_linked, live, place) = app().await;
    let app = place.app.clone();
    let read: Arc<dyn Tool> = Arc::new(CommandSessionTool {
        place: place.clone(),
    });
    let read = sessions::scrub_tools(vec![read], &app, &place.owner, &Default::default()).remove(0);

    let started = place
        .start(
            SessionHost::Server,
            &call(r#"printf 'Password: '; read -r line; echo "length ${#line}"; cat"#),
        )
        .await
        .expect("the session starts");
    let session = CommandSession {
        host: SessionHost::Server,
        number: number(&started),
    };
    let secret = "pa55-w0rd-xyz";

    let outcome = enter(&app, &live, &place.owner, session, secret).await;
    assert_eq!(outcome, SecretOutcome::Entered { chars: 13 });

    let said = read_until(&read, &session.to_string(), |text| text.contains("length")).await;
    assert!(said.contains("length 13"), "{said:?}");
    assert!(!said.contains(secret), "{said:?}");

    // `cat` prints what it is given: a line typed after it, then the secret again.
    let echoed = enter(&app, &live, &place.owner, session, secret).await;
    assert_eq!(echoed, SecretOutcome::Entered { chars: 13 });
    let said = read_until(&read, &session.to_string(), |text| text.contains(MARK)).await;
    assert!(said.contains(MARK), "{said:?}");
    assert!(!said.contains(secret), "{said:?}");

    // Other commands of the chat cannot print it either, plain or in base64.
    let devices = Devices {
        server: ServerAccess::Runs,
        workspace: "/tmp".into(),
        mac_name: None,
        mac: MacAccess::NotConnected,
    };
    let command: Arc<dyn Tool> = Arc::new(RunCommandTool::new(
        Arc::new(devices),
        None,
        Some(place.clone()),
    ));
    let command =
        sessions::scrub_tools(vec![command], &app, &place.owner, &Default::default()).remove(0);
    let encoded = STANDARD.encode(secret);
    let printed = run(
        &command,
        json!({"command": format!("echo {secret}; printf %s '{secret}' | base64"), "cwd": "/tmp"}),
    )
    .await
    .output();
    assert!(!printed.contains(secret), "{printed:?}");
    assert!(!printed.contains(&encoded), "{printed:?}");
    assert_eq!(printed.matches(MARK).count(), 2, "{printed:?}");

    // Nothing the run streamed, which is what its turn is saved from, holds it.
    let streamed = format!("{:?}", live.since(0));
    assert!(!streamed.contains(secret), "{streamed}");
    assert!(!streamed.contains(&encoded), "{streamed}");

    // Stopping the session forgets the secret.
    assert!(app.terminals().server.stop(&place.owner, session.number));
    assert!(app.terminals().secrets(&place.owner).is_empty());
}

#[tokio::test]
async fn a_card_answers_only_its_own_user_and_run() {
    let (_linked, live, place) = app().await;
    let app = place.app.clone();
    let started = place
        .start(SessionHost::Server, &call("cat"))
        .await
        .expect("starts");
    let session = CommandSession {
        host: SessionHost::Server,
        number: number(&started),
    };
    let mut events = live.subscribe(0);
    let asking = {
        let (app, owner) = (app.clone(), place.owner.clone());
        tokio::spawn(async move {
            app.ask_secret(RUN, &owner, session, "Code", Duration::from_secs(30))
                .await
        })
    };
    let query_id = loop {
        if let RunEvent::DeviceQuery { query_id, .. } =
            events.live.recv().await.expect("an event").event
        {
            break query_id;
        }
    };
    let cancel = || SecretAnswer::Cancelled {};

    assert_eq!(
        app.answer_secret("someone-else", RUN, &query_id, cancel())
            .await,
        Ok(false)
    );
    assert_eq!(
        app.answer_secret("user-1", "other-run", &query_id, cancel())
            .await,
        Ok(false)
    );
    // A Mac's answer does not fit a server session; the card stays.
    assert!(
        app.answer_secret("user-1", RUN, &query_id, SecretAnswer::Sent { chars: 3 })
            .await
            .is_err()
    );
    assert_eq!(
        app.answer_secret("user-1", RUN, &query_id, cancel()).await,
        Ok(true)
    );
    assert_eq!(asking.await.expect("ends"), Ok(SecretOutcome::Cancelled));
    // Answered once, it is gone.
    assert_eq!(
        app.answer_secret("user-1", RUN, &query_id, cancel()).await,
        Ok(false)
    );
    app.terminals().server.stop_all(&place.owner);
}

#[tokio::test]
async fn a_card_for_a_session_that_is_not_running_is_refused() {
    let (_linked, _live, place) = app().await;
    let session = CommandSession {
        host: SessionHost::Server,
        number: 99,
    };

    let asked = place
        .app
        .ask_secret(RUN, &place.owner, session, "Code", Duration::from_secs(1))
        .await;
    assert!(asked.is_err());
}

#[tokio::test]
async fn asking_a_secret_sends_a_waiting_notification() {
    let (_linked, live, place) = app().await;
    let app = place.app.clone();
    let started = place
        .start(SessionHost::Server, &call("cat"))
        .await
        .expect("starts");
    let session = CommandSession {
        host: SessionHost::Server,
        number: number(&started),
    };
    let mut events = live.subscribe(0);
    let mut notices = app.notifications.subscribe();
    let asking = {
        let (app, owner) = (app.clone(), place.owner.clone());
        tokio::spawn(async move {
            app.ask_secret(
                RUN,
                &owner,
                session,
                "Your Telegram 2FA password",
                Duration::from_secs(30),
            )
            .await
        })
    };
    let query_id = loop {
        if let RunEvent::DeviceQuery { query_id, .. } =
            events.live.recv().await.expect("an event").event
        {
            break query_id;
        }
    };

    let sent = notices.try_recv().expect("a notification was sent");
    assert_eq!(sent.user, place.owner.user);
    assert_eq!(sent.to, Reach::Everyone);
    assert_eq!(sent.notice.title, "Secret needed");
    assert_eq!(sent.notice.body, "Your Telegram 2FA password\ncat");
    assert_eq!(sent.notice.session_id, place.owner.chat.to_string());
    assert!(sent.notice.waiting);
    assert!(sent.notice.approval.is_none());

    assert_eq!(
        app.answer_secret(
            &place.owner.user,
            RUN,
            &query_id,
            SecretAnswer::Cancelled {}
        )
        .await,
        Ok(true)
    );
    assert_eq!(asking.await.expect("ends"), Ok(SecretOutcome::Cancelled));
    app.terminals().server.stop_all(&place.owner);
}
