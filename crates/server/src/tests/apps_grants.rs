use super::*;
use crate::{
    account::user::User,
    apps::permissions::{ApprovalPayload, Approved, ServerHints},
    protocol::PermissionLevel,
    routines::cron::ThingyCronStore,
    store::{AppPermissionRow, Store, TestDb},
};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{Duration, Utc};
use flashmind::{
    core::CancellationToken,
    cron::{CronRegistry, JobSchedule},
    types::tool::{Tool, ToolContext, ToolResult},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use uuid::Uuid;

const REPLY: &str = "GMAIL_REPLY_TO_THREAD";
const THREAD: &str = "18c2a9f0d4e5b6a7";

fn reply_spec() -> &'static Grantable {
    grantable(&ToolSlug::new(REPLY)).expect("Gmail replies can be granted")
}

fn ana_in_thread() -> Constraints {
    let exact = json!({"thread_id": THREAD});
    Constraints::new(
        reply_spec(),
        &["Ana@Example.com".to_owned()],
        exact.as_object().expect("an object"),
    )
    .expect("a grant Gmail replies can have")
}

fn reply(to: &str) -> Value {
    json!({"thread_id": THREAD, "recipient_email": to, "message_body": "Thanks, see you then."})
}

#[test]
fn arguments_cannot_widen_a_grant() {
    let spec = reply_spec();
    let grant = ana_in_thread();
    let widened = |key: &str, value: Value| {
        let mut args = reply("ana@example.com");
        args[key] = value;
        !grant.allow(spec, &args)
    };
    // More recipients, in any field or form.
    assert!(widened("bcc", json!(["sam@example.com"])));
    assert!(widened("cc", json!(["ana@example.com", "sam@example.com"])));
    assert!(widened("extra_recipients", json!(["sam@example.com"])));
    assert!(widened(
        "recipient_email",
        json!("ana@example.com, sam@example.com")
    ));
    assert!(widened(
        "recipient_email",
        json!("ana@example.com;sam@example.com")
    ));
    assert!(widened(
        "recipient_email",
        json!("ana@example.com <sam@example.com>")
    ));
    assert!(widened(
        "recipient_email",
        json!("Ana <ana@example.com> sam@example.com")
    ));
    assert!(widened("recipient_email", json!(["sam@example.com"])));
    // Arguments the grant says nothing about.
    assert!(widened(
        "attachment",
        json!({"name": "notes.pdf", "s3key": "x"})
    ));
    assert!(widened("from_email", json!("other@example.com")));
    assert!(widened("Thread_Id", json!(THREAD)));
    // The same recipient again is still only Ana.
    let mut args = reply("ana@example.com");
    args["extra_recipients"] = json!(["ANA@example.com"]);
    assert!(grant.allow(spec, &args));
}

/// Stands in for Gmail's reply tool, counting what it sends.
struct Reply(Arc<AtomicUsize>);

#[async_trait]
impl Tool for Reply {
    fn name(&self) -> &str {
        REPLY
    }
    fn description(&self) -> &str {
        "Reply in a thread."
    }
    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(ToolResult::success(
            ctx.tool_call_id,
            r#"{"successful": true}"#,
        ))
    }
}

struct Fixture {
    _db: TestDb,
    store: Store,
    user: Arc<User>,
    routine: Uuid,
    chat: Uuid,
    sent: Arc<AtomicUsize>,
}

async fn fixture() -> Fixture {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let user = User::for_test(store.clone(), "alice");
    user.save_app_permissions(&AppPermissionRow {
        app: "gmail".to_owned(),
        level: PermissionLevel::Ask {},
        allowed: Vec::new(),
    })
    .await
    .expect("saved rules");
    let routines = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store.clone(), "alice")));
    let routine = routines
        .create_with_metadata(
            JobSchedule::Cron("*/15 * * * *".to_owned()),
            "When Ana replies in the lunch thread, reply back".to_owned(),
            false,
            json!({"user_id": "alice", "label": "Reply to Ana"}),
        )
        .await
        .expect("routine saved");
    Fixture {
        _db: db,
        store,
        user,
        routine: routine.id,
        chat: Uuid::new_v4(),
        sent: Arc::new(AtomicUsize::new(0)),
    }
}

impl Fixture {
    /// Asks for the grant, checks the card, and allows it.
    async fn grant(&self) -> Uuid {
        let cancel = CancellationToken::new();
        let args = json!({
            "routine": self.routine.to_string(),
            "tool": REPLY,
            "recipients": ["ana@example.com"],
            "exact": {"thread_id": THREAD},
        });
        let before = self.user.live_grants().await.expect("grants").len();
        let asking = RequestGrantTool {
            user: self.user.clone(),
            approved: Approved::default(),
        };
        let asked = asking
            .execute(ToolContext::new("ask", args.clone(), None, &cancel))
            .await
            .expect("the tool runs");
        let payload = asked.payload().expect("the turn stops on a card");
        let card = &payload
            .as_any()
            .downcast_ref::<ApprovalPayload>()
            .expect("an approval card")
            .approval;
        let shown: Vec<(&str, &str)> = card
            .fields
            .iter()
            .map(|field| (field.label.as_str(), field.value.as_str()))
            .collect();
        assert_eq!(card.app, "Gmail");
        assert!(shown.contains(&("Routine", "Reply to Ana")), "{shown:?}");
        assert!(shown.contains(&("To", "ana@example.com only")), "{shown:?}");
        assert!(shown.contains(&("Only in", "this thread")), "{shown:?}");
        assert!(
            shown.contains(&("Allows", "1 reply each time it runs, without asking")),
            "{shown:?}"
        );
        assert!(
            shown.contains(&("Ends", "When the routine ends, or in 8 hours")),
            "{shown:?}"
        );
        // Asking saves nothing.
        let after = self.user.live_grants().await.expect("grants").len();
        assert_eq!(after, before);

        let allowed = RequestGrantTool {
            user: self.user.clone(),
            approved: Approved::of(REQUEST_GRANT, "ask", args.clone()),
        };
        let saved = allowed
            .execute(ToolContext::new("ask", args, None, &cancel))
            .await
            .expect("the tool runs");
        assert!(saved.is_success(), "{}", saved.output());
        let grants = self.user.live_grants().await.expect("grants");
        assert_eq!(grants.len(), 1);
        let lasts = grants[0].expires_at - Utc::now();
        assert!(
            lasts > Duration::hours(7) && lasts <= Duration::hours(8),
            "a grant lasts 8 hours by default: {lasts}"
        );
        grants[0].id
    }

