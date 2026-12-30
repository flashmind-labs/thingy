//! Custom bots: listing, creating, updating, and deleting bots.

use crate::{
    error::{Result, known, plain},
    thingy::Service,
};
use thingy_proto::{Bot, CreateBot, DeleteBot, ListBots, UpdateBot};

/// Lists the user's custom bots; empty on servers older than bots support.
#[tauri::command]
pub async fn list_bots(thingy: Service<'_>) -> Result<Vec<Bot>> {
    Ok(known(thingy.call(ListBots {}).await)?.unwrap_or_default())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn create_bot(
    thingy: Service<'_>,
    name: String,
    description: String,
    instructions: String,
    avatar_color: Option<String>,
    model: Option<String>,
    apps: Vec<String>,
    mcp_servers: Vec<String>,
    builtin_tools: Vec<String>,
) -> Result<Bot> {
    plain(
        thingy
            .call(CreateBot {
                name,
                description,
                instructions,
                avatar_color,
                model,
                apps,
                mcp_servers,
                builtin_tools,
            })
            .await,
        "bot",
    )
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn update_bot(
    thingy: Service<'_>,
    id: String,
    name: Option<String>,
    description: Option<String>,
    instructions: Option<String>,
    avatar_color: Option<String>,
    model: Option<String>,
    clear_model: bool,
    apps: Option<Vec<String>>,
    mcp_servers: Option<Vec<String>>,
    builtin_tools: Option<Vec<String>>,
    enabled: Option<bool>,
    memory_edit: Option<thingy_proto::BotMemoryEdit>,
) -> Result<Bot> {
    plain(
        thingy
            .call(UpdateBot {
                id,
                name,
                description,
                instructions,
                avatar_color,
                model,
                clear_model,
                apps,
                mcp_servers,
                builtin_tools,
                enabled,
                memory_edit,
            })
            .await,
        "bot",
    )
}

#[tauri::command]
pub async fn delete_bot(thingy: Service<'_>, id: String) -> Result<()> {
    plain(thingy.call(DeleteBot { id }).await, "bot")
}
