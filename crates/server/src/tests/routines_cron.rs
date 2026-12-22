use super::*;
use crate::store::TestDb;
use chrono::{TimeDelta, Utc};
use flashmind::{cron::JobSchedule, types::tool::ToolContext};
use std::time::Duration;

#[tokio::test]
async fn a_reminder_from_the_tools_wakes_the_scheduler() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let changed = store.crons_changed();
    let tools = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store, "user")));

    let at = Utc::now() + TimeDelta::minutes(1);
    tools
        .create_with_metadata(
            JobSchedule::Once(at),
            "ping".to_owned(),
            true,
            json!({"user_id": "user"}),
        )
        .await
        .expect("reminder saved");

    tokio::time::timeout(Duration::from_secs(1), changed.notified())
        .await
        .expect("saving a reminder notifies the scheduler");
}

#[tokio::test]
async fn no_tool_that_sets_up_routines_is_left() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let user = User::for_test(store.clone(), "user");
    let mut registry = ToolRegistry::new();
    register_tools(&mut registry, store, user, None, None);
    assert!(registry.contains("cron_create"));
    remove_changing_tools(&mut registry);

    for name in CHANGING_TOOLS {
        assert!(!registry.contains(name), "{name} is gone");
    }

    assert!(registry.contains("cron_list"), "reading routines stays");
}

#[tokio::test]
async fn a_local_reminder_time_is_read_in_the_users_timezone() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let user = User::for_test(store.clone(), "user");
    let mut registry = ToolRegistry::new();
    register_tools(&mut registry, store, user, None, Some("Asia/Singapore"));
    let tool = registry
        .get("schedule_once")
        .expect("schedule_once registered");

    let cancel = CancellationToken::new();
    let args = json!({"datetime": "2099-10-05T11:30:00", "task": "ping"});
    let result = tool
        .execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("tool runs");

    assert!(result.is_success(), "{}", result.output());
    assert!(
        result.output().contains("2099-10-05 03:30 UTC"),
        "{}",
        result.output()
    );
}

#[tokio::test]
async fn the_scheduler_never_brings_back_or_undoes_a_routine() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let tools = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store.clone(), "user")));
    let scheduler = CronRegistry::new(Arc::new(SchedulerStore {
        store: store.clone(),
    }));
    let job = tools
        .create_with_metadata(
            JobSchedule::Cron("*/15 * * * *".to_owned()),
            "Check whether Sam replied".to_owned(),
            false,
            json!({"user_id": "user", "label": "Sam"}),
        )
        .await
        .expect("routine saved");

    // The scheduler read the job, then the user renamed it while it ran.
    let mut ran = scheduler
        .get(job.id)
        .await
        .expect("job loads")
        .expect("job exists");
    let mut renamed = job.clone();
    renamed.metadata["label"] = json!("Sam's reply");
    tools.update(&renamed).await.expect("rename saved");
    ran.last_run = Some(Utc::now());
    scheduler.update(&ran).await.expect("run recorded");
    let now = store
        .cron_job(job.id, None)
        .await
        .expect("job loads")
        .expect("job exists");
    assert_eq!(now.metadata["label"], "Sam's reply");
    assert!(now.last_run.is_some());

    // The run ended its routine before the scheduler recorded it.
    let tool = EndRoutineTool::new(store.clone(), "user", job.id);
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .expect("tool runs");
    scheduler.update(&ran).await.expect("run recorded");
    assert!(
        store
            .cron_job(job.id, None)
            .await
            .expect("job loads")
            .is_none()
    );
}

#[tokio::test]
async fn a_routine_ends_itself_and_no_other() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let routine = |user: &str| {
        let tools = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store.clone(), user)));
        let user = user.to_owned();
        async move {
            tools
                .create_with_metadata(
                    JobSchedule::Cron("*/15 * * * *".to_owned()),
                    "Check whether Sam replied".to_owned(),
                    false,
                    json!({"user_id": user}),
                )
                .await
                .expect("routine saved")
        }
    };
    let running = routine("user").await;
    let other = routine("user").await;
    let theirs = routine("bob").await;
    let tool = EndRoutineTool::new(store.clone(), "user", running.id);

    // Naming another routine still ends only the one running.
    let cancel = CancellationToken::new();
    let args = json!({"id": other.id.to_string()});
    let result = tool
        .execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("tool runs");
    assert!(result.is_success(), "{}", result.output());

    let left: Vec<Uuid> = store
        .cron_jobs(None)
        .await
        .expect("jobs load")
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert!(!left.contains(&running.id));
    assert!(left.contains(&other.id));
    assert!(left.contains(&theirs.id));

    // A run bound to someone else's routine cannot end it.
    let foreign = EndRoutineTool::new(store.clone(), "user", theirs.id);
    foreign
        .execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .expect("tool runs");
    let theirs_left = store.cron_job(theirs.id, None).await.expect("job loads");
    assert!(theirs_left.is_some());
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .expect("valid rfc3339")
        .with_timezone(&Utc)
}

