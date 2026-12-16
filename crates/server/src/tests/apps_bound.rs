use super::*;
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

/// A tool that notes how many of its calls run at once.
struct Counting {
    running: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Counting {
    fn name(&self) -> &str {
        "OUTLOOK_MOVE_MESSAGE"
    }

    fn description(&self) -> &str {
        "moves"
    }

    fn parameters(&self) -> Value {
        Value::Null
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(20)).await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        Ok(ToolResult::success(ctx.tool_call_id, "moved"))
    }
}

#[tokio::test]
async fn a_turns_app_calls_run_a_few_at_a_time_and_all_finish() {
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let tools = wrap(vec![Arc::new(Counting {
        running: running.clone(),
        most: most.clone(),
    })]);
    let tool = tools[0].clone();
    let token = tokio_util::sync::CancellationToken::new();
    let ids: Vec<String> = (0..22).map(|n| format!("call{n}")).collect();
    let results = futures::future::join_all(ids.iter().map(|id| {
        let tool = tool.clone();
        let token = &token;
        async move {
            tool.execute(ToolContext::new(id, Value::Null, None, token))
                .await
                .unwrap()
        }
    }))
    .await;

    assert_eq!(results.len(), 22);
    assert!(results.iter().all(|result| result.output() == "moved"));
    assert_eq!(most.load(Ordering::SeqCst), AT_ONCE);
}
