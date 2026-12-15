use super::*;
use crate::tools::mac::MacTool;
use serde_json::json;

fn step(id: &str, tool: MacTool, success: bool) -> Step {
    Step {
        id: id.into(),
        tool,
        args: json!({ "element": 4 }),
        output: if success {
            "pressed Save"
        } else {
            "greyed out"
        }
        .into(),
        success,
    }
}

#[test]
fn saves_steps_as_the_mac_tools_calls() {
    let mut conversation = Conversation::new();
    let failed = add_steps(
        &mut conversation,
        &[
            step("live_1", MacTool::Click, true),
            step("live_2", MacTool::Key, false),
        ],
    );

    assert_eq!(failed, HashSet::from(["live_2".to_owned()]));
    let entries = conversation.entries();
    assert_eq!(entries.len(), 3);
    assert!(entries[0].is_assistant());
    assert!(entries[1].is_tool() && entries[1].content() == "pressed Save");
    assert!(add_steps(&mut Conversation::new(), &[]).is_empty());
}

#[test]
fn tells_the_assistant_what_was_already_done() {
    assert_eq!(handed_note(&[]), None);
    let note = handed_note(&[step("live_1", MacTool::Click, true)]).unwrap();
    assert!(note.contains("mac_click {\"element\":4} (done)"), "{note}");
}

#[test]
fn reads_the_last_chat_lines_oldest_first() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("open notes"));
    conversation.add(ConversationEntry::assistant("Opened   Notes."));
    conversation.add(ConversationEntry::tool("call", "ignored"));
    conversation.add(ConversationEntry::user("x".repeat(400)));

    let lines = earlier(&conversation);
    assert_eq!(lines[0], "User: open notes");
    assert_eq!(lines[1], "Thingy: Opened Notes.");
    assert!(lines[2].ends_with("...") && lines[2].len() < 320);
}

mod linked {
    use crate::{
        account::user::User,
        agent::models::ModelChoices,
        api::peer,
        app::{App, Draws, Message, ServerTools},
        memory::watchers::testing::Scripted,
        protocol::{
            DeviceKind, RunEvent,
            desktop::{
                DESKTOP_ALPN, MouseButton, Reply, Request, Target, Tree, read_frame, write_frame,
            },
        },
        store::{CreateRun, StoredBody, TestDb},
    };
    use flashmind::types::AgentLlmConfig;
    use iroh::{SecretKey, endpoint::Connection, protocol::Router};
    use std::{sync::Arc, time::Duration};
    use tokio::time::timeout;
    use uuid::Uuid;

    const WAIT: Duration = Duration::from_secs(30);
    const PLANNER: &str = "You are Thingy in live mode";

    struct Linked {
        _db: TestDb,
        app: Arc<App>,
        router: Router,
    }

    async fn linked(model: Scripted) -> Linked {
        let db = TestDb::new().await.expect("a test database");
        let store = db.store().await.expect("a store");
        let app = App::new(
            store,
            Arc::new(model),
            AgentLlmConfig::new("openai:test".parse().expect("a model name")),
            ServerTools::default(),
            ModelChoices::only("openai:test".parse().expect("a model name")),
        );
        let endpoint = peer::bind_local(SecretKey::generate(), 0)
            .await
            .expect("the server's endpoint binds");
        let router = peer::serve(endpoint, axum::Router::new(), app.clone());
        Linked {
            _db: db,
            app,
            router,
        }
    }

