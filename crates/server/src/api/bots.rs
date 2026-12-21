//! Custom bots API handlers.

use super::{Reply, found};
use crate::{
    api::router::Cx,
    protocol::*,
    store::{BotTool, NewBot, UpdateBot as StoreUpdateBot},
};

pub(super) async fn list_bots(cx: Cx, _: ListBots) -> Reply<Vec<Bot>> {
    let rows = cx.user.list_bots().await?;
    Ok(rows.into_iter().map(|row| row.to_proto()).collect())
}

pub(super) async fn create_bot(cx: Cx, req: CreateBot) -> Reply<Bot> {
    if let Some(model) = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && cx.app.models.find(model).is_none()
    {
        return Err(ApiError::bad_request(format!("unknown model '{model}'")));
    }

    let builtin_tools =
        if req.builtin_tools.is_empty() && req.apps.is_empty() && req.mcp_servers.is_empty() {
            BotTool::DEFAULTS
                .iter()
                .map(|t| t.as_ref().to_owned())
                .collect()
        } else {
            req.builtin_tools
        };

    let row = cx
        .user
        .create_bot(NewBot {
            name: &req.name,
            description: &req.description,
            instructions: &req.instructions,
            avatar_color: req.avatar_color.as_deref(),
            model: req.model.as_deref(),
            apps: &req.apps,
            mcp_servers: &req.mcp_servers,
            builtin_tools: &builtin_tools,
        })
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;

    Ok(row.to_proto())
}

pub(super) async fn update_bot(cx: Cx, req: UpdateBot) -> Reply<Bot> {
    let model_owned = if req.clear_model {
        Some(None)
    } else if let Some(raw) = req.model.as_deref() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            Some(None)
        } else {
            if cx.app.models.find(trimmed).is_none() {
                return Err(ApiError::bad_request(format!("unknown model '{trimmed}'")));
            }
            Some(Some(trimmed.to_owned()))
        }
    } else {
        None
    };

    let updated = cx
        .user
        .update_bot(
            req.id.trim(),
            StoreUpdateBot {
                name: req.name.as_deref(),
                description: req.description.as_deref(),
                instructions: req.instructions.as_deref(),
                avatar_color: req.avatar_color.as_deref(),
                model: model_owned.as_ref().map(|opt| opt.as_deref()),
                apps: req.apps.as_deref(),
                mcp_servers: req.mcp_servers.as_deref(),
                builtin_tools: req.builtin_tools.as_deref(),
                enabled: req.enabled,
            },
        )
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;

    let Some(row) = updated else {
        return Err(ApiError::NotFound {});
    };

    Ok(row.to_proto())
}

pub(super) async fn delete_bot(cx: Cx, DeleteBot { id }: DeleteBot) -> Reply<()> {
    found(cx.user.delete_bot(id.trim()).await?)
}

#[cfg(test)]
#[path = "../tests/api_bots.rs"]
mod tests;
