use super::*;
use crate::{
    account::user::UserKey,
    agent::metering::CallUsage,
    protocol::ModelUse,
    store::{CreateRun, TestDb, test_chat},
};
use flashmind::types::TokenUsage;

fn call(agent: Option<AgentName>, cost: f64) -> CallUsage {
    CallUsage {
        model: "openrouter:vendor/model".to_owned(),
        tokens: TokenUsage {
            prompt_tokens: 100,
            completion_tokens: 10,
            cache_read_tokens: 40,
            ..Default::default()
        },
        cost,
        charge: None,
        job: Some(ModelUse::Background),
        agent,
    }
}

fn noted(action: AgentAction, chat: Option<Uuid>) -> Noted<'static> {
    Noted {
        agent: AgentName::MemoryKeeper,
        action,
        chat,
        detail: Some("Likes tea."),
    }
}

#[tokio::test]
async fn metrics_group_by_agent_and_old_calls_by_job() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();

    for agent in [
        Some(AgentName::MemoryKeeper),
        Some(AgentName::MemoryKeeper),
        None,
    ] {
        store
            .add_model_call("alice", &call(agent, 0.5))
            .await
            .unwrap();
    }

    store
        .add_model_call("bob", &call(Some(AgentName::ChatTurn), 1.0))
        .await
        .unwrap();
    // A call from before agents were recorded, ten days ago.
    sqlx::query(
        "INSERT INTO model_calls (user_id, model, prompt_tokens, cost, job, created_at)
         VALUES ('alice', 'm', 7, 0.1, 'helpers', now() - interval '10 days')",
    )
    .execute(store.pool())
    .await
    .unwrap();

    let metrics = store.agent_metrics("alice").await.unwrap();

    // `call` with no agent is kept as `other`.
    let day: Vec<_> = metrics.day.iter().map(|row| (row.agent, row.job)).collect();
    assert_eq!(
        day,
        [
            (Some(AgentName::MemoryKeeper), None),
            (Some(AgentName::Other), None),
        ]
    );
    let keeper = &metrics.day[0].totals;
    assert_eq!(
        (keeper.calls, keeper.input_tokens, keeper.cached_tokens),
        (2, 200, 80)
    );
    assert_eq!(keeper.output_tokens, 20);
    assert_eq!(metrics.week.len(), 2);

    let old = metrics
        .month
        .iter()
        .find(|row| row.agent.is_none())
        .expect("the old call is counted");
    assert_eq!(old.job, Some(ModelUse::Helpers));
    assert_eq!(old.totals.input_tokens, 7);
}

#[tokio::test]
async fn the_log_pages_newest_first_and_keeps_a_week() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("noted");
    let CreateRun::Created(_) = store
        .create_run(&alice, chat, "req", "hello")
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };

    store
        .note("alice", noted(AgentAction::MemoryAdded, Some(chat)))
        .await;
    sqlx::query("UPDATE agent_log SET created_at = now() - interval '8 days'")
        .execute(store.pool())
        .await
        .unwrap();
    assert!(
        store
            .agent_log("alice", None)
            .await
            .unwrap()
            .entries
            .is_empty()
    );

    for _ in 0..PAGE {
        store
            .note("alice", noted(AgentAction::MemoryUpdated, None))
            .await;
    }

    store
        .note("alice", noted(AgentAction::MemoryForgotten, Some(chat)))
        .await;

    // Writing dropped the week-old entry.
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM agent_log")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(usize::try_from(kept).unwrap(), PAGE + 1);

    let first = store.agent_log("alice", None).await.unwrap();
    assert_eq!(first.entries.len(), PAGE);
    let newest = &first.entries[0];
    assert_eq!(newest.action, AgentAction::MemoryForgotten);
    assert_eq!(newest.chat_id, Some(chat));
    assert_eq!(newest.chat_title.as_deref(), Some("hello"));
    assert!(!newest.chat_deleted);
    let second = store.agent_log("alice", first.next).await.unwrap();
    assert_eq!((second.entries.len(), second.next), (1, None));
    assert!(
        store
            .agent_log("bob", None)
            .await
            .unwrap()
            .entries
            .is_empty()
    );

    assert!(store.delete_session(&alice, chat).await.unwrap());
    let gone = &store.agent_log("alice", None).await.unwrap().entries[0];
    assert_eq!(
        (gone.chat_id, gone.chat_title.as_deref(), gone.chat_deleted),
        (None, None, true)
    );
}
