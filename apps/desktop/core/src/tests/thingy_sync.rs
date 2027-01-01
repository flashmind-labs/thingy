use super::*;
use thingy_proto::{GroupMember, TurnInfo};

fn message(id: i64, body: MessageBody) -> ChatMessage {
    ChatMessage {
        id,
        turn_id: None,
        timestamp: id * 1000,
        body,
        copied: false,
        posted: false,
        mentions: Vec::new(),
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
                    read_shared: false,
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

fn reply(id: i64, content: &str) -> ChatMessage {
    message(
        id,
        MessageBody::Assistant {
            content: content.into(),
        },
    )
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
        shared_from: None,
        newest_only: false,
        pin_order: None,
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
    chats.flush();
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

#[cfg(unix)]
#[test]
fn only_this_user_can_open_the_copy() {
    use std::os::unix::fs::PermissionsExt;

    let mode = |dir: &Path| fs::metadata(dir).unwrap().permissions().mode() & 0o777;

    let fresh = dir("mode");
    let chats = Chats::load(fresh.clone());
    chats.apply(one_chat(Uuid::new_v4(), false));
    chats.flush();
    assert_eq!(mode(&fresh), 0o700);

    // A copy an earlier version left open is closed as it loads.
    fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755)).unwrap();
    Chats::load(fresh.clone());
    assert_eq!(mode(&fresh), 0o700);
    chats.clear();
}

/// Outputs the server left out load by their message, and nothing about such
/// a chat's calls is fetched apart.
#[test]
fn a_slim_step_names_the_message_to_load_its_output_by() {
    let chats = Chats::load(dir("slim"));
    let id = Uuid::new_v4();
    let update = |update_id, message| Update::Message {
        update_id,
        chat_id: id,
        message,
    };
    let step = |output: Option<&str>| MessageBody::ToolStep {
        call_id: "c".into(),
        name: "search_mail".into(),
        success: true,
        label: "Searching mail".into(),
        arguments: r#"{"query":"lunch"}"#.into(),
        output: output.map(str::to_owned),
    };
    chats.apply(page(
        4,
        vec![
            Update::Chat {
                update_id: 1,
                chat: info(id, ChatKind::Session {}, "Lunch"),
            },
            update(2, user(2, "Find lunch")),
            update(3, in_turn(2, message(3, step(None)))),
            update(4, in_turn(2, message(4, step(Some("found"))))),
        ],
    ));

    let turns = chats.session(id).expect("the chat is kept");
    let Some(Turn::Assistant { steps, .. }) = turns.last() else {
        panic!("no reply: {turns:?}");
    };
    let shown: Vec<_> = steps
        .iter()
        .filter_map(|step| match step {
            ReplyStep::Tool(step) => Some((
                step.unloaded,
                step.output.as_str(),
                step.label.as_deref(),
                step.arguments.as_deref(),
            )),
            _ => None,
        })
        .collect();
    let (label, arguments) = (Some("Searching mail"), Some(r#"{"query":"lunch"}"#));
    assert_eq!(
        shown,
        [
            (Some(3), "", label, arguments),
            (None, "found", label, arguments)
        ]
    );
    assert!(!chats.lacks_tool_details(id));
}

#[test]
fn copied_messages_stay_marked_and_draw_no_cards() {
    let dir = dir("copied");
    let id = Uuid::new_v4();
    let card = "```product\n{\"title\":\"Lamp\",\"url\":\"https://shop.example\",\"image\":\"https://shop.example/a.png\"}\n```\n_Stopped_";
    let copied = |message: ChatMessage| ChatMessage {
        copied: true,
        ..message
    };
    let messages = [
        copied(user(1, "theirs")),
        in_turn(1, copied(reply(2, card))),
        user(3, "mine"),
        in_turn(3, reply(4, "ok")),
    ];
    let mut updates = vec![Update::Chat {
        update_id: 1,
        chat: ChatInfo {
            shared_from: Some("Ana".into()),
            newest_only: false,
            ..info(id, ChatKind::Session {}, "Trip")
        },
    }];
    updates.extend(
        messages
            .into_iter()
            .zip(2..)
            .map(|(message, update_id)| Update::Message {
                update_id,
                chat_id: id,
                message,
            }),
    );
    let chats = Chats::load(dir.clone());
    chats.apply(page(5, updates));
    chats.flush();

    // As read back after a restart.
    let chats = Chats::load(dir);
    let shown = chats.session(id).unwrap();
    let marks: Vec<bool> = shown
        .iter()
        .map(|turn| match turn {
            Turn::User { copied, .. } | Turn::Assistant { copied, .. } => *copied,
            other => panic!("unexpected turn: {other:?}"),
        })
        .collect();
    assert_eq!(marks, [true, true, false, false]);

    let Turn::Assistant { steps, stopped, .. } = &shown[1] else {
        panic!("no reply");
    };
    let [ReplyStep::Text { html, .. }] = &steps[..] else {
        panic!("not one text");
    };
    assert!(stopped.is_none());
    assert!(html.contains("<code") && !html.contains("<img"), "{html}");
    assert_eq!(
        chats.sessions().unwrap()[0].shared_from.as_deref(),
        Some("Ana")
    );
    let shared = Uuid::parse_str(&chats.sessions().unwrap()[0].id).unwrap();
    assert!(chats.is_shared(shared) && !chats.is_shared(Uuid::new_v4()));
    chats.clear();
}

#[test]
fn a_kept_reply_says_whether_its_turn_read_a_shared_chat() {
    let dir = dir("read-shared");
    let id = Uuid::new_v4();
    let reads = |message: ChatMessage| match message.body {
        MessageBody::User {
            content,
            images,
            turn,
        } => ChatMessage {
            body: MessageBody::User {
                content,
                images,
                turn: TurnInfo {
                    read_shared: true,
                    ..turn
                },
            },
            ..message
        },
        _ => message,
    };
    let chat = Update::Chat {
        update_id: 1,
        chat: info(id, ChatKind::Session {}, "Mine"),
    };
    let put = |update_id, message| Update::Message {
        update_id,
        chat_id: id,
        message,
    };
    let held = |chats: &Chats| -> Vec<bool> {
        let turns = chats.session(id).unwrap();
        let replies = turns.iter().filter_map(|turn| match turn {
            Turn::Assistant { read_shared, .. } => Some(*read_shared),
            _ => None,
        });
        replies.collect()
    };

    let chats = Chats::load(dir.clone());
    chats.apply(page(
        5,
        vec![
            chat,
            put(2, user(1, "one")),
            put(3, in_turn(1, reply(2, "first"))),
            put(4, user(3, "two")),
            put(5, in_turn(3, reply(4, "second"))),
        ],
    ));
    assert_eq!(held(&chats), [false, false]);

    // The server says it later, with the message that opened the turn. A reply
    // whose turn is not known here can then be one of them too.
    chats.apply(page(
        7,
        vec![
            put(6, reads(user(3, "two"))),
            put(7, in_turn(99, reply(5, "lost"))),
        ],
    ));
    assert_eq!(held(&chats), [false, true, true]);
    chats.flush();
    assert_eq!(held(&Chats::load(dir.clone())), [false, true, true]);

    // A page can end between a reply and the message with its mark: the chat holds all until the
    // last page, also after a restart, and is then shown again.
    chats.apply(UpdatePage {
        more: true,
        ..page(8, vec![put(8, in_turn(1, reply(2, "first")))])
    });
    assert_eq!(held(&chats), [true, true, true]);
    chats.flush();
    assert_eq!(held(&Chats::load(dir.clone())), [true, true, true]);
    let last = chats.apply(page(9, Vec::new()));
    assert!(last.sessions.contains(&id));
    assert_eq!(held(&chats), [false, true, true]);

    // A copy an earlier version kept cannot tell: it holds all until it is read again.
    chats.flush();
    let index = dir.join("index.json");
    let kept = fs::read_to_string(&index).unwrap();
    let now = format!("\"version\":{INDEX_VERSION}");
    assert!(kept.contains(&now));
    fs::write(&index, kept.replace(&now, "\"version\":3")).unwrap();
    assert_eq!(held(&Chats::load(dir)), [true, true, true]);
    chats.clear();
}
