use super::*;
use std::time::Duration;

fn fix(place: Option<&str>, updated_at: DateTime<Utc>) -> Location {
    Location {
        latitude: 35.69384,
        longitude: 139.70341,
        accuracy: 12.0,
        timezone: "Asia/Tokyo".into(),
        place: place.map(Into::into),
        updated_at,
    }
}

#[test]
fn location_line_gives_only_coordinates_and_age() {
    let now = Utc::now();
    let loc = fix(
        Some("Shinjuku, Tokyo, Japan"),
        now - Duration::from_secs(180),
    );
    assert_eq!(
        location_line(&loc, now),
        "Location: 35.6938 N, 139.7034 E (3 min ago)"
    );
}

#[test]
fn spoken_messages_get_voice_lines_and_drive_with_a_mac() {
    assert!(voice_lines(false, false, true).is_empty());
    assert_eq!(voice_lines(true, false, true), vec![SPOKEN]);
    assert_eq!(voice_lines(false, true, false), vec![SPOKEN, LIVE]);
    assert_eq!(voice_lines(false, true, true), vec![SPOKEN, LIVE, DRIVE]);
    assert!(DRIVE.contains("ask them first"));
}

fn sample_sections() -> StatefulSections {
    StatefulSections {
        client: Some("The user is writing from macOS.".to_owned()),
        apps: Some("Connected apps: Fastmail.".to_owned()),
        bots: Some("Custom bots available via call_bot:\n- Scout".to_owned()),
        shelf: Some("These apps' tools load on demand:\n- Notes (`mcp_notes`, 3 tools)".to_owned()),
        mcp_notes: Some("<mcp_instructions server=\"fastmail\" name=\"Fastmail\" source=\"server_author\">\n  Search first.\n</mcp_instructions>".to_owned()),
        skills: Some("## Skills\n- review".to_owned()),
        profile: Some("## Profile\nLikes short answers.".to_owned()),
    }
}

#[test]
fn context_deduplicates_unchanged_sections_across_turns() {
    let mut chat = Conversation::new();

    // Turn 1 emits all sections.
    let turn1 = assemble_context(
        &chat,
        vec!["Time: Monday 10:00 UTC".to_owned()],
        sample_sections(),
    )
    .expect("turn 1 context");
    assert!(turn1.content.contains("Time: Monday 10:00 UTC"));
    assert!(turn1.content.contains("The user is writing from macOS."));
    assert!(turn1.content.contains("Connected apps: Fastmail."));
    assert!(
        turn1
            .content
            .contains("Custom bots available via call_bot:")
    );
    assert!(turn1.content.contains("These apps' tools load on demand:"));
    assert!(turn1.content.contains("<mcp_instructions"));
    assert!(turn1.content.contains("## Skills"));
    assert!(turn1.content.contains("## Profile"));

    chat.add(turn1.into_entry());
    chat.add(ConversationEntry::user("hi"));
    // Non-context developer notes (like RESUMED) and recalled memories must not disrupt dedup.
    chat.add(ConversationEntry::system_message("Resuming turn."));
    chat.add(ConversationEntry::memory(
        "Relevant memory: coffee",
        "mem-1",
        0.9,
    ));

    // Turn 2 with identical sections emits only ephemeral time.
    let turn2 = assemble_context(
        &chat,
        vec!["Time: Monday 10:02 UTC".to_owned()],
        sample_sections(),
    )
    .expect("turn 2 context");
    assert_eq!(turn2.content, "Time: Monday 10:02 UTC");
    chat.add(turn2.into_entry());

    // Turn 3 with only profile changed emits time + updated profile only.
    let mut changed = sample_sections();
    changed.profile = Some("## Profile\nLikes very short answers.".to_owned());
    let turn3 = assemble_context(&chat, vec!["Time: Monday 10:05 UTC".to_owned()], changed)
        .expect("turn 3 context");
    assert!(turn3.content.contains("Time: Monday 10:05 UTC"));
    assert!(turn3.content.contains("Likes very short answers."));
    assert!(!turn3.content.contains("Connected apps:"));
    assert!(!turn3.content.contains("## Skills"));
    assert!(!turn3.content.contains("<mcp_instructions"));
}

#[test]
fn context_handles_cleared_sections_and_resets_after_compaction() {
    let mut chat = Conversation::new();

    let turn1 = assemble_context(
        &chat,
        vec!["Time: Monday 10:00 UTC".to_owned()],
        sample_sections(),
    )
    .expect("turn 1");
    chat.add(turn1.into_entry());

    // Clearing apps and bots emits explicit `none` updates.
    let mut cleared = sample_sections();
    cleared.apps = None;
    cleared.bots = None;
    let turn2 = assemble_context(&chat, vec!["Time: Monday 10:05 UTC".to_owned()], cleared)
        .expect("turn 2");
    assert!(
        turn2.content.contains("Connected apps: none."),
        "{}",
        turn2.content
    );
    assert!(
        turn2
            .content
            .contains("Custom bots available via call_bot: none."),
        "{}",
        turn2.content
    );
    chat.add(turn2.into_entry());

    // Compaction resets the baseline so the next turn re-emits all active sections.
    chat.add(ConversationEntry::summary("Earlier chat summary."));
    let after_compact = assemble_context(
        &chat,
        vec!["Time: Monday 11:00 UTC".to_owned()],
        sample_sections(),
    )
    .expect("post-compaction context");
    assert!(
        after_compact
            .content
            .contains("The user is writing from macOS.")
    );
    assert!(after_compact.content.contains("Connected apps: Fastmail."));
    assert!(after_compact.content.contains("## Profile"));
    assert!(after_compact.content.contains("<mcp_instructions"));
}
