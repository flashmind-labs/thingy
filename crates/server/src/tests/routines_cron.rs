use super::*;
use crate::store::TestDb;
use chrono::{TimeDelta, Utc};
use flashmind::{cron::JobSchedule, types::tool::ToolContext};
use std::time::Duration;

#[test]
fn a_job_that_runs_once_is_always_sent() {
    let job = |once| CronJob {
        id: Uuid::new_v4(),
        schedule: JobSchedule::Once(Utc::now()),
        task: "ping".to_owned(),
        enabled: true,
        once,
        metadata: json!({"user_id": "user"}),
        created_at: Utc::now(),
        last_run: None,
    };
    assert!(always_sent(&job(true)));
    assert!(!always_sent(&job(false)));
}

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
async fn a_routine_made_outside_a_chat_keeps_its_first_chat() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let tools = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store.clone(), "user")));
    let job = tools
        .create_with_metadata(
            JobSchedule::Cron("0 20 * * *".to_owned()),
            "evening digest".to_owned(),
            false,
            json!({"user_id": "user"}),
        )
        .await
        .expect("routine saved");

    let first = store
        .claim_cron_session(job.id, Uuid::new_v4())
        .await
        .expect("claim runs")
        .expect("routine exists");
    let second = store
        .claim_cron_session(job.id, Uuid::new_v4())
        .await
        .expect("claim runs");
    assert_eq!(second, Some(first));
    let jobs = store.cron_jobs(Some("user")).await.expect("jobs load");
    assert_eq!(jobs[0].metadata["session_id"], first.to_string());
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

#[tokio::test]
async fn each_routine_gets_its_own_chat_and_cron_list_reports_recent_runs() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let user = User::for_test(store.clone(), "user");
    user.set_timezone("Europe/Madrid")
        .await
        .expect("timezone saved");
    let mut registry = ToolRegistry::new();
    let current_chat = Uuid::new_v4().to_string();
    register_tools(
        &mut registry,
        store.clone(),
        user.clone(),
        Some(&current_chat),
        Some("Europe/Madrid"),
    );

    let cancel = CancellationToken::new();
    let create = registry.get("cron_create").expect("cron_create registered");
    let first = create
        .execute(ToolContext::new(
            "c1",
            json!({"schedule": "0 8 * * *", "task": "Check morning mail", "chat": "new"}),
            None,
            &cancel,
        ))
        .await
        .expect("first create runs");
    assert!(first.is_success(), "{}", first.output());
    let second = create
        .execute(ToolContext::new(
            "c2",
            json!({"schedule": "0 18 * * *", "task": "Check evening mail", "chat": "new"}),
            None,
            &cancel,
        ))
        .await
        .expect("second create runs");
    assert!(second.is_success(), "{}", second.output());
    let attached = create
        .execute(ToolContext::new(
            "c2b",
            json!({"schedule": "0 * * * *", "task": "Check upload progress"}),
            None,
            &cancel,
        ))
        .await
        .expect("attached create runs");
    assert!(attached.is_success(), "{}", attached.output());

    let invalid = create
        .execute(ToolContext::new(
            "c2c",
            json!({"schedule": "0 * * * *", "task": "Bad target", "chat": "other"}),
            None,
            &cancel,
        ))
        .await
        .expect("invalid target handled");
    assert!(!invalid.is_success());

    let unknown = create
        .execute(ToolContext::new(
            "c2d",
            json!({"schedule": "0 * * * *", "task": "Bad field", "extra": true}),
            None,
            &cancel,
        ))
        .await
        .expect("unknown field handled");
    assert!(!unknown.is_success());

    let crons = user.list_crons().await.expect("crons load");
    assert_eq!(crons.len(), 3);
    let morning = crons
        .iter()
        .find(|c| c.prompt == "Check morning mail")
        .expect("morning routine found");
    let evening = crons
        .iter()
        .find(|c| c.prompt == "Check evening mail")
        .expect("evening routine found");
    let upload = crons
        .iter()
        .find(|c| c.prompt == "Check upload progress")
        .expect("upload routine found");
    assert_ne!(morning.chat_id.as_deref(), Some(current_chat.as_str()));
    assert_ne!(evening.chat_id.as_deref(), Some(current_chat.as_str()));
    assert_ne!(morning.chat_id, evening.chat_id);
    assert_eq!(upload.chat_id.as_deref(), Some(current_chat.as_str()));

    let target = morning;
    user.record_cron_run_start(&target.id, "run-1")
        .await
        .expect("start recorded");
    user.record_cron_run_finish("run-1", "completed", false, "No urgent emails found.")
        .await
        .expect("finish recorded");

    let list = registry.get("cron_list").expect("cron_list registered");
    let listed = list
        .execute(ToolContext::new("c3", json!({}), None, &cancel))
        .await
        .expect("cron_list runs");
    assert!(listed.is_success(), "{}", listed.output());
    let output = listed.output();
    assert!(output.starts_with("Timezone: Europe/Madrid"), "{output}");
    assert!(output.contains(&format!("(`{}`)", target.id)), "{output}");
    assert!(
        output.contains(&format!(
            "chat_id: `{}`",
            target.chat_id.as_deref().unwrap()
        )),
        "{output}"
    );
    assert!(output.contains("next_run: "), "{output}");
    assert!(
        output.contains("completed, notified: false, finished: "),
        "{output}"
    );
    assert!(output.contains("No urgent emails found."), "{output}");
}

#[tokio::test]
async fn schedule_once_defaults_to_current_chat_and_supports_new_chat() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let user = User::for_test(store.clone(), "user");
    let current_chat = Uuid::new_v4().to_string();
    let mut registry = ToolRegistry::new();
    register_tools(
        &mut registry,
        store,
        user.clone(),
        Some(&current_chat),
        Some("UTC"),
    );

    let cancel = CancellationToken::new();
    let once = registry
        .get("schedule_once")
        .expect("schedule_once registered");
    let attached = once
        .execute(ToolContext::new(
            "o1",
            json!({"datetime": "2099-10-05T11:30:00", "task": "Check upload again"}),
            None,
            &cancel,
        ))
        .await
        .expect("attached schedule_once runs");
    assert!(attached.is_success(), "{}", attached.output());

    let separate = once
        .execute(ToolContext::new(
            "o2",
            json!({"datetime": "2099-10-05T12:30:00", "task": "Call dentist", "chat": "new"}),
            None,
            &cancel,
        ))
        .await
        .expect("separate schedule_once runs");
    assert!(separate.is_success(), "{}", separate.output());

    let crons = user.list_crons().await.expect("crons load");
    let attached_cron = crons
        .iter()
        .find(|c| c.prompt == "Check upload again")
        .expect("attached reminder found");
    let separate_cron = crons
        .iter()
        .find(|c| c.prompt == "Call dentist")
        .expect("separate reminder found");
    assert_eq!(
        attached_cron.chat_id.as_deref(),
        Some(current_chat.as_str())
    );
    assert_ne!(
        separate_cron.chat_id.as_deref(),
        Some(current_chat.as_str())
    );
    assert!(separate_cron.chat_id.is_some());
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
