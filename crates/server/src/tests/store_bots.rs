//! Store tests for custom bots, chat binding, and routine/webhook links.

use super::{BotTool, NewBot, UpdateBot};
use crate::{
    account::user::UserKey,
    store::{CreateRun, NewWebhook, TestDb},
};
use uuid::Uuid;

#[tokio::test]
async fn bot_crud_and_chat_binding() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let user = UserKey::for_test("u-bots");
    sqlx::query("INSERT INTO users (id, name, external_id) VALUES ($1, $2, $3)")
        .bind(user.as_ref())
        .bind("Alice")
        .bind("ext")
        .execute(&store.pool)
        .await
        .unwrap();

    let created = store
        .create_bot(
            &user,
            NewBot {
                name: "Inbox Triage",
                description: "Triages unread mail",
                instructions: "Check urgent threads first.",
                avatar_color: Some("sky"),
                model: None,
                apps: &["Gmail".to_owned(), "gmail".to_owned()],
                mcp_servers: &["mcp_linear".to_owned()],
                builtin_tools: &["memory".to_owned(), "web".to_owned()],
            },
        )
        .await
        .unwrap();

    assert_eq!(created.name, "Inbox Triage");
    assert_eq!(created.apps, vec!["gmail"]);
    assert_eq!(created.mcp_servers, vec!["mcp_linear"]);
    assert!(created.has_builtin(BotTool::Memory));
    assert!(created.has_builtin(BotTool::Web));
    assert!(!created.has_builtin(BotTool::Shell));

    // Duplicate case-insensitive name is rejected.
    let dup = store
        .create_bot(
            &user,
            NewBot {
                name: "inbox triage",
                description: "",
                instructions: "dup",
                avatar_color: None,
                model: None,
                apps: &[],
                mcp_servers: &[],
                builtin_tools: &[],
            },
        )
        .await;
    assert!(dup.is_err());

    // Starting a run binds the new chat to the bot.
    let chat = Uuid::new_v4();
    let run = store
        .create_prompt_run_for_bot(&user, chat, "req-1", "hi", Some(&created.id))
        .await
        .unwrap();
    assert!(matches!(run, CreateRun::Created(_)));

    let attached = store
        .chat_bot(&user, chat)
        .await
        .unwrap()
        .expect("bot attached");
    assert_eq!(attached.id, created.id);

    let sessions = store.sessions(&user).await.unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].bot_id.as_deref(), Some(created.id.as_str()));

    // Routine and webhook can bind to the bot.
    let cron_id = store
        .create_cron_for_bot(
            &user,
            "Morning triage",
            "0 8 * * 1-5",
            "Check unread mail",
            Some(&created.id),
        )
        .await
        .unwrap();
    let crons = store.list_crons(&user).await.unwrap();
    assert_eq!(crons.len(), 1);
    assert_eq!(crons[0].bot_id.as_deref(), Some(created.id.as_str()));

    let cron_chat = store
        .open_cron_chat(&user, &cron_id)
        .await
        .unwrap()
        .expect("cron chat");
    let cron_bot = store
        .chat_bot(&user, cron_chat)
        .await
        .unwrap()
        .expect("cron chat bot");
    assert_eq!(cron_bot.id, created.id);

    let wh = store
        .create_webhook(
            user.as_ref(),
            NewWebhook {
                name: "VIP support",
                secret: None,
                custom_domain: None,
                prompt: Some("Handle support alert"),
                chat_id: None,
                bot_id: Some(&created.id),
            },
        )
        .await
        .unwrap();
    assert_eq!(wh.bot_id.as_deref(), Some(created.id.as_str()));

    // Updating the bot persists changes.
    let updated = store
        .update_bot(
            &user,
            &created.id,
            UpdateBot {
                name: Some("Mail Triage"),
                enabled: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .expect("updated");
    assert_eq!(updated.name, "Mail Triage");
    assert!(!updated.enabled);

    // Deleting the bot keeps existing chats intact with bot_id cleared.
    assert!(store.delete_bot(&user, &created.id).await.unwrap());
    assert!(store.chat_bot(&user, chat).await.unwrap().is_none());
    let after = store.sessions(&user).await.unwrap();
    assert!(
        after
            .iter()
            .any(|s| s.id == chat.to_string() && s.bot_id.is_none())
    );
}
