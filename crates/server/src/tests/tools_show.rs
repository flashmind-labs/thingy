use super::*;
use crate::{
    account::user::UserKey,
    store::{TestDb, test_chat, test_turn},
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn saves_the_card_and_answers_with_a_short_line() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let chat = test_chat("show");
    test_turn(
        &store,
        &UserKey::for_test("alice"),
        chat,
        "show me the invoice",
        1000,
    )
    .await
    .unwrap();
    let file = user
        .save_file(chat, "invoice.pdf", "application/pdf", b"%PDF-1.7")
        .await
        .unwrap();
    let tool = ShowTool {
        user: user.clone(),
        chat,
    };
    let cancel = CancellationToken::new();
    let args = json!({
        "emails": [
            {
                "app": "gmail",
                "id": "18c1",
                "from": "Ada <ada@example.com>",
                "subject": "Your invoice",
                "date": "2026-12-18T09:30:00+01:00",
                "snippet": "Attached is the invoice for December."
            },
            { "app": "pigeon", "id": "x", "from": "", "subject": "" }
        ],
        "file_ids": [file, "missing"]
    });

    let result = tool
        .execute(ToolContext::new("call_1", args, None, &cancel))
        .await
        .unwrap();
    assert!(result.is_success(), "{}", result.output());
    assert_eq!(
        result.output(),
        "Shown: 1 email and 1 file.\n\
         - Ada <ada@example.com>: Your invoice (2026-12-18T08:30:00Z)\n\
         - invoice.pdf\n\
         Not shown: email \"x\" needs an app of gmail, outlook or fastmail and an id; \
         file missing is not kept in this chat."
    );

    let card = user.shown_card("call_1").await.unwrap().expect("the card");
    assert_eq!(
        card.emails,
        vec![ShownEmail {
            email: EmailRef {
                app: MailApp::Gmail,
                id: "18c1".to_owned(),
                account: None,
            },
            from: "Ada <ada@example.com>".to_owned(),
            subject: "Your invoice".to_owned(),
            date: Some("2026-12-18T08:30:00Z".to_owned()),
            snippet: "Attached is the invoice for December.".to_owned(),
        }]
    );
    assert_eq!(card.files.len(), 1);
    assert_eq!(card.files[0].name, "invoice.pdf");

    let bob = User::for_test(store, "bob");
    assert_eq!(bob.shown_card("call_1").await.unwrap(), None);
}

#[tokio::test]
async fn showing_nothing_fails_and_saves_no_card() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let chat = test_chat("show-nothing");
    test_turn(&store, &UserKey::for_test("alice"), chat, "show me", 1000)
        .await
        .unwrap();
    let tool = ShowTool {
        user: user.clone(),
        chat,
    };
    let cancel = CancellationToken::new();

    for args in [json!({}), json!({ "file_ids": ["missing"] })] {
        let result = tool
            .execute(ToolContext::new("call_2", args, None, &cancel))
            .await
            .unwrap();
        assert!(!result.is_success());
    }

    assert_eq!(user.shown_card("call_2").await.unwrap(), None);
}

#[tokio::test]
async fn shows_hundreds_of_emails_in_one_card() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let chat = test_chat("show-many");
    test_turn(&store, &UserKey::for_test("alice"), chat, "show all", 1000)
        .await
        .unwrap();
    let tool = ShowTool {
        user: user.clone(),
        chat,
    };
    let cancel = CancellationToken::new();
    let emails: Vec<Value> = (0..300)
        .map(|i| json!({ "app": "fastmail", "id": format!("m{i}"), "from": "ada@example.com", "subject": format!("Receipt {i}") }))
        .collect();

    let result = tool
        .execute(ToolContext::new(
            "call_3",
            json!({ "emails": emails }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(result.is_success(), "{}", result.output());
    assert!(result.output().starts_with("Shown: 300 emails."));

    let card = user.shown_card("call_3").await.unwrap().expect("the card");
    assert_eq!(card.emails.len(), 300);
    assert_eq!(card.emails[299].subject, "Receipt 299");
}
