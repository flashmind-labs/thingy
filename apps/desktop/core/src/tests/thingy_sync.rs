use super::*;
use thingy_proto::{GroupMember, TurnInfo, TurnThought};

fn message(id: i64, body: MessageBody) -> ChatMessage {
    ChatMessage {
        id,
        turn_id: None,
        timestamp: id * 1000,
        body,
    }
}

fn user(id: i64, content: &str) -> ChatMessage {
    in_turn(
        id,
        message(
            id,
            MessageBody::User {
                content: content.into(),
                images: Vec::new(),
                turn: TurnInfo {
                    model: String::new(),
                    auto: None,
                    reasoning: String::new(),
                    memory_score: None,
                    thoughts: Vec::new(),
                },
            },
        ),
    )
}

/// `message` as a step of the turn `turn` opened.
fn in_turn(turn: i64, message: ChatMessage) -> ChatMessage {
    ChatMessage {
        turn_id: Some(turn),
        ..message
    }
}

fn tool(id: i64, name: &str, output: &str) -> ChatMessage {
    message(
        id,
        MessageBody::Tool {
            call_id: format!("c{id}"),
            name: name.into(),
            output: output.into(),
            success: true,
        },
    )
}

fn reply(id: i64, content: &str) -> ChatMessage {
    message(
        id,
        MessageBody::Assistant {
            content: content.into(),
        },
    )
}

/// What each step of an assistant turn is, in order, with its words.
fn steps_of(turn: &Turn) -> Vec<String> {
    let Turn::Assistant { steps, .. } = turn else {
        panic!("not an assistant turn: {turn:?}");
    };
    steps
        .iter()
        .map(|step| match step {
            ReplyStep::Thinking { text } => format!("thinking {text}"),
            ReplyStep::Text { html, .. } => format!("text {html}").trim().to_owned(),
            ReplyStep::Tool(tool) => format!("tool {}", tool.name),
        })
        .collect()
}

fn info(id: Uuid, kind: ChatKind, title: &str) -> ChatInfo {
    ChatInfo {
        id,
        kind,
        title: title.into(),
        pinned: false,
        members: Vec::new(),
        apps_shared: true,
        bot_id: None,
        archived: false,
        unread: false,
    }
}