    /// Signs in with a new key and links a Mac with it that answers every
    /// request, returning the user and the requests of each session.
    async fn with_mac(
        linked: &Linked,
    ) -> (
        Arc<User>,
        iroh::Endpoint,
        tokio::task::JoinHandle<Vec<Request>>,
    ) {
        let key = SecretKey::generate();
        let user = linked
            .app
            .sign_in(&key.public())
            .await
            .expect("signing in")
            .expect("a new key is never revoked")
            .user;
        let endpoint = peer::bind_local(key, 0).await.expect("the Mac binds");
        let connection = endpoint
            .connect(linked.router.endpoint().addr(), DESKTOP_ALPN)
            .await
            .expect("the Mac dials");
        timeout(WAIT, async {
            while linked.app.desktop_of(user.id()).is_none() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the Mac links");
        (user, endpoint, tokio::spawn(serve(connection)))
    }

    async fn serve(connection: Connection) -> Vec<Request> {
        let mut seen = Vec::new();

        while let Ok((mut send, mut recv)) = connection.accept_bi().await {
            while let Ok(Some(request)) = read_frame::<Request>(&mut recv).await {
                let reply = match &request {
                    Request::Tree { .. } => Reply::Tree(Tree {
                        app: "Notes".into(),
                        window: None,
                        text: "[1] button \"New Note\"\n[2] text field \"Body\"".into(),
                        elements: 2,
                        truncated: false,
                    }),
                    _ => Reply::Done {
                        detail: "pressed it".into(),
                    },
                };
                let ends = matches!(request, Request::End {});
                seen.push(request);

                if write_frame(&mut send, &reply).await.is_err() || ends {
                    let _ = send.finish();
                    break;
                }
            }
        }

        seen
    }

    fn spoken(session_id: Uuid, text: &str) -> Message {
        Message {
            session_id,
            request_id: Uuid::new_v4(),
            message: text.into(),
            cron_id: None,
            scheduled: None,
            always_sent: false,
            woken: None,
            images: Vec::new(),
            files: Vec::new(),
            voice: None,
            spoken: true,
            answer: None,
            model: None,
            thinking: None,
            origin: DeviceKind::Desktop {},
            platform: None,
            draws: Draws::default(),
            handed: None,
        }
    }

    async fn finish(app: &Arc<App>, user: &Arc<User>, message: Message) -> Vec<RunEvent> {
        let CreateRun::Created(run) = app.submit(user, message).await.expect("submitted") else {
            panic!("the run was not created");
        };
        let live = app.live(&run.id).await.expect("the run is live");
        timeout(WAIT, live.done.cancelled())
            .await
            .expect("the run finishes");
        live.subscribe(0)
            .backlog
            .into_iter()
            .map(|event| event.event)
            .collect()
    }

    #[tokio::test]
    async fn a_spoken_request_drives_the_mac_line_by_line_and_is_saved() {
        let model =
            Scripted::default().answer(PLANNER, "say \"New note\"\nclick \"new note\"\ndone\n");
        let linked = linked(model).await;
        let (user, _mac, sessions) = with_mac(&linked).await;
        let chat = Uuid::new_v4();
        let events = finish(&linked.app, &user, spoken(chat, "make a new note")).await;

        let text: String = events
            .iter()
            .filter_map(|event| match event {
                RunEvent::TextDelta { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "New note");
        assert!(events.iter().any(|event| matches!(event,
            RunEvent::ToolStarted { name, description, .. }
                if name == "mac_click" && description == "On the Mac: click \"New Note\"")));
        assert!(events.iter().any(|event| matches!(event,
            RunEvent::RunFinished { status, .. } if status == "completed")));

        let saved = user
            .session_messages(chat)
            .await
            .expect("messages read")
            .expect("the chat is the user's");
        assert!(saved.iter().any(|message| matches!(&message.body,
            StoredBody::Tool { name, success: true, .. } if name == "mac_click")));
        assert!(saved.iter().any(|message| matches!(&message.body,
            StoredBody::Assistant { content } if content == "New note")));

        drop(linked);
        let seen = sessions.await.expect("the Mac served");
        assert!(matches!(seen.first(), Some(Request::Begin { .. })));
        assert!(seen.contains(&Request::Click {
            target: Target::Element { index: 1 },
            button: MouseButton::Left,
            count: 1,
        }));
    }

    #[tokio::test]
    async fn a_request_for_the_assistant_goes_to_the_full_turn() {
        let model = Scripted::default()
            .answer(PLANNER, "task \"read my mail\"\n")
            .answer("", "You have no new mail.");
        let linked = linked(model).await;
        let (user, _mac, _sessions) = with_mac(&linked).await;
        let chat = Uuid::new_v4();
        let events = finish(&linked.app, &user, spoken(chat, "read my mail")).await;

        let text: String = events
            .iter()
            .filter_map(|event| match event {
                RunEvent::TextDelta { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("You have no new mail."), "{text:?}");
        assert!(!events.iter().any(
            |event| matches!(event, RunEvent::ToolStarted { name, .. } if name == "mac_click")
        ));
    }
}
