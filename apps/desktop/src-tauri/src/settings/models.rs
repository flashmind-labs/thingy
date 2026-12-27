//! The models the assistant runs on, which its owner may change, when the
//! user's chats compact on their own, and the model their memories are embedded with.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use thingy_proto::{
    ApiError, CompactionSettings, Credits, EmbeddingSettings, FirecrawlIntegration,
    GetCompactionSettings, GetEmbeddingSettings, GetModelPrivacy, GetProviderRouting,
    ListModelEndpoints, ListRoutedModels, ModelEndpoint, ModelPrivacy, ModelProviderAuth,
    ModelTest, ModelUse, OwnerModelChoices, OwnerModels, ProviderAuthStatus, ProviderRouting,
    ProviderRoutingSettings, ReasoningLevel, RetryEmbeddingMove, RoutedModels, ServerKeysStatus,
    ServerServiceKey, SetCompactionSettings, SetEmbeddingModel, SetModelPrivacy,
    SetProviderRouting, UsageDetails, VoiceJob, VoiceModels,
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

/// Picks how long the job `kind` thinks; `None` goes back to its default.
#[tauri::command]
pub async fn set_job_thinking(
    thingy: Service<'_>,
    kind: ModelUse,
    thinking: Option<ReasoningLevel>,
) -> Result<OwnerModels> {
    thingy.set_job_thinking(kind, thinking).await
}

