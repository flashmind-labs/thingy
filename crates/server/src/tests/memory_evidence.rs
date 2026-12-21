use super::*;
use crate::{
    protocol::MemorySource,
    store::{Fact, TestDb},
};

#[tokio::test]
async fn evidence_queries_are_grounded_read_only_and_share_a_budget() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let id = user
        .add_memory(Fact {
            content: "Ana uses the search filter from:example",
            category: None,
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();
    let rows = user.memories_by_ids(&[id]).await.unwrap();
    let batch = Arc::new(Batch::new(rows, vec![]).unwrap());
    let tools = lookups(user.clone(), &batch, false).await;
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name(), "search_related_memories");

    lock(&batch.state).lookups = READS - 1;
    let tool = |source| Lookup {
        user: user.clone(),
        batch: batch.clone(),
        source,
    };
    let slack = tool(Source::Connected(Feed::Slack));
    assert!(slack.apply(json!({"term":"Person"})).await.is_err());
    assert!(slack.apply(json!({"term":"from:example"})).await.is_err());
    assert!(slack.apply(json!({"term":"Ana","page":2})).await.is_err());
    assert_eq!(lock(&batch.state).lookups, READS - 1);
    let response = tool(Source::Memories)
        .apply(json!({"term":"Ana"}))
        .await
        .unwrap();
    assert!(response.contains("0 matches"));
    assert!(
        slack
            .apply(json!({"term":"Ana"}))
            .await
            .unwrap_err()
            .to_string()
            .contains("limit")
    );
    assert!(
        !serde_json::to_string(&lock(&batch.state).activity)
            .unwrap()
            .contains("Ana")
    );
}
