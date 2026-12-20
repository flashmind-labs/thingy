use super::*;
use serde_json::json;

const BATCH: &str = "GMAIL_BATCH_MODIFY_MESSAGES";
const ONE: &str = "GMAIL_ADD_LABEL_TO_EMAIL";

fn names() -> FolderNames {
    FolderNames::from_results(&[
        json!({"data": {"labels": [
            {"id": "INBOX", "name": "INBOX", "type": "system"},
            {"id": "Label_123", "name": "Taxes", "type": "user"},
            {"id": "Label_9", "name": "Receipts", "type": "user"},
        ]}}),
        json!({"value": [{"id": "AAMk-folder", "displayName": "Clients"}]}),
    ])
}

/// The title for a Gmail batch over `count` emails.
fn batch(count: usize, add: &[&str], remove: &[&str]) -> Option<String> {
    let ids: Vec<String> = (0..count).map(|at| format!("m{at}")).collect();
    let args = json!({"messageIds": ids, "addLabelIds": add, "removeLabelIds": remove});
    mail_effect(BATCH, &args, &names()).map(|effect| effect.title())
}

#[test]
fn gmail_system_labels_read_as_what_they_do() {
    let cases: &[(&[&str], &[&str], &str)] = &[
        (&[], &["INBOX"], "Archive 2 emails"),
        (&["TRASH"], &[], "Move 2 emails to Trash"),
        (&["SPAM"], &[], "Mark 2 emails as spam"),
        (&[], &["UNREAD"], "Mark 2 emails as read"),
        (&["UNREAD"], &[], "Mark 2 emails as unread"),
        (&["STARRED"], &[], "Star 2 emails"),
        (&[], &["STARRED"], "Unstar 2 emails"),
        (&["IMPORTANT"], &[], "Mark 2 emails as important"),
        (&[], &["IMPORTANT"], "Mark 2 emails as not important"),
        (&[], &["SPAM"], "Mark 2 emails as not spam"),
        (&["INBOX"], &[], "Move 2 emails to the inbox"),
        (&["CATEGORY_PROMOTIONS"], &[], "Move 2 emails to Promotions"),
    ];

    for (add, remove, title) in cases {
        assert_eq!(
            batch(2, add, remove).as_deref(),
            Some(*title),
            "{add:?} {remove:?}"
        );
    }
}

#[test]
fn one_email_reads_as_this_email() {
    assert_eq!(
        batch(1, &[], &["INBOX"]).as_deref(),
        Some("Archive this email")
    );
    let args = json!({"message_id": "m1", "add_label_ids": ["TRASH"]});
    let effect = mail_effect(ONE, &args, &names()).unwrap();
    assert_eq!(effect.title(), "Move this email to Trash");
}

#[test]
fn several_changes_join_plainly() {
    assert_eq!(
        batch(2, &[], &["INBOX", "UNREAD"]).as_deref(),
        Some("Archive and mark as read 2 emails")
    );
    assert_eq!(
        batch(3, &["STARRED"], &["INBOX", "UNREAD"]).as_deref(),
        Some("Archive, mark as read and star 3 emails")
    );
    // Binning takes mail out of the inbox, and restoring it takes it out of the bin.
    assert_eq!(
        batch(2, &["TRASH"], &["INBOX"]).as_deref(),
        Some("Move 2 emails to Trash")
    );
    assert_eq!(
        batch(2, &["INBOX"], &["TRASH"]).as_deref(),
        Some("Move 2 emails to the inbox")
    );
}

#[test]
fn the_users_labels_read_by_name() {
    assert_eq!(
        batch(2, &["Label_123"], &[]).as_deref(),
        Some("Label 2 emails 'Taxes'")
    );
    assert_eq!(
        batch(2, &[], &["Label_123"]).as_deref(),
        Some("Remove label 'Taxes' from 2 emails")
    );
    assert_eq!(
        batch(2, &["Label_123", "Label_9"], &[]).as_deref(),
        Some("Label 2 emails 'Taxes' and 'Receipts'")
    );
    assert_eq!(
        batch(2, &["Label_123"], &["INBOX"]).as_deref(),
        Some("Archive 2 emails and label them 'Taxes'")
    );
    assert_eq!(
        batch(1, &["Label_9"], &["Label_123"]).as_deref(),
        Some("Label this email 'Receipts' and remove label 'Taxes' from it")
    );
}