    fn run(&self, run: &str) -> Arc<RoutineGrants> {
        Arc::new(RoutineGrants::new(
            self.user.clone(),
            self.routine,
            run,
            self.chat,
        ))
    }

    /// Calls the guarded reply tool; true when it ran without asking.
    async fn call(&self, grants: &Arc<RoutineGrants>, call_id: &str, args: Value) -> bool {
        let rules = self.user.app_rules().await.expect("rules");
        let tool = permissions::guard(
            vec![Arc::new(Reply(self.sent.clone()))],
            rules,
            Approved::default(),
            &HashSet::new(),
            &ServerHints::new(),
            Some(grants.clone()),
            None,
        )
        .pop()
        .expect("the reply tool");
        let before = self.sent.load(Ordering::SeqCst);
        let cancel = CancellationToken::new();
        let result = tool
            .execute(ToolContext::new(call_id, args, None, &cancel))
            .await
            .expect("the tool runs");
        let ran = self.sent.load(Ordering::SeqCst) > before;
        assert_eq!(ran, !result.is_interrupt(), "{}", result.output());
        ran
    }
}

#[tokio::test]
async fn a_grant_lets_one_call_through_per_run() {
    let fixture = fixture().await;
    fixture.grant().await;
    let mut notices = fixture.user.notifications.subscribe();

    let first = fixture.run("run-1");
    assert!(fixture.call(&first, "c1", reply("ana@example.com")).await);
    let notice = notices.try_recv().expect("the user is told").notice;
    assert_eq!(notice.session_id, fixture.chat.to_string());
    assert!(
        notice.body.contains("Thanks, see you then."),
        "{}",
        notice.body
    );
    assert!(notice.body.contains("ana@example.com"), "{}", notice.body);
    let used = first.take_used();
    assert_eq!(used.len(), 1);
    assert!(used[0].text.contains("Thanks, see you then."));

    // A second call in the same run asks.
    assert!(!fixture.call(&first, "c2", reply("ana@example.com")).await);
    assert!(first.take_used().is_empty());

    // The next run gets its own call.
    let second = fixture.run("run-2");
    assert!(fixture.call(&second, "c3", reply("ana@example.com")).await);
    let listed = listed(fixture.user.live_grants().await.expect("grants").remove(0));
    assert!(listed.last_used_at.is_some());
    assert_eq!(listed.app, "Gmail");
}

#[tokio::test]
async fn a_call_outside_the_grant_asks() {
    let fixture = fixture().await;
    fixture.grant().await;
    let run = fixture.run("run-1");
    assert!(!fixture.call(&run, "c1", reply("sam@example.com")).await);
    let mut other_thread = reply("ana@example.com");
    other_thread["thread_id"] = json!("other-thread");
    assert!(!fixture.call(&run, "c2", other_thread).await);
    let mut bcc = reply("ana@example.com");
    bcc["bcc"] = json!(["sam@example.com"]);
    assert!(!fixture.call(&run, "c3", bcc).await);
    // None of those used the run's call.
    assert!(fixture.call(&run, "c4", reply("ana@example.com")).await);
}

#[tokio::test]
async fn another_routine_or_user_has_no_grant() {
    let fixture = fixture().await;
    fixture.grant().await;
    let other_routine = Arc::new(RoutineGrants::new(
        fixture.user.clone(),
        Uuid::new_v4(),
        "run-1",
        fixture.chat,
    ));
    assert!(
        !fixture
            .call(&other_routine, "c1", reply("ana@example.com"))
            .await
    );
    let bob = User::for_test(fixture.store.clone(), "bob");
    let bobs = RoutineGrants::new(bob, fixture.routine, "run-1", fixture.chat);
    assert!(
        bobs.claim(REPLY, &reply("ana@example.com"), "c2")
            .await
            .is_none()
    );
}

#[tokio::test]
async fn a_revoked_grant_asks() {
    let fixture = fixture().await;
    let id = fixture.grant().await;
    assert!(fixture.user.revoke_grant(id).await.expect("revoked"));
    assert!(!fixture.user.revoke_grant(id).await.expect("runs"));
    assert!(
        !fixture
            .call(&fixture.run("run-1"), "c1", reply("ana@example.com"))
            .await
    );
    assert!(fixture.user.live_grants().await.expect("grants").is_empty());
}
