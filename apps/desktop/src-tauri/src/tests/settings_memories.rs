use super::*;
use thingy_proto::{ImprovementEvent, ImprovementStatus};

#[tokio::test]
async fn saved_progress_survives_relaunch_without_activity_or_other_accounts() {
    let path = std::env::temp_dir().join(format!("{}.json", Uuid::new_v4()));
    let views = Arc::new(ViewCache::load(path.clone(), "test"));
    let run = MemoryImprovement {
        id: Uuid::new_v4(),
        status: ImprovementStatus::Running,
        automatic: false,
        sources: false,
        source_reads: 0,
        source_unavailable: false,
        started: "2026-01-01T10:00:00Z".into(),
        updated: "2026-01-01T10:01:00Z".into(),
        total: 10,
        relations: 4,
        observations: 1,
        skipped: 0,
        batches: 1,
        activity: vec![ImprovementEvent {
            at: "2026-01-01T10:01:00Z".into(),
            message: "Saved relationship".into(),
            memory_id: Some("example".into()),
        }],
    };
    SavedProgress::save(&views, 1, vec![run]);
    views.flush();

    let reloaded = ViewCache::load(path, "test");
    let runs = SavedProgress::load(&reloaded, 1);
    assert_eq!(runs[0].relations, 4);
    assert!(runs[0].activity.is_empty());
    assert!(SavedProgress::load(&reloaded, 2).is_empty());
    reloaded.clear();
}
