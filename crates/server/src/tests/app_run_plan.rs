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
fn notes_a_turn_the_user_just_stopped() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("open my mail"));
    assert_eq!(stopped_note(&conversation, Utc::now()), None);

    conversation.add(ConversationEntry::assistant(format!(
        "Opening Mail.\n\n{STOPPED}"
    )));
    let note = stopped_note(&conversation, Utc::now()).expect("just stopped");
    assert!(
        note.contains("stopped their last request, \"open my mail\""),
        "{note}"
    );
    assert!(!note.contains("  "), "{note}");
    // Long ago, it is only history.
    let later = Utc::now() + STOPPED_RECENT + chrono::TimeDelta::seconds(1);
    assert_eq!(stopped_note(&conversation, later), None);

    conversation.add(ConversationEntry::user("thanks"));
    conversation.add(ConversationEntry::assistant("You're welcome."));
    assert_eq!(stopped_note(&conversation, Utc::now()), None);
}

#[test]
fn joins_the_notes_there_are() {
    assert_eq!(join_notes([None, None]), None);
    assert_eq!(join_notes([Some("a".into()), None]), Some("a".into()));
    assert_eq!(
        join_notes([Some("a".into()), Some("b".into())]),
        Some("a\nb".into())
    );
}

/// A planner turn that pressed `keys` for `said`.
#[test]
fn a_routed_task_tells_the_assistant_to_use_the_apps_not_the_mac() {
    let apps = ["Fastmail".to_owned()];
    assert_eq!(task_note("open notes", "open notes", None, &apps), None);

    let note = task_note(
        "just use the mcp tools",
        "just use the mcp tools",
        Some("the user asked for the tools (\"mcp\")"),
        &apps,
    )
    .unwrap();
    assert!(note.contains("their tools (Fastmail), not by operating the Mac"));
    assert!(note.contains("Read the earlier turns"));
    assert!(!note.contains("handed this request on as"));

    // The planner's own words for the job carry what earlier lines added.
    let note = task_note(
        "move them there",
        "Move the ether.fi emails to the folder named ether.fi",
        None,
        &[],
    )
    .unwrap();
    assert_eq!(
        note,
        "Live mode handed this request on as: Move the ether.fi emails to the folder named ether.fi"
    );
}

fn pressed(conversation: &mut Conversation, said: &str, keys: &[&str], reply: &str) {
    conversation.add(ConversationEntry::user(said));
    let steps: Vec<Step> = keys
        .iter()
        .enumerate()
        .map(|(at, keys)| Step {
            id: format!("live_{at}"),
            tool: MacTool::Key,
            args: json!({ "keys": keys }),
            output: format!("Pressed {keys}."),
            success: true,
        })
        .collect();
    add_steps(conversation, &steps);
    conversation.add(ConversationEntry::assistant(reply));
}

#[test]
fn earlier_lines_say_which_keys_thingy_pressed() {
    let mut conversation = Conversation::new();
    pressed(
        &mut conversation,
        "Close GitHub.",
        &["cmd+w", "cmd+w"],
        "Closed the GitHub tab.",
    );

    assert_eq!(
        earlier(&conversation),
        vec![
            "User: Close GitHub.",
            "Thingy did: mac_key {\"keys\":\"cmd+w\"}; mac_key {\"keys\":\"cmd+w\"}",
            "Thingy: Closed the GitHub tab.",
        ]
    );
}

#[test]
fn knows_when_the_turn_before_closed_a_tab() {
    let mut conversation = Conversation::new();
    assert!(!closed_a_tab(&conversation));

    pressed(&mut conversation, "Close GitHub.", &["cmd+w"], "Closed it.");
    assert!(closed_a_tab(&conversation));

    pressed(&mut conversation, "New tab", &["cmd+t"], "Opened one.");
    assert!(!closed_a_tab(&conversation));
}

#[test]
fn a_finished_turn_shows_what_it_did_for_the_next_one() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("open Chrome"));
    add_steps(&mut conversation, &[step("live_1", MacTool::Open, true)]);
    conversation.add(ConversationEntry::assistant("Done."));

    let lines = earlier(&conversation);
    assert_eq!(lines[0], "User: open Chrome");
    assert_eq!(lines[1], "Thingy did: mac_open {\"element\":4}");
    assert_eq!(lines[2], "Thingy: Done.");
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

#[test]
fn earlier_lines_leave_out_call_markup() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::assistant(
        "Checking first…<｜DSML｜ calls> <｜DSML｜ invoke name=\"screenshot\" string=\"true\">the list</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>",
    ));
    conversation.add(ConversationEntry::assistant(
        "<｜DSML｜function_calls><｜DSML｜invoke name=\"look\"></｜DSML｜invoke></｜DSML｜function_calls>",
    ));

    assert_eq!(earlier(&conversation), vec!["Thingy: Checking first…"]);
}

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
