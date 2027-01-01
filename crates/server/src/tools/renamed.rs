//! Tools that got a new name. Saved chats and calls that wait for the user hold the old names, and
//! released apps watch for some of them.

use crate::protocol::RunEvent;
use flashmind::core::{Conversation, EntryKind};

/// Each old name with the tool's name now.
const RENAMED: &[(&str, &str)] = &[
    ("list_mcp_servers", "mcp_list"),
    ("add_mcp_server", "mcp_add"),
    ("remove_mcp_server", "mcp_remove"),
    ("set_mcp_server_icon", "mcp_set_icon"),
    ("set_mcp_proxy", "mcp_set_proxy"),
    ("list_webhooks", "webhook_list"),
    ("create_webhook", "webhook_create"),
    ("update_webhook", "webhook_update"),
    ("delete_webhook", "webhook_delete"),
    ("set_public_url", "webhook_set_public_url"),
    ("verify_public_url", "webhook_verify_public_url"),
    ("list_app_triggers", "trigger_list"),
    ("create_app_trigger", "trigger_create"),
    ("delete_app_trigger", "trigger_delete"),
    ("list_bots", "bot_list"),
    ("create_bot", "bot_create"),
    ("update_bot", "bot_update"),
    ("delete_bot", "bot_delete"),
    ("call_bot", "bot_call"),
    ("save_dashboard", "dashboard_save"),
    ("list_dashboards", "dashboard_list"),
    ("delete_dashboard", "dashboard_delete"),
    ("index_document", "document_index"),
    ("search_documents", "document_search"),
    ("read_document", "document_read"),
    ("forget_document", "document_forget"),
    ("hold_events", "event_hold"),
    ("recent_events", "event_recent"),
];

/// The tools whose results released apps refresh their bots and dashboards on, by old name.
const WATCHED: &[&str] = &[
    "create_bot",
    "update_bot",
    "delete_bot",
    "save_dashboard",
    "delete_dashboard",
];

/// Gives the calls of a saved chat the names their tools have now, so the model sees only tools
/// it has and a call that waited for the user still runs.
pub(crate) fn update_calls(conversation: &mut Conversation) {
    for entry in conversation.entries_mut() {
        let EntryKind::Assistant {
            tool_calls: Some(calls),
            ..
        } = &mut entry.kind
        else {
            continue;
        };

        for call in calls {
            if let Some((_, now)) = RENAMED.iter().find(|(old, _)| *old == call.name) {
                call.name = (*now).to_owned();
            }
        }
    }
}

/// `event` as apps read it: the result of a tool they watch keeps the tool's old name,
/// and `image_edit` events project as `image_gen` so released apps draw picture cards live.
pub(crate) fn for_apps(mut event: RunEvent) -> RunEvent {
    match &mut event {
        RunEvent::ToolStarted { name, .. } if name == super::media::EDIT => {
            *name = super::media::IMAGE.to_owned();
        }
        RunEvent::ToolResult { name, .. } if name == super::media::EDIT => {
            *name = super::media::IMAGE.to_owned();
        }
        RunEvent::ToolResult { name, .. } => {
            if let Some((old, _)) = RENAMED
                .iter()
                .find(|(old, now)| *now == name.as_str() && WATCHED.contains(old))
            {
                *name = (*old).to_owned();
            }
        }
        _ => {}
    }

    event
}

#[cfg(test)]
#[path = "../tests/tools_renamed.rs"]
mod tests;