#[test]
fn a_label_without_a_name_keeps_the_tools_title() {
    assert_eq!(batch(2, &["Label_404"], &["INBOX"]), None);
    assert_eq!(batch(2, &["SENT"], &[]), None);
    assert_eq!(batch(2, &[], &[]), None);
    let args = json!({"messageIds": ["m1"], "addLabelIds": ["Label_404"]});
    assert!(needs_labels(BATCH, &args, &names()));
    assert!(!needs_labels(
        BATCH,
        &args,
        &FolderNames::from_results(&[json!(
            {"labels": [{"id": "Label_404", "name": "Later"}]}
        )])
    ));
    assert!(!needs_labels(
        BATCH,
        &json!({"removeLabelIds": ["INBOX"]}),
        &names()
    ));
    assert!(!needs_labels("OUTLOOK_MOVE_MESSAGE", &args, &names()));
}

#[test]
fn outlook_moves_read_as_where_mail_goes() {
    let ids: Vec<String> = (0..17).map(|at| format!("o{at}")).collect();
    let cases = [
        ("archive", "Archive 17 emails"),
        ("deleteditems", "Move 17 emails to Deleted Items"),
        ("junkemail", "Move 17 emails to Junk Email"),
        ("inbox", "Move 17 emails to the inbox"),
        ("AAMk-folder", "Move 17 emails to 'Clients'"),
    ];

    for (destination, title) in cases {
        let args = json!({"message_ids": ids, "destination_id": destination});
        let effect = mail_effect("OUTLOOK_BATCH_MOVE_MESSAGES", &args, &names());
        assert_eq!(effect.map(|e| e.title()).as_deref(), Some(title));
    }

    let one = json!({"message_id": "o1", "destination_id": "archive"});
    let effect = mail_effect("outlook_move_message", &one, &names()).unwrap();
    assert_eq!(effect.title(), "Archive this email");
    let unknown = json!({"message_id": "o1", "destination_id": "AAMk-other"});
    assert!(mail_effect("OUTLOOK_MOVE_MESSAGE", &unknown, &names()).is_none());
}

#[test]
fn other_tools_have_no_effect() {
    let args = json!({"message_id": "m1", "addLabelIds": ["TRASH"]});
    assert!(mail_effect("GMAIL_SEND_EMAIL", &args, &names()).is_none());
    assert_eq!(unsaid("GMAIL_SEND_EMAIL", &args, &names()).as_ref(), &args);
}

#[test]
fn the_card_leaves_out_what_the_title_says() {
    let args = json!({
        "userId": "me",
        "messageIds": ["m1", "m2"],
        "removeLabelIds": ["INBOX"],
        "note": "kept",
    });
    assert_eq!(
        unsaid(BATCH, &args, &names()).as_ref(),
        &json!({"note": "kept"})
    );
    // Another account is the user's to see.
    let other =
        json!({"user_id": "jo@example.com", "message_id": "m1", "add_label_ids": ["TRASH"]});
    assert_eq!(
        unsaid(ONE, &other, &names()).as_ref(),
        &json!({"user_id": "jo@example.com"})
    );
    // A title that falls back keeps every argument.
    let unnamed = json!({"messageIds": ["m1"], "addLabelIds": ["Label_404"]});
    assert_eq!(unsaid(BATCH, &unnamed, &names()).as_ref(), &unnamed);
}

#[test]
fn calls_of_one_tool_that_do_the_same_add_up() {
    let call = |id: &str, remove: &str| ToolCall {
        id: id.into(),
        name: ONE.to_lowercase(),
        arguments: json!({"message_id": id, "remove_label_ids": [remove]}),
    };
    let (a, b, c) = (call("a", "INBOX"), call("b", "INBOX"), call("c", "UNREAD"));
    let same = group_effect(&[&a, &b], &names()).unwrap();
    assert_eq!(same.title(), "Archive 2 emails");
    assert!(group_effect(&[&a, &c], &names()).is_none());
}
