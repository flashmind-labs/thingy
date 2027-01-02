//! The schema: every migration in order, applied on start.

use super::{backfill, saved_cards};
use anyhow::Result;
use sqlx::PgPool;
use sqlx_core::migrate::{Migration, MigrationType, Migrator};
use std::borrow::Cow;

/// One row of [`MIGRATIONS`]: its version, its name and the text of its file.
macro_rules! migration {
    ($version:literal, $name:literal, $file:literal) => {
        (
            $version,
            $name,
            include_str!(concat!("../../migrations/", $file, ".sql")),
        )
    };
}

/// The schema, oldest first; embedded by hand since `sqlx::migrate!` clashes with flashmind's rusqlite.
pub(super) const MIGRATIONS: &[(i64, &str, &str)] = &[
    migration!(1, "init", "0001_init"),
    migration!(2, "users", "0002_users"),
    migration!(3, "accounts", "0003_accounts"),
    migration!(4, "cron_sessions", "0004_cron_sessions"),
    migration!(5, "app_permissions", "0005_app_permissions"),
    migration!(6, "drop_unused", "0006_drop_unused"),
    migration!(7, "user_model", "0007_user_model"),
    migration!(8, "digest", "0008_digest"),
    migration!(9, "turn_models", "0009_turn_models"),
    migration!(10, "drop_notifications", "0010_drop_notifications"),
    migration!(11, "user_thinking", "0011_user_thinking"),
    migration!(12, "token_usage", "0012_token_usage"),
    migration!(13, "auto_model", "0013_auto_model"),
    migration!(14, "actions", "0014_actions"),
    migration!(15, "account_keys", "0015_account_keys"),
    migration!(16, "user_keys", "0016_user_keys"),
    migration!(17, "shares", "0017_shares"),
    migration!(18, "user_timezone", "0018_user_timezone"),
    migration!(19, "groups", "0019_groups"),
    migration!(20, "group member names", "0020_group_member_names"),
    migration!(21, "group invite codes", "0021_group_invite_codes"),
    migration!(22, "profile", "0022_profile"),
    migration!(23, "group pins", "0023_group_pins"),
    migration!(24, "group shared apps", "0024_group_shared_apps"),
    migration!(25, "files", "0025_files"),
    migration!(26, "group reminders", "0026_group_reminders"),
    migration!(27, "places", "0027_places"),
    migration!(28, "pictures", "0028_pictures"),
    migration!(29, "messages", "0029_messages"),
    migration!(30, "drop transcripts", "0030_drop_transcripts"),
    migration!(31, "skills", "0031_skills"),
    migration!(32, "place once", "0032_place_once"),
    migration!(33, "agents", "0033_agents"),
    migration!(34, "account invites", "0034_account_invites"),
    migration!(35, "cron agents", "0035_cron_agents"),
    migration!(36, "usage agents", "0036_usage_agents"),
    migration!(37, "route cards", "0037_route_cards"),
    migration!(38, "custom mcp", "0038_custom_mcp"),
    migration!(39, "run prompts", "0039_run_prompts"),
    migration!(40, "attachments", "0040_attachments"),
    migration!(41, "mcp tools", "0041_mcp_tools"),
    migration!(42, "push service", "0042_push_service"),
    migration!(43, "research", "0043_research"),
    migration!(44, "nodes", "0044_nodes"),
    migration!(45, "memory curation scopes", "0045_memory_curation_scopes"),
    migration!(46, "events", "0046_events"),
    migration!(47, "event triage", "0047_event_triage"),
    migration!(48, "spoken turns", "0048_spoken_turns"),
    migration!(49, "event state time", "0049_event_state_at"),
    migration!(50, "grants", "0050_grants"),
    migration!(51, "tool descriptions", "0051_tool_descriptions"),
    migration!(52, "watchers", "0052_watchers"),
    migration!(53, "turn sources", "0053_turn_sources"),
    migration!(55, "project_sync", "0055_project_sync"),
    migration!(56, "node tokens", "0056_node_tokens"),
    migration!(58, "credentials", "0058_credentials"),
    migration!(59, "auto model set", "0059_auto_model_set"),
    migration!(60, "projects", "0060_projects"),
    migration!(61, "project imports", "0061_project_imports"),
    migration!(62, "checkout checks", "0062_checkout_checks"),
    migration!(63, "github accounts", "0063_github_accounts"),
    migration!(64, "project issues", "0064_project_issues"),
    migration!(65, "projects on top", "0065_projects_on_top"),
    migration!(66, "instructions", "0066_instructions"),
    migration!(67, "terminals", "0067_terminals"),
    migration!(68, "branch reviews", "0068_branch_reviews"),
    migration!(69, "chat allows", "0069_chat_allows"),
    migration!(70, "thread chats", "0070_thread_chats"),
    migration!(71, "review worktrees", "0071_review_worktrees"),
    migration!(72, "agent images", "0072_agent_images"),
    migration!(73, "project groups", "0073_project_groups"),
    migration!(74, "drop agent images", "0074_drop_agent_images"),
    migration!(75, "imported projects", "0075_imported_projects"),
    migration!(76, "harness_settings", "0076_harness_settings"),
    migration!(77, "paused syncs", "0077_paused_syncs"),
    migration!(78, "terminal ptys", "0078_terminal_ptys"),
    migration!(79, "agent images again", "0079_agent_images"),
    migration!(80, "agent usage", "0080_agent_usage"),
    migration!(81, "import forks", "0081_import_forks"),
    migration!(82, "agent session usage", "0082_agent_session_usage"),
    migration!(83, "update chats", "0083_update_chats"),
    migration!(86, "agent spend billing", "0086_agent_spend_billing"),
    migration!(92, "project webhooks", "0092_project_webhooks"),
    migration!(97, "flsh settings", "0097_flsh_settings"),
    migration!(98, "agent session starts", "0098_agent_session_starts"),
    migration!(99, "node traffic", "0099_node_traffic"),
    migration!(100, "logins", "0100_logins"),
    migration!(101, "chat alerts", "0101_chat_alerts"),
    migration!(102, "app notices", "0102_app_notices"),
    migration!(103, "approval field items", "0103_approval_field_items"),
    migration!(104, "turn thoughts", "0104_turn_thoughts"),
    migration!(105, "profile attempts", "0105_profile_attempts"),
    migration!(106, "run resume", "0106_run_resume"),
    migration!(107, "speaking languages", "0107_speaking_languages"),
    migration!(108, "memory watermark", "0108_memory_watermark"),
    migration!(109, "approval field emails", "0109_approval_field_emails"),
    migration!(110, "tool arguments", "0110_tool_arguments"),
    migration!(111, "mcp token", "0111_mcp_token"),
    migration!(112, "mcp tools off and icon", "0112_mcp_tools_off_and_icon"),
    migration!(113, "mcp transport", "0113_mcp_transport"),
    migration!(114, "compaction settings", "0114_compaction_settings"),
    migration!(115, "shown cards", "0115_shown_cards"),
    migration!(116, "chat usage", "0116_chat_usage"),
    migration!(117, "model calls", "0117_model_calls"),
    migration!(118, "provider routing", "0118_provider_routing"),
    migration!(119, "embedding models", "0119_embedding_models"),
    migration!(120, "retired skills", "0120_retired_skills"),
    migration!(121, "run checkpoints", "0121_run_checkpoints"),
    migration!(122, "model call jobs", "0122_model_call_jobs"),
    migration!(123, "secrets", "0123_secrets"),
    migration!(124, "secret allows", "0124_secret_allows"),
    migration!(125, "chat title routine", "0125_chat_title_routine"),
    migration!(126, "memory improvements", "0126_memory_improvements"),
    migration!(127, "routine label source", "0127_routine_label_source"),
    migration!(128, "approval arguments", "0128_approval_arguments"),
    migration!(129, "webhooks", "0129_webhooks"),
    migration!(130, "routine chats", "0130_routine_chats"),
    migration!(131, "tool call search", "0131_tool_call_search"),
    migration!(132, "bots", "0132_bots"),
    migration!(133, "user integrations", "0133_user_integrations"),
    migration!(134, "dashboards", "0134_dashboards"),
    migration!(135, "user profile", "0135_user_profile"),
    migration!(136, "cron armed at", "0136_cron_armed_at"),
    migration!(
        137,
        "profile curation activity",
        "0137_profile_curation_activity"
    ),
    migration!(139, "chat title settled", "0139_chat_title_settled"),
    migration!(140, "dashboard folders", "0140_dashboard_folders"),
    migration!(141, "chat_archive", "0141_chat_archive"),
    migration!(142, "custom instructions", "0142_custom_instructions"),
    migration!(143, "agent metrics", "0143_agent_metrics"),
    migration!(144, "chat_unread", "0144_chat_unread"),
    migration!(145, "documents", "0145_documents"),
    migration!(146, "event driven agents", "0146_event_driven_agents"),
    migration!(147, "mail thread chats", "0147_mail_thread_chats"),
    migration!(148, "run pickups", "0148_run_pickups"),
    migration!(149, "routine waits", "0149_routine_waits"),
    migration!(150, "model privacy", "0150_model_privacy"),
    migration!(151, "highlights", "0151_highlights"),
    migration!(153, "routine starts fresh", "0153_routine_starts_fresh"),
    migration!(154, "listeners", "0154_listeners"),
    migration!(155, "wake tokens", "0155_wake_tokens"),
    migration!(158, "all thinking levels", "0158_all_thinking_levels"),
    migration!(159, "members", "0159_members"),
    migration!(162, "compaction cap", "0162_compaction_cap"),
    migration!(163, "compaction half window", "0163_compaction_half_window"),
    migration!(164, "chat shares", "0164_chat_shares"),
    migration!(165, "read shared", "0165_read_shared"),
    migration!(166, "chat picks", "0166_chat_picks"),
    migration!(167, "webhook calls", "0167_webhook_calls"),
    migration!(168, "message mentions", "0168_message_mentions"),
    migration!(169, "webhook call payload", "0169_webhook_call_payload"),
    migration!(170, "pin order", "0170_pin_order"),
    migration!(171, "bot memory and routine threads", "0171_bot_memory"),
    migration!(172, "chat drafts", "0172_chat_drafts"),
    migration!(173, "drop webhook chat", "0173_drop_webhook_chat"),
    migration!(174, "recall sensitivity", "0174_recall_sensitivity"),
    migration!(175, "memory backends", "0175_memory_backends"),
    migration!(176, "webhook posts", "0176_webhook_posts"),
    migration!(177, "run subagents", "0177_run_subagents"),
    migration!(178, "studio image edits", "0178_studio_image_edits"),
    migration!(
        179,
        "hindsight memory backend",
        "0179_hindsight_memory_backend"
    ),
];

/// The last migration before the transcript backfill runs.
pub(super) const BEFORE_BACKFILL: i64 = 29;

/// The migrations up to `last`.
pub(super) fn migrator(last: i64) -> Migrator {
    let migrations = MIGRATIONS
        .iter()
        .filter(|&&(version, ..)| version <= last)
        .map(|&(version, description, sql)| {
            Migration::new(
                version,
                Cow::Borrowed(description),
                MigrationType::Simple,
                Cow::Borrowed(sql),
                false,
            )
        })
        .collect();
    Migrator {
        migrations: Cow::Owned(migrations),
        // A database already past `last` has migrations this one leaves out.
        ignore_missing: true,
        ..Migrator::DEFAULT
    }
}

/// Brings the schema on `pool` up to date.
pub(super) async fn migrate(pool: &PgPool) -> Result<()> {
    migrator(BEFORE_BACKFILL).run(pool).await?;
    backfill::run(pool).await?;
    migrator(i64::MAX).run(pool).await?;

    // Old cards stay as they were when this fails, so the server still starts.
    if let Err(error) = saved_cards::run(pool).await {
        log::warn!("refreshing saved approval cards: {error:#}");
    }

    Ok(())
}
