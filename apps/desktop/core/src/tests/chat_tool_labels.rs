use super::*;

#[test]
fn memory_results_name_their_action() {
    assert_eq!(action_label(MEMORY, "[]"), Some("Recalling memories"));
    assert_eq!(
        action_label(
            MEMORY,
            r#"[{"id":"m1","content":"Tea","replaced":"2026-01-01"}]"#
        ),
        Some("Checking a memory's history")
    );
    assert_eq!(
        action_label(MEMORY, r#"{"stored":true,"id":"m1","content":"Tea"}"#),
        Some("Remembering")
    );
    assert_eq!(
        action_label(MEMORY, r#"{"forgotten":1}"#),
        Some("Forgetting a memory")
    );
    assert_eq!(
        action_label(MEMORY, "No matching memories."),
        Some("Recalling memories")
    );
    assert_eq!(
        action_label(
            MEMORY,
            "- [m1] (fact, general, 2026-01-01 09:00, learned) Tea"
        ),
        Some("Recalling memories")
    );
    assert_eq!(
        action_label(
            MEMORY,
            "- [m1] (fact, general, 2026-01-01 09:00, learned) Tea\n  replaced: 2026-01-02T00:00:00Z"
        ),
        Some("Checking a memory's history")
    );
    assert_eq!(
        action_label(MEMORY, "Stored memory m1: Tea"),
        Some("Remembering")
    );
    assert_eq!(
        action_label(MEMORY, "Updated memory m1: Coffee"),
        Some("Updating a memory")
    );
    assert_eq!(
        action_label(MEMORY, "Forgot memory m1."),
        Some("Forgetting a memory")
    );
}

#[test]
fn background_and_skill_results_name_their_action() {
    assert_eq!(
        action_label(
            BACKGROUND,
            "Started agent w3. Its report comes back to this chat."
        ),
        Some("Starting an agent")
    );
    assert_eq!(action_label(BACKGROUND, "w3 finished:\nDone"), None);
    assert_eq!(
        action_label("skill", r#"{"name":"Padel","description":"","body":"Ask"}"#),
        Some("Loading a skill")
    );
    assert_eq!(
        action_label("skill", "# Padel\n\nAsk"),
        Some("Loading a skill")
    );
    assert_eq!(
        action_label("skill", "Created skill \"Padel\" (s1)."),
        Some("Saving a skill")
    );
    assert_eq!(
        action_label("skill", "Updated skill \"Padel\"."),
        Some("Updating a skill")
    );
    assert_eq!(
        action_label("habit", "Created habit \"Run\" (daily)."),
        Some("Creating a habit")
    );
    assert_eq!(
        action_label("habit", "Logged habit \"Run\" (1)."),
        Some("Logging a habit")
    );
    assert_eq!(
        action_label("habit", "Habits:\n- Run (daily) | streak: 2"),
        Some("Checking habits")
    );
    assert_eq!(
        action_label("habit", "Archived habit \"Run\"."),
        Some("Deleting a habit")
    );
}

#[test]
fn other_tools_and_failures_have_none() {
    assert_eq!(action_label("web_search", r#"{"stored":true}"#), None);
    assert_eq!(
        action_label(MEMORY, "memory store is not available here."),
        None
    );
}
