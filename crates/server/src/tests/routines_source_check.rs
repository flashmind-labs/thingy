use super::*;
use crate::store::{RunStatus, TestDb};
use serde_json::json;

fn reading(now: Option<&str>, seen: Option<&str>, days: i64) -> Reading {
    Reading {
        now: now.map(str::to_owned),
        seen: seen.map(str::to_owned),
        run_at: seen.map(|_| Utc::now() - TimeDelta::days(days)),
    }
}

#[test]
fn only_a_source_read_the_same_lately_skips_a_run() {
    assert!(reading(Some("a"), Some("a"), 1).unchanged());
    assert!(!reading(Some("b"), Some("a"), 1).unchanged());
    assert!(!reading(Some("a"), None, 0).unchanged(), "a first run");
    assert!(!reading(None, Some("a"), 1).unchanged(), "a failed read");
    assert!(!reading(None, None, 0).unchanged(), "no check");
    assert!(!reading(Some("a"), Some("a"), 8).unchanged(), "a week on");
}

#[tokio::test]
async fn what_a_routine_read_is_kept_until_its_run_fails_or_its_task_changes() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let id = user
        .create_cron("Order", "0 * * * *", "Tell me when it ships.")
        .await
        .unwrap();
    let routine: Uuid = id.parse().unwrap();
    let check = SourceCheck {
        tool: "GMAIL_FETCH_EMAILS".to_owned(),
        arguments: json!({"query": "order 12"}),
    };
    assert!(user.source_check(routine).await.unwrap().is_none());
    assert!(user.set_source_check(routine, Some(&check)).await.unwrap());
    user.source_seen(routine, "hash").await.unwrap();

    // A new handle on the store, as after a restart.
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let seen = async || user.source_check(routine).await.unwrap().unwrap().seen;
    let state = user.source_check(routine).await.unwrap().unwrap();
    assert_eq!(state.check, check);
    assert_eq!(state.seen.as_deref(), Some("hash"));
    assert!(state.run_at.is_some());

    let finish = async |run: &str, status: RunStatus| {
        user.record_cron_run_start(&id, run).await.unwrap();
        user.record_cron_run_finish(run, status.as_ref(), false, "")
            .await
            .unwrap();
    };
    finish("r1", RunStatus::Completed).await;
    assert_eq!(seen().await.as_deref(), Some("hash"));
    finish("r2", RunStatus::Failed).await;
    assert_eq!(seen().await, None);

    user.source_seen(routine, "hash").await.unwrap();
    let mut job = user.cron_job(routine).await.unwrap().unwrap();
    job.task = "Tell me when it arrives.".to_owned();
    store.upsert_cron_job(&job).await.unwrap();
    assert_eq!(seen().await, None);

    // Another user cannot set one, and an event routine has nothing to check.
    let bob = User::for_test(store.clone(), "bob");
    assert!(!bob.set_source_check(routine, None).await.unwrap());
    let event = user.create_cron("Mail", "event:mail", "Any mail.").await;
    let event: Uuid = event.unwrap().parse().unwrap();
    assert!(!user.set_source_check(event, Some(&check)).await.unwrap());
}

#[tokio::test]
async fn a_check_needs_a_connected_read_tool() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let check = SourceCheck {
        tool: "GMAIL_FETCH_EMAILS".to_owned(),
        arguments: json!({}),
    };
    let error = call(&user, &check).await.unwrap_err();
    assert!(error.to_string().contains("no connected app"));
}
