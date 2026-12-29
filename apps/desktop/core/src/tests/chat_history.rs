use super::*;
use thingy_proto::TurnRevision;

fn reply(content: &str, timestamp: i64) -> HistoryEntry {
    HistoryEntry::Assistant {
        content: content.into(),
        timestamp,
        tools: Vec::new(),
        memory_score: None,
        reasoning: String::new(),
        model: String::new(),
    }
}

fn synced(id: i64, at: i64, copied: bool, read_shared: bool) -> SyncedTurn {
    let asked = HistoryEntry::User {
        content: "asked".into(),
        timestamp: at,
        auto: None,
    };
    SyncedTurn {
        revision: TurnRevision {
            id,
            update_id: 1,
            count: 2,
        },
        entries: Some(vec![asked, reply("said", at + 5)]),
        copied,
        read_shared,
    }
}

/// Whether the reply of `at`, read with `GetSession`, is held.
fn held(whose: &Whose, at: i64) -> bool {
    match turn(reply("said", at), &mut Pictures::new(Ok(Vec::new())), whose) {
        Turn::Assistant { read_shared, .. } => read_shared,
        other => panic!("not a reply: {other:?}"),
    }
}

#[test]
fn a_reply_read_without_a_flag_takes_the_one_of_its_turn() {
    let mut whose = Whose::default();
    assert!(!held(&whose, 15));

    whose.add(&[synced(1, 10, false, false), synced(2, 20, false, true)]);
    whose.add(&[synced(3, 30, false, false)]);
    // A time inside its turn is enough: both requests need not agree on it.
    let replies = [5, 15, 25, 27, 35].map(|at| held(&whose, at));
    assert_eq!(replies, [false, false, true, true, false]);

    // Saved after the server said it, so nothing says it of this one.
    assert!(held(&whose, 36));

    whose.unknown = true;
    assert!(held(&whose, 15));
}
