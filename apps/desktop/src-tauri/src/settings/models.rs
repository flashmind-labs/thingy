//! The models the assistant runs on, which its owner may change, and when
//! the user's chats compact on their own.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use thingy_proto::{
    ApiError, CompactionSettings, Credits, GetCompactionSettings, GetProviderRouting,
    ListModelEndpoints, ModelEndpoint, ModelTest, ModelUse, OwnerModelChoices, OwnerModels,
    ProviderRouting, ProviderRoutingSettings, SetCompactionSettings, SetProviderRouting,
    UsageDetails,
};
use uuid::Uuid;

/// The assistant's models; `None` from a server too old to say.
#[tauri::command]
pub async fn owner_models(thingy: Service<'_>) -> Result<Option<OwnerModels>> {
    thingy.owner_models().await
}

/// What is left of the assistant's OpenRouter balance; `None` from a server too old to say.
#[tauri::command]
pub async fn credits(thingy: Service<'_>) -> Result<Option<Credits>> {
    thingy.credits().await
}

/// What the assistant's OpenRouter key spent, and the usage of chat
/// `session` when it is one; `None` from a server too old to say.
#[tauri::command]
pub async fn usage_details(
    thingy: Service<'_>,
    session: Option<String>,
) -> Result<Option<UsageDetails>> {
    let session = session.and_then(|id| Uuid::parse_str(&id).ok());
    thingy.usage_details(session).await
}

/// The OpenRouter models the owner may pick; `None` from a server too old to list them.
#[tauri::command]
pub async fn owner_model_choices(thingy: Service<'_>) -> Result<Option<OwnerModelChoices>> {
    thingy.owner_model_choices().await
}

/// Picks `model`, an OpenRouter id, for `kind` of turns; `None` goes back to
/// the server's own. A refused model says why in plain words.
#[tauri::command]
pub async fn set_owner_model(
    thingy: Service<'_>,
    kind: ModelUse,
    model: Option<String>,
) -> Result<OwnerModels> {
    thingy.set_owner_model(kind, model).await
}

/// Tries `model` with a one-token request on the server, which says how soon it answered
/// or why it failed.
#[tauri::command]
pub async fn test_owner_model(thingy: Service<'_>, model: String) -> Result<ModelTest> {
    thingy.test_owner_model(model).await
}

/// When the user's chats compact on their own; `None` from a server too old to say.
#[tauri::command]
pub async fn compaction_settings(thingy: Service<'_>) -> Result<Option<CompactionSettings>> {
    match thingy.call(GetCompactionSettings {}).await {
        Ok(settings) => Ok(Some(settings)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Saves when the user's chats compact on their own; the server answers with
/// what it saved, or says in plain words why it refused.
#[tauri::command]
pub async fn set_compaction_settings(
    thingy: Service<'_>,
    settings: CompactionSettings,
) -> Result<CompactionSettings> {
    match thingy.call(SetCompactionSettings { settings }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}

/// How the user's calls to the chat model pick OpenRouter's providers;
/// `None` from a server too old to say.
#[tauri::command]
pub async fn provider_routing(thingy: Service<'_>) -> Result<Option<ProviderRoutingSettings>> {
    match thingy.call(GetProviderRouting {}).await {
        Ok(settings) => Ok(Some(settings)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Saves the user's provider routing, or with none goes back to the
/// server's; the server answers with what it saved, or says why it refused.
#[tauri::command]
pub async fn set_provider_routing(
    thingy: Service<'_>,
    routing: Option<ProviderRouting>,
) -> Result<ProviderRoutingSettings> {
    match thingy.call(SetProviderRouting { routing }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}

/// The OpenRouter endpoints that serve the chat model.
#[tauri::command]
pub async fn model_endpoints(thingy: Service<'_>) -> Result<Vec<ModelEndpoint>> {
    match thingy.call(ListModelEndpoints {}).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}