#[test]
fn missed_fire_catches_up_within_grace_window_and_skips_stale_or_fresh() {
    let madrid: Tz = "Europe/Madrid".parse().expect("valid tz");
    let daily = CronSchedule::parse("0 9 * * *").expect("daily cron");

    // Timezone switched from UTC to Europe/Madrid between 09:00 and 10:00 CET:
    // yesterday ran at 09:00 UTC, today's 09:00 CET (08:00 UTC) was missed 30 min ago.
    assert_eq!(
        missed_fire(
            &daily,
            madrid,
            utc("2026-12-21T09:00:00Z"),
            utc("2026-12-22T08:30:00Z"),
        ),
        Some(utc("2026-12-22T08:00:00Z"))
    );

    // Too close to the scheduled fire (< 60s): leave it to CronRunner.
    assert_eq!(
        missed_fire(
            &daily,
            madrid,
            utc("2026-12-21T08:00:00Z"),
            utc("2026-12-22T08:00:30Z"),
        ),
        None
    );

    // Already ran after today's fire: nothing missed.
    assert_eq!(
        missed_fire(
            &daily,
            madrid,
            utc("2026-12-22T08:00:01Z"),
            utc("2026-12-22T09:30:00Z"),
        ),
        None
    );

    // Past the 6h grace window (09:00 CET checked at 23:00 CET): skip until tomorrow.
    assert_eq!(
        missed_fire(
            &daily,
            madrid,
            utc("2026-12-21T08:00:00Z"),
            utc("2026-12-22T22:00:00Z"),
        ),
        None
    );

    // Multiple missed days: catches up once when the most recent fire is within 6h.
    assert_eq!(
        missed_fire(
            &daily,
            madrid,
            utc("2026-12-18T08:00:00Z"),
            utc("2026-12-22T10:00:00Z"),
        ),
        Some(utc("2026-12-22T08:00:00Z"))
    );

    // Frequent routine (every 2h): grace is capped at half the period (1h).
    let every_two_hours = CronSchedule::parse("0 */2 * * *").expect("2h cron");
    assert_eq!(
        missed_fire(
            &every_two_hours,
            UTC,
            utc("2026-12-22T08:00:00Z"),
            utc("2026-12-22T10:40:00Z"),
        ),
        Some(utc("2026-12-22T10:00:00Z"))
    );
    assert_eq!(
        missed_fire(
            &every_two_hours,
            UTC,
            utc("2026-12-22T08:00:00Z"),
            utc("2026-12-22T11:30:00Z"),
        ),
        None
    );

    // Created or resumed after today's fire: never catches up earlier fires.
    assert_eq!(
        missed_fire(
            &daily,
            madrid,
            utc("2026-12-22T09:30:00Z"),
            utc("2026-12-22T09:35:00Z"),
        ),
        None
    );
}

#[tokio::test]
async fn resuming_or_editing_schedule_advances_armed_at_but_renaming_does_not() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let user = User::for_test(store.clone(), "alice");
    let id = user
        .create_cron("Daily check", "0 9 * * *", "Check status")
        .await
        .expect("cron created");

    // Backdate created_at and armed_at to yesterday.
    let yesterday = Utc::now() - TimeDelta::hours(24);
    sqlx::query("UPDATE crons SET created_at = $2, armed_at = $2 WHERE id = $1")
        .bind(&id)
        .bind(yesterday)
        .execute(store.pool())
        .await
        .expect("backdated");

    // Renaming leaves armed_at untouched.
    user.update_cron_with_bot(&id, None, Some("Renamed check"), None, None)
        .await
        .expect("renamed");
    let armed = store
        .armed_recurring_cron_jobs()
        .await
        .expect("armed jobs loaded");
    assert_eq!(armed.len(), 1);
    assert!((armed[0].armed_at - yesterday).num_seconds().abs() < 2);

    // Pausing then resuming bumps armed_at to now so skipped fires are ignored.
    assert_eq!(user.toggle_cron(&id).await.expect("paused"), Some(false));
    assert!(
        store
            .armed_recurring_cron_jobs()
            .await
            .expect("armed jobs loaded")
            .is_empty()
    );
    let before_resume = Utc::now() - TimeDelta::seconds(1);
    assert_eq!(user.toggle_cron(&id).await.expect("resumed"), Some(true));
    let armed = store
        .armed_recurring_cron_jobs()
        .await
        .expect("armed jobs loaded");
    assert_eq!(armed.len(), 1);
    assert!(armed[0].armed_at >= before_resume);

    // Backdate again, then change schedule: armed_at advances.
    sqlx::query("UPDATE crons SET armed_at = $2 WHERE id = $1")
        .bind(&id)
        .bind(yesterday)
        .execute(store.pool())
        .await
        .expect("backdated again");
    let before_edit = Utc::now() - TimeDelta::seconds(1);
    user.update_cron_with_bot(&id, None, None, Some("0 10 * * *"), None)
        .await
        .expect("schedule updated");
    let armed = store
        .armed_recurring_cron_jobs()
        .await
        .expect("armed jobs loaded");
    assert!(armed[0].armed_at >= before_edit);
}
