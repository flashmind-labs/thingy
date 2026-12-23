mod linked {
    use crate::{
        account::user::User,
        app::{
            App, Draws, Message, ServerTools,
            testing::{Linked, WAIT, with_mac},
        },
        memory::watchers::testing::Scripted,
        protocol::{
            DeviceKind, RunEvent,
            desktop::{MouseButton, Request, Target},
        },
        store::{CreateRun, StoredBody},
    };
    use std::sync::Arc;
    use tokio::time::timeout;
    use uuid::Uuid;

    const PLANNER: &str = "You are Thingy in live mode";

    async fn linked(model: Scripted) -> Linked {
        crate::app::testing::linked(Arc::new(model), ServerTools::default()).await
    }

    fn spoken(session_id: Uuid, text: &str) -> Message {
        Message {
            session_id,
            request_id: Uuid::new_v4(),
            message: text.into(),
            bot_id: None,
            cron_id: None,
            scheduled: None,
            always_sent: false,
            forget_prior: false,
            woken: None,
            images: Vec::new(),
            files: Vec::new(),
            voice: None,
            spoken: true,
            screen: None,
            answer: None,
            model: None,
            thinking: None,
            origin: DeviceKind::Desktop {},
            platform: None,
            draws: Draws::default(),
            handed: None,
            resumed: false,
            untrusted: false,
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
