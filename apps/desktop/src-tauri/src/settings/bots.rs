//! Custom bots: listing, creating, updating, and deleting bots.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use thingy_proto::{ApiError, Bot, CreateBot, DeleteBot, ListBots, UpdateBot};

/// Lists the user's custom bots; empty on servers older than bots support.
#[tauri::command]
pub async fn list_bots(thingy: Service<'_>) -> Result<Vec<Bot>> {
    match thingy.call(ListBots {}).await {
        Ok(bots) => Ok(bots),
        Err(e) if unknown_op(&e) => Ok(Vec::new()),
        Err(e) => Err(e),
    }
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
            })
            .await,
    )
}

#[tauri::command]
pub async fn delete_bot(thingy: Service<'_>, id: String) -> Result<()> {
    plain(thingy.call(DeleteBot { id }).await)
}

fn plain<T>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(
            "That bot is gone. It may have been deleted elsewhere.".into(),
        )),
        answer => answer,
    }
}
