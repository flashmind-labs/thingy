use crate::{
    account::user::UserKey,
    store::{TestDb, test_chat},
};
use chrono::Utc;
use flashmind::cron::{CronJob, JobSchedule};
use serde_json::json;
use uuid::Uuid;

fn job(metadata: serde_json::Value) -> CronJob {
    CronJob {
        id: Uuid::new_v4(),
        schedule: JobSchedule::Cron("0 9 * * *".to_owned()),
        task: "Check-out at 11".to_owned(),
        enabled: true,
        once: false,
        metadata,
        created_at: Utc::now(),
        last_run: None,
    }
}

#[tokio::test]
async fn reminders_left_from_group_chats_never_run_or_list() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let alice = UserKey::for_test("alice");
    let g1 = test_chat("g1");
    let own = job(json!({"user_id": "alice", "label": "Own"}));
    store.upsert_cron_job(&own).await.expect("routine saved");
    let left = Uuid::new_v4();
    sqlx::query("INSERT INTO chats (id, kind, title) VALUES ($1, 'group', 'Trip')")
        .bind(g1)
        .execute(store.pool())
        .await
        .expect("group chat made");
    sqlx::query(
        "INSERT INTO crons (user_id, id, label, prompt, schedule, group_id)
         VALUES ('alice', $1, 'Trip', 'Check-out at 11', '0 9 * * *', $2)",
    )
    .bind(left.to_string())
    .bind(g1)
    .execute(store.pool())
    .await
    .expect("reminder saved");

    let mine = store.cron_jobs(Some("alice")).await.expect("jobs load");
    assert_eq!(mine.iter().map(|j| j.id).collect::<Vec<_>>(), [own.id]);
    let all = store.cron_jobs(None).await.expect("jobs load");
    assert_eq!(all.iter().map(|j| j.id).collect::<Vec<_>>(), [own.id]);
    assert!(
        store
            .cron_job(left, None)
            .await
            .expect("job loads")
            .is_none()
    );
    assert_eq!(
        store.list_crons(&alice).await.expect("routines load").len(),
        1
    );
    assert!(
        !store
            .delete_cron(&alice, &left.to_string())
            .await
            .expect("delete runs")
    );
}