/// Tries `model` with a tiny probe request on the server, which says how soon it answered
/// or why it failed.
#[tauri::command]
pub async fn test_owner_model(
    thingy: Service<'_>,
    model: String,
    kind: Option<ModelUse>,
) -> Result<ModelTest> {
    thingy.test_owner_model(model, kind).await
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

/// Every model the server calls for the user, by job, with the hosts of
/// the last 24 hours; `None` from a server too old to say.
#[tauri::command]
pub async fn routed_models(thingy: Service<'_>) -> Result<Option<RoutedModels>> {
    match thingy.call(ListRoutedModels {}).await {
        Ok(models) => Ok(Some(models)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// How the user's calls to `model` (the chat model with none) pick
/// OpenRouter's providers; `None` from a server too old to say.
#[tauri::command]
pub async fn provider_routing(
    thingy: Service<'_>,
    model: Option<String>,
) -> Result<Option<ProviderRoutingSettings>> {
    match thingy.call(GetProviderRouting { model }).await {
        Ok(settings) => Ok(Some(settings)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(e) => Err(e),
    }
}

/// Saves the user's routing of `model`, or with none goes back to the
/// server's; the server answers with what it saved, or says why it refused.
#[tauri::command]
pub async fn set_provider_routing(
    thingy: Service<'_>,
    model: Option<String>,
    routing: Option<ProviderRouting>,
) -> Result<ProviderRoutingSettings> {
    match thingy.call(SetProviderRouting { routing, model }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}

/// What the user asks of every OpenRouter provider; `None` from a server too
/// old to say.
#[tauri::command]
pub async fn model_privacy(thingy: Service<'_>) -> Result<Option<ModelPrivacy>> {
    match thingy.call(GetModelPrivacy {}).await {
        Ok(privacy) => Ok(Some(privacy)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Saves what the user asks of every OpenRouter provider; the server answers
/// with what it saved.
#[tauri::command]
pub async fn set_model_privacy(thingy: Service<'_>, privacy: ModelPrivacy) -> Result<ModelPrivacy> {
    thingy.call(SetModelPrivacy { privacy }).await
}

/// The OpenRouter endpoints that serve `model` (the chat model with none).
#[tauri::command]
pub async fn model_endpoints(
    thingy: Service<'_>,
    model: Option<String>,
) -> Result<Vec<ModelEndpoint>> {
    match thingy.call(ListModelEndpoints { model }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}

/// The embedding models the user's memories can be in and how a move between
/// them is going; `None` from a server too old to say.
#[tauri::command]
pub async fn embedding_settings(thingy: Service<'_>) -> Result<Option<EmbeddingSettings>> {
    match thingy.call(GetEmbeddingSettings {}).await {
        Ok(settings) => Ok(Some(settings)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Picks the model the user's memories are embedded with, `None` for the
/// server's default, and starts moving them to it; a refusal says why in plain words.
#[tauri::command]
pub async fn set_embedding_model(
    thingy: Service<'_>,
    model: Option<String>,
) -> Result<EmbeddingSettings> {
    match thingy.call(SetEmbeddingModel { model }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}

/// Starts the user's failed move to another embedding model again.
#[tauri::command]
pub async fn retry_embedding_move(thingy: Service<'_>) -> Result<EmbeddingSettings> {
    thingy.call(RetryEmbeddingMove {}).await
}

/// Connected status of ChatGPT plan usage and OpenRouter on the server.
#[tauri::command]
pub async fn provider_auth(thingy: Service<'_>) -> Result<Option<ProviderAuthStatus>> {
    thingy.provider_auth().await
}

/// Connects ChatGPT plan usage or OpenRouter via browser OAuth.
#[tauri::command]
pub async fn connect_provider_auth(
    thingy: Service<'_>,
    provider: ModelProviderAuth,
) -> Result<ProviderAuthStatus> {
    thingy.connect_provider_auth(provider).await
}

/// Disconnects ChatGPT plan usage or OpenRouter OAuth from the server.
#[tauri::command]
pub async fn disconnect_provider_auth(
    thingy: Service<'_>,
    provider: ModelProviderAuth,
) -> Result<ProviderAuthStatus> {
    thingy.disconnect_provider_auth(provider).await
}

/// Lets chat models run on OpenRouter, or keeps them off it.
#[tauri::command]
pub async fn set_openrouter_chat(thingy: Service<'_>, allowed: bool) -> Result<ProviderAuthStatus> {
    thingy.set_openrouter_chat(allowed).await
}

/// Status of configurable server API keys; `None` from an older server.
#[tauri::command]
pub async fn server_keys(thingy: Service<'_>) -> Result<Option<ServerKeysStatus>> {
    thingy.server_keys().await
}

/// Whether the user saved a Firecrawl key of their own; `None` from an older server.
#[tauri::command]
pub async fn firecrawl_integration(thingy: Service<'_>) -> Result<Option<FirecrawlIntegration>> {
    thingy.firecrawl_integration().await
}

/// Saves the user's own Firecrawl key, or removes it.
#[tauri::command]
pub async fn set_firecrawl_integration(
    thingy: Service<'_>,
    api_key: Option<String>,
) -> Result<FirecrawlIntegration> {
    thingy.set_firecrawl_integration(api_key).await
}

/// Saves or clears a configurable server API key on the server.
#[tauri::command]
pub async fn set_server_key(
    thingy: Service<'_>,
    service: ServerServiceKey,
    api_key: Option<String>,
) -> Result<ServerKeysStatus> {
    thingy.set_server_key(service, api_key).await
}

/// The SVG logo of a model maker; `None` when there is none.
#[tauri::command]
pub async fn maker_icon(thingy: Service<'_>, vendor: String) -> Result<Option<String>> {
    thingy.maker_icon(vendor).await
}

/// What hears the user and what reads aloud; `None` from an older server.
#[tauri::command]
pub async fn voice_models(thingy: Service<'_>) -> Result<Option<VoiceModels>> {
    thingy.voice_models().await
}

/// Picks a voice model on the server; `None` goes back to the server's own.
#[tauri::command]
pub async fn set_voice_model(
    thingy: Service<'_>,
    job: VoiceJob,
    model: Option<String>,
    voice: Option<String>,
) -> Result<VoiceModels> {
    thingy.set_voice_model(job, model, voice).await
}

/// A line in the voice picked now, as MP3.
#[tauri::command]
pub async fn voice_sample(thingy: Service<'_>) -> Result<Vec<u8>> {
    thingy.voice_sample().await
}
