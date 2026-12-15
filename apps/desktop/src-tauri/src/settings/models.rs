//! The models the assistant runs on, which its owner may change.

use crate::{
    error::{DesktopError, Result, known},
    thingy::Service,
};
use thingy_proto::{
    ApiError, GetOwnerModels, ListOwnerModelChoices, ModelTest, ModelUse, OwnerModelChoices,
    OwnerModels, SetOwnerModel, TestOwnerModel,
};

/// The assistant's models; `None` from a server too old to say.
#[tauri::command]
pub async fn owner_models(thingy: Service<'_>) -> Result<Option<OwnerModels>> {
    known(thingy.call(GetOwnerModels {}).await)
}

/// The OpenRouter models the owner may pick; `None` from a server too old to list them.
#[tauri::command]
pub async fn owner_model_choices(thingy: Service<'_>) -> Result<Option<OwnerModelChoices>> {
    known(thingy.call(ListOwnerModelChoices {}).await)
}

/// Picks `model`, an OpenRouter id, for `kind` of turns; `None` goes back to
/// the server's own. A refused model says why in plain words.
#[tauri::command]
pub async fn set_owner_model(
    thingy: Service<'_>,
    kind: ModelUse,
    model: Option<String>,
) -> Result<OwnerModels> {
    match thingy.call(SetOwnerModel { kind, model }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(DesktopError::Api(ApiError::Unauthorized {})) => Err(DesktopError::BadRequest(
            "Only the assistant's owner can change its models.".to_owned(),
        )),
        answer => answer,
    }
}

/// Tries `model` with a one-token request on the server, which says how soon it answered
/// or why it failed.
#[tauri::command]
pub async fn test_owner_model(thingy: Service<'_>, model: String) -> Result<ModelTest> {
    match thingy.call(TestOwnerModel { model }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(DesktopError::Api(ApiError::Unauthorized {})) => Err(DesktopError::BadRequest(
            "Only the assistant's owner can test its models.".to_owned(),
        )),
        answer => answer,
    }
}