fn page(last: i64, updates: Vec<Update>) -> UpdatePage {
    UpdatePage {
        updates,
        last,
        more: false,
        reset: false,
    }
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("thingy-sync-{name}-{}", Uuid::new_v4()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_turns_steps_keep_their_order_with_its_replies() {
    let messages = [
        user(1, "Where is lunch?"),
        in_turn(1, tool(2, "open_maps", "{}")),
        in_turn(1, reply(3, "Here it is.")),
        in_turn(
            1,
            tool(4, history::SUGGEST_REPLIES, r#"{"replies":["Thanks"]}"#),
        ),
        user(5, "Remind me"),
        in_turn(5, tool(6, "cron_create", "failed")),
    ];
    let turns = turns(&messages);
    let [
        Turn::User { .. },
        first @ Turn::Assistant { replies, .. },
        Turn::User { .. },
        last,
    ] = turns.as_slice()
    else {
        panic!("unexpected turns: {turns:?}");
    };
    assert_eq!(
        steps_of(first),
        ["tool open_maps", "text <p>Here it is.</p>"]
    );
    assert_eq!(replies, &["Thanks"]);
    assert_eq!(steps_of(last), ["tool cron_create"]);
}

#[test]
fn thinking_sits_where_the_turn_placed_it() {
    let thought = |before: i64, text: &str| TurnThought {
        before,
        text: text.into(),
    };
    let mut opener = user(1, "Tidy my inbox");
    let MessageBody::User { turn, .. } = &mut opener.body else {
        unreachable!();
    };
    turn.reasoning = "First look.\n\nCheck again.\n\nWrap up.".into();
    turn.thoughts = vec![
        thought(2, "First look."),
        thought(4, "Check again."),
        thought(0, "Wrap up."),
    ];
    let messages = [
        opener,
        in_turn(1, reply(2, "Progress so far.")),
        in_turn(1, tool(3, "search_mail", "{}")),
        in_turn(1, reply(4, "Second pass done.")),
    ];
    let turns = turns(&messages);
    let [Turn::User { .. }, reply] = turns.as_slice() else {
        panic!("unexpected turns: {turns:?}");
    };
    assert_eq!(
        steps_of(reply),
        [
            "thinking First look.",
            "text <p>Progress so far.</p>",
            "tool search_mail",
            "thinking Check again.",
            "text <p>Second pass done.</p>",
            "thinking Wrap up.",
        ]
    );
}

#[test]
fn an_alert_is_left_out_of_the_lists_until_it_is_a_chat() {
    let dir = dir("alerts");
    let (alert, chat) = (Uuid::new_v4(), Uuid::new_v4());
    let chats = Chats::load(dir);
    let mut updates = Vec::new();
    for (at, (id, title, text)) in [
        (alert, "Arrived in Girona", "The hotel opens at 15:00."),
        (chat, "Lunch", "The hotel lunch is at 13:00."),
    ]
    .into_iter()
    .enumerate()
    {
        updates.push(Update::Chat {
            update_id: 1 + 2 * at as i64,
            chat: info(id, ChatKind::Session {}, title),
        });
        updates.push(Update::Message {
            update_id: 2 + 2 * at as i64,
            chat_id: id,
            message: reply(10 + at as i64, text),
        });
    }
    chats.apply(page(4, updates));
    assert_eq!(chats.sessions().unwrap().len(), 2);

    assert!(chats.hide_alerts(HashSet::from([alert])));
    let titles: Vec<String> = chats
        .sessions()
        .unwrap()
        .into_iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(titles, ["Lunch"]);
    assert_eq!(chats.search("hotel").unwrap().len(), 1);
    // The same set again changes nothing.
    assert!(!chats.hide_alerts(HashSet::from([alert])));

    // A reply makes it a chat: the server stops listing it.
    assert!(chats.hide_alerts(HashSet::new()));
    assert_eq!(chats.sessions().unwrap().len(), 2);
    assert_eq!(chats.search("hotel").unwrap().len(), 2);
    chats.clear();
}

#[test]
fn the_copy_follows_the_log_and_survives_a_restart() {
    let dir = dir("follow");
    let (session, group) = (Uuid::new_v4(), Uuid::new_v4());
    let chats = Chats::load(dir.clone());
    assert!(chats.sessions().is_none());

    let changed = chats.apply(page(
        5,
        vec![
            Update::Chat {
                update_id: 1,
                chat: info(session, ChatKind::Session {}, "Lunch"),
            },
            Update::Message {
                update_id: 2,
                chat_id: session,
                message: user(10, "hi"),
            },
            Update::Message {
                update_id: 3,
                chat_id: session,
                message: reply(11, "hello"),
            },
            Update::Chat {
                update_id: 4,
                chat: ChatInfo {
                    members: vec![GroupMember {
                        name: "Ali".into(),
                        you: true,
                        creator: true,
                        joined_at: 0,
                    }],
                    ..info(group, ChatKind::Group {}, "Trip")
                },
            },
            Update::Message {
                update_id: 5,
                chat_id: group,
                message: message(
                    12,
                    MessageBody::Thingy {
                        content: "**hey**".into(),
                    },
                ),
            },
        ],
    ));
    assert_eq!(changed.sessions, HashSet::from([session]));
    // A group chat from a server that still has them stays out of the lists.
    let sessions = chats.sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].title, "Lunch");
    assert_eq!(sessions[0].updated_at, 11_000);
    assert_eq!(chats.session(session).unwrap().len(), 2);
    assert!(chats.session(group).is_none());

    chats.apply(page(
        7,
        vec![
            Update::Deleted {
                update_id: 6,
                chat_id: session,
                message_id: 11,
            },
            Update::ChatDeleted {
                update_id: 7,
                chat_id: group,
            },
        ],
    ));
    let reopened = Chats::load(dir.clone());
    assert_eq!(reopened.last(), 7);
    assert_eq!(reopened.session(session).unwrap().len(), 1);
    assert!(!chat_file(&dir, group).exists());

    let changed = reopened.apply(UpdatePage {
        reset: true,
        ..page(1, Vec::new())
    });
    assert_eq!(changed.sessions, HashSet::from([session]));
    assert!(reopened.sessions().unwrap().is_empty());
    reopened.clear();
    assert!(!dir.exists());
}

#[test]
fn search_finds_the_latest_message_that_holds_the_words() {
    let dir = dir("search");
    let (lunch, trip) = (Uuid::new_v4(), Uuid::new_v4());
    let chats = Chats::load(dir.clone());
    assert!(chats.search("lunch").is_none());
    let mut updates = vec![
        Update::Chat {
            update_id: 1,
            chat: info(lunch, ChatKind::Session {}, "Lunch"),
        },
        Update::Chat {
            update_id: 2,
            chat: info(trip, ChatKind::Session {}, "Trip"),
        },
    ];
    let messages = [
        (lunch, user(10, "Where is Kimpton? Find a bar.")),
        (lunch, tool(11, "open_maps", "kimpton")),
        (lunch, reply(12, "The kimpton is on Main St.")),
        (trip, user(13, "Book the Kimpton")),
        (trip, tool(14, "book", "kimpton")),
    ];

    for (at, (chat_id, message)) in messages.into_iter().enumerate() {
        updates.push(Update::Message {
            update_id: 3 + at as i64,
            chat_id,
            message,
        });
    }

    chats.apply(page(7, updates));

    let found = chats.search(" KIMPTON ").unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].session.title, "Trip");
    assert!(found[0].from_user);
    assert_eq!(found[1].snippet, "The kimpton is on Main St.");
    assert!(!found[1].from_user);
    let combined = chats.search("bar Main").unwrap();
    assert_eq!(combined.len(), 1);
    assert!(combined[0].snippet.contains("bar"));
    assert!(combined[0].snippet.contains("Main"));
    assert!(chats.search("bar Book").unwrap().is_empty());
    assert!(chats.search("open_maps").unwrap().is_empty());
    assert!(chats.search("k").unwrap().is_empty());
    chats.clear();
}

