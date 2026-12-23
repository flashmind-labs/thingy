use super::*;
use crate::store::TestDb;
use flashmind::core::CancellationToken;

async fn run(tool: &dyn Tool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap()
}

#[tokio::test]
async fn an_event_routine_is_made_only_on_a_topic_that_is_on() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let tool = EventRoutineTool { user: user.clone() };
    let args = |topic: &str| json!({"topic": topic, "label": "Mail", "task": "Mail from Ana."});

    assert!(run(&tool, args("mail")).await.is_success());
    let routines = user.event_routines().await.unwrap();
    assert_eq!(routines.len(), 1);
    assert_eq!(routines[0].topic, Topic::Mail);

    let off = run(&tool, args("github_other")).await;
    assert!(!off.is_success() && off.output().contains("event_topics"));
    assert!(!run(&tool, args("weather")).await.is_success());
    let mut extra = args("mail");
    extra["when"] = json!("now");
    assert!(!run(&tool, extra).await.is_success());
    assert_eq!(user.event_routines().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_check_that_cannot_be_read_is_not_set() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let id = user
        .create_cron("Order", "0 * * * *", "Tell me when it ships.")
        .await
        .unwrap();
    let tool = RoutineCheckTool { user: user.clone() };

    let failed = run(&tool, json!({"routine": id, "tool": "NOT_A_TOOL"})).await;
    assert!(!failed.is_success());
    assert!(!run(&tool, json!({"routine": "1"})).await.is_success());
    assert!(
        !run(&tool, json!({"routine": id, "arguments": {}}))
            .await
            .is_success()
    );
    assert!(run(&tool, json!({"routine": id})).await.is_success());
    let routine = id.parse().unwrap();
    assert!(user.source_check(routine).await.unwrap().is_none());
}
