use super::*;
use crate::routines::cron::{Sees, scheduled_context};
use flashmind::types::ToolCall;

/// A finished run of `routine`, as its turn is saved.
fn run(routine: &str, outcome: Outcome, result: &str) -> Conversation {
    let mut run = Conversation::new();
    let mut opening = turn_context(&scheduled_context("Check", Sees::Chat));
    opening.timestamp = "2026-12-27T10:55:00Z".parse().expect("a time");
    run.add(opening);
    run.add(ConversationEntry::user("Check the build"));
    run.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "a".into(),
            name: "web_search".into(),
            arguments: "{}".into(),
        }],
        None,
    ));
    run.add(ConversationEntry::tool("a", "RAW_OUTPUT"));
    run.add(ConversationEntry::assistant(result));
    tag(
        &mut run,
        &PastRun {
            routine: routine.into(),
            label: "Check".into(),
            outcome,
            result: result.into(),
        },
    );
    run
}

/// A turn's opening entry, which also says which context sections it sent.
fn turn_context(content: &str) -> ConversationEntry {
    let mut entry = ConversationEntry::system_message(content);
    let EntryKind::Developer { metadata, .. } = &mut entry.kind else {
        panic!("a system message is a developer entry");
    };
    *metadata = Some(json!({ CTX_METADATA_KEY: {"skills": "hash"} }));
    entry
}

fn append(chat: &mut Conversation, more: Conversation) {
    for entry in more.entries() {
        chat.add(entry.clone());
    }
}

fn contents(chat: &Conversation) -> Vec<&str> {
    chat.entries().iter().map(|entry| entry.content()).collect()
}

fn sent_sections(entry: &ConversationEntry) -> bool {
    matches!(
        &entry.kind,
        EntryKind::Developer { metadata: Some(metadata), .. }
            if metadata.get(CTX_METADATA_KEY).is_some()
    )
}

#[test]
fn a_past_run_shrinks_to_its_result() {
    let mut chat = run("a", Outcome::Told, "It passed.");

    shrink(&mut chat, "a");

    assert_eq!(
        contents(&chat),
        ["Routine run (Check) on 2026-12-27 10:55 UTC, the result:\nIt passed."]
    );
}

#[test]
fn messages_between_runs_survive() {
    let mut chat = Conversation::new();
    chat.add(ConversationEntry::user("Watch the build"));
    append(&mut chat, run("a", Outcome::Told, "It passed."));
    chat.add(turn_context("Time: noon"));
    chat.add(ConversationEntry::user("Thanks, which one?"));
    chat.add(ConversationEntry::assistant("The nightly one."));

    shrink(&mut chat, "a");

    assert_eq!(
        contents(&chat),
        [
            "Watch the build",
            "Routine run (Check) on 2026-12-27 10:55 UTC, the result:\nIt passed.",
            "Time: noon",
            "Thanks, which one?",
            "The nightly one.",
        ]
    );
}

#[test]
fn only_the_newest_quiet_result_stays() {
    let mut chat = run("a", Outcome::Told, "It broke.");

    for n in 1..=50 {
        shrink(&mut chat, "a");
        append(&mut chat, run("a", Outcome::Quiet, &format!("Quiet {n}")));
    }

    shrink(&mut chat, "a");

    assert_eq!(
        contents(&chat),
        [
            "Routine run (Check) on 2026-12-27 10:55 UTC, the result:\nIt broke.",
            "Routine run (Check) on 2026-12-27 10:55 UTC, the result:\nQuiet 50",
        ]
    );
}

#[test]
fn routines_with_one_label_shrink_apart() {
    let mut chat = run("b", Outcome::Quiet, "First of b");
    shrink(&mut chat, "b");
    append(&mut chat, run("a", Outcome::Quiet, "Only a"));
    append(&mut chat, run("b", Outcome::Quiet, "Second of b"));

    shrink(&mut chat, "a");

    let after = contents(&chat);
    assert_eq!(
        after[0],
        "Routine run (Check) on 2026-12-27 10:55 UTC, the result:\nFirst of b"
    );
    assert_eq!(
        after[1],
        "Routine run (Check) on 2026-12-27 10:55 UTC, the result:\nOnly a"
    );
    assert_eq!(after[2..].len(), 5, "b's run is whole: {after:?}");
    assert_eq!(after[6], "Second of b");
}

#[test]
fn an_unfinished_run_says_so() {
    let mut chat = run("a", Outcome::Unfinished, "");

    shrink(&mut chat, "a");

    assert_eq!(
        contents(&chat),
        ["Routine run (Check) on 2026-12-27 10:55 UTC did not finish."]
    );
}

#[test]
fn an_unfinished_run_keeps_what_it_did() {
    let mut chat = run("a", Outcome::Unfinished, "Sent the mail to Ana.");

    shrink(&mut chat, "a");

    assert_eq!(
        contents(&chat),
        [
            "Routine run (Check) on 2026-12-27 10:55 UTC did not finish. \
          What it did and said before it stopped:\nSent the mail to Ana."
        ]
    );
}

#[test]
fn an_answered_run_keeps_what_it_did_before_it_asked() {
    let mut chat = run("a", Outcome::Unfinished, "Sent the mail to Ana.");

    finish_answered(&mut chat, Outcome::Told, "Deleted the draft.");
    shrink(&mut chat, "a");

    assert_eq!(
        contents(&chat),
        ["Routine run (Check) on 2026-12-27 10:55 UTC, the result:\n\
          Sent the mail to Ana.\n\nDeleted the draft."]
    );
}

#[test]
fn an_answer_to_the_users_own_turn_leaves_an_earlier_run_as_it_was() {
    let mut chat = run("a", Outcome::Quiet, "Nothing new.");
    chat.add(ConversationEntry::user("Send it"));
    chat.add(ConversationEntry::assistant("Sent."));

    finish_answered(&mut chat, Outcome::Told, "Sent.");
    shrink(&mut chat, "a");

    assert_eq!(
        contents(&chat)[0],
        "Routine run (Check) on 2026-12-27 10:55 UTC, the result:\nNothing new."
    );
}

#[test]
fn context_sent_in_a_removed_run_is_sent_again() {
    let mut chat = Conversation::new();
    chat.add(turn_context("Time: morning"));
    chat.add(ConversationEntry::user("Watch the build"));
    append(&mut chat, run("a", Outcome::Told, "It passed."));
    chat.add(turn_context("Time: noon"));
    chat.add(ConversationEntry::user("Thanks"));

    shrink(&mut chat, "a");

    let sent: Vec<bool> = chat.entries().iter().map(sent_sections).collect();
    assert_eq!(sent, [true, false, false, false, false]);
}

#[test]
fn untagged_runs_are_left_alone() {
    let mut chat = Conversation::new();
    chat.add(turn_context(&scheduled_context("Check", Sees::Chat)));
    chat.add(ConversationEntry::user("Check the build"));
    chat.add(ConversationEntry::assistant("It passed."));
    let before = chat.entries().len();

    shrink(&mut chat, "a");

    assert_eq!(chat.entries().len(), before);
    assert!(sent_sections(&chat.entries()[0]));
}