#[test]
fn a_turn_cut_short_says_so_and_a_finished_one_does_not() {
    // A prompt that started a run records its model; one sent into a
    // running turn does not.
    let started = |id, content| {
        let mut message = user(id, content);
        if let MessageBody::User { turn, .. } = &mut message.body {
            turn.model = "model".into();
        }
        message
    };
    let messages = [
        started(1, "Look"),
        in_turn(1, tool(2, "mac_run_command", "ok")),
        in_turn(1, reply(3, "_Stopped_")),
        started(4, "Move it"),
        in_turn(4, reply(5, "Looking first.")),
        // Sent into the turn before, after its text.
        user(6, "Into tech instead"),
        in_turn(6, tool(7, "mac_run_command", "ok")),
        in_turn(6, reply(8, "Done.")),
    ];
    let cut: Vec<bool> = turns(&messages)
        .iter()
        .filter_map(|turn| match turn {
            Turn::Assistant { cut_short, .. } => Some(*cut_short),
            _ => None,
        })
        .collect();
    assert_eq!(cut, [true, true, false]);
}

#[test]
fn a_turn_a_restart_cut_off_says_why_under_it_instead_of_in_its_text() {
    let messages = [
        user(1, "Look"),
        in_turn(1, tool(2, "mac_run_command", "ok")),
        in_turn(1, reply(3, "_Cut off by a server restart_")),
        user(4, "Move it"),
        in_turn(4, reply(5, "Half done.\n\n_Stopped_")),
        user(6, "Thanks"),
        in_turn(6, reply(7, "Done.")),
    ];
    let turns = turns(&messages);
    let assistant: Vec<&Turn> = turns
        .iter()
        .filter(|turn| matches!(turn, Turn::Assistant { .. }))
        .collect();
    let stopped: Vec<Option<history::Stopped>> = assistant
        .iter()
        .map(|turn| match turn {
            Turn::Assistant { stopped, .. } => *stopped,
            _ => None,
        })
        .collect();
    assert_eq!(
        stopped,
        [
            Some(history::Stopped::CutOff),
            Some(history::Stopped::Stopped),
            None
        ]
    );
    assert_eq!(steps_of(assistant[0]), ["tool mac_run_command"]);
    assert_eq!(steps_of(assistant[1]), ["text <p>Half done.</p>"]);
}

/// A synced session with one message, as a page of the log.
fn one_chat(id: Uuid, more: bool) -> UpdatePage {
    UpdatePage {
        more,
        ..page(
            2,
            vec![
                Update::Chat {
                    update_id: 1,
                    chat: info(id, ChatKind::Session {}, "Lunch"),
                },
                Update::Message {
                    update_id: 2,
                    chat_id: id,
                    message: user(10, "hi"),
                },
            ],
        )
    }
}

#[test]
fn a_first_sync_cut_short_is_not_shown_until_it_finishes() {
    let dir = dir("first");
    let id = Uuid::new_v4();
    Chats::load(dir.clone()).apply(one_chat(id, true));

    let reopened = Chats::load(dir.clone());
    assert_eq!(reopened.last(), 2);
    assert!(reopened.sessions().is_none());
    assert!(reopened.session(id).is_none());

    reopened.apply(page(2, Vec::new()));
    assert_eq!(Chats::load(dir.clone()).sessions().unwrap().len(), 1);

    // A reset starts over, so it is not whole either until its last page.
    reopened.apply(UpdatePage {
        reset: true,
        ..one_chat(id, true)
    });
    assert!(Chats::load(dir.clone()).sessions().is_none());
    reopened.clear();
}

#[test]
fn a_copy_saved_before_the_ready_mark_counts_as_whole() {
    let dir = dir("old-index");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("index.json"), r#"{"last":2,"chats":[]}"#).unwrap();
    assert!(Chats::load(dir.clone()).sessions().is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_page_asked_for_before_the_copy_was_dropped_is_not_kept() {
    let dir = dir("late");
    let chats = Chats::load(dir.clone());
    let since = chats.cleared();
    chats.clear();
    assert!(
        chats
            .apply_since(since, one_chat(Uuid::new_v4(), false))
            .is_none()
    );
    assert!(!dir.exists());
    assert!(
        chats
            .apply_since(chats.cleared(), one_chat(Uuid::new_v4(), false))
            .is_some()
    );
    chats.clear();
}

#[cfg(unix)]
#[test]
fn only_this_user_can_open_the_copy() {
    use std::os::unix::fs::PermissionsExt;

    let mode = |dir: &Path| fs::metadata(dir).unwrap().permissions().mode() & 0o777;

    let fresh = dir("mode");
    let chats = Chats::load(fresh.clone());
    chats.apply(one_chat(Uuid::new_v4(), false));
    assert_eq!(mode(&fresh), 0o700);

    // A copy an earlier version left open is closed as it loads.
    fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755)).unwrap();
    Chats::load(fresh.clone());
    assert_eq!(mode(&fresh), 0o700);
    chats.clear();
}

#[test]
fn tool_details_change_only_when_a_fetch_holds_something_new() {
    let dir = dir("details");
    let id = Uuid::new_v4();
    let chats = Chats::load(dir);
    let fetched = || ToolDetails {
        labels: HashMap::from([("c1".into(), "Reading mail".into())]),
        arguments: HashMap::new(),
    };
    assert!(!chats.keep_tool_details(id, fetched()), "no such chat");

    chats.apply(one_chat(id, false));
    assert!(chats.keep_tool_details(id, fetched()));
    assert!(!chats.keep_tool_details(id, fetched()));
    // A failed fetch is empty and takes nothing away.
    assert!(!chats.keep_tool_details(id, ToolDetails::default()));
    assert_eq!(chats.tool_details(id).labels["c1"], "Reading mail");

    chats.forget(id);
    assert!(chats.tool_details(id).labels.is_empty());
    chats.clear();
}

#[test]
fn an_archived_chat_stays_in_the_copy_and_an_older_copy_is_read_again() {
    let dir = dir("archive");
    let id = Uuid::new_v4();
    let chats = Chats::load(dir.clone());
    let mut chat = info(id, ChatKind::Session {}, "Lunch");
    chat.archived = true;
    chats.apply(page(3, vec![Update::Chat { update_id: 3, chat }]));

    let reopened = Chats::load(dir.clone());
    assert_eq!(reopened.last(), 3);
    assert!(reopened.sessions().unwrap()[0].archived);
    reopened.set_archived(id, false);
    assert!(!reopened.sessions().unwrap()[0].archived);

    // A copy written before archiving has no version. It still shows, and the
    // first page of the log read from the start replaces it, so a chat
    // deleted meanwhile goes.
    let index = dir.join("index.json");
    let saved = fs::read_to_string(&index).unwrap();
    fs::write(&index, saved.replace(r#""version":1,"#, "")).unwrap();
    let older = Chats::load(dir.clone());
    assert_eq!(older.last(), 0);
    assert_eq!(older.sessions().unwrap().len(), 1);
    older.apply(page(5, Vec::new()));
    assert!(older.sessions().unwrap().is_empty());
    assert_eq!(Chats::load(dir.clone()).last(), 5);
    reopened.clear();
}

#[test]
fn a_pin_shows_before_the_server_answers_and_goes_when_refused() {
    let dir = dir("pin");
    let id = Uuid::new_v4();
    let chats = Chats::load(dir.clone());
    let pinned = || chats.sessions().unwrap()[0].pinned;
    let log = |last| {
        let chat = info(id, ChatKind::Session {}, "Lunch");
        page(
            last,
            vec![Update::Chat {
                update_id: last,
                chat,
            }],
        )
    };
    chats.apply(log(3));

    let refused = chats.start_pin(id, true);
    assert!(pinned());
    // An update from before the pin does not take it off the screen.
    chats.apply(log(4));
    assert!(pinned());
    chats.settle_pin(id, refused, None);
    assert!(!pinned());

    // Unpinned again before the first answer: the last click shows throughout.
    let first = chats.start_pin(id, true);
    let second = chats.start_pin(id, false);
    chats.settle_pin(id, first, Some(true));
    assert!(!pinned());
    chats.settle_pin(id, second, Some(false));
    assert!(!pinned());

    let taken = chats.start_pin(id, true);
    chats.settle_pin(id, taken, Some(true));
    assert!(pinned());
    chats.clear();
}
