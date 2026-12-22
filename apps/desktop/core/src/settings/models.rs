//! The models the assistant runs on, which its owner may change.

use crate::{
    error::{DesktopError, Result, known},
    thingy::Thingy,
};
use thingy_proto::{
    ApiError, Credits, GetCredits, GetOwnerModels, GetUsageDetails, ListOwnerModelChoices,
    ModelTest, ModelUse, OwnerModelChoices, OwnerModels, ReasoningLevel, SetJobThinking,
    SetOwnerModel, TestOwnerModel, UsageDetails,
};
use uuid::Uuid;

impl Thingy {
    /// The assistant's models; `None` from a server too old to say.
    pub async fn owner_models(&self) -> Result<Option<OwnerModels>> {
        known(self.call(GetOwnerModels {}).await)
    }

    /// What is left of the assistant's OpenRouter balance; `None` from a
    /// server too old to say.
    pub async fn credits(&self) -> Result<Option<Credits>> {
        known(self.call(GetCredits {}).await)
    }

    /// What the assistant's OpenRouter key spent, and the tokens and cost of
    /// chat `session`; `None` from a server too old to say.
    pub async fn usage_details(&self, session: Option<Uuid>) -> Result<Option<UsageDetails>> {
        known(
            self.call(GetUsageDetails {
                session_id: session,
            })
            .await,
        )
    }

    /// The OpenRouter models the owner may pick; `None` from a server too old
    /// to list them.
    pub async fn owner_model_choices(&self) -> Result<Option<OwnerModelChoices>> {
        known(self.call(ListOwnerModelChoices {}).await)
    }

    /// Picks how long the job `kind` thinks; `None` goes back to its default.
    pub async fn set_job_thinking(
        &self,
        kind: ModelUse,
        thinking: Option<ReasoningLevel>,
    ) -> Result<OwnerModels> {
        match self.call(SetJobThinking { kind, thinking }).await {
            Err(DesktopError::Api(ApiError::BadRequest { message })) => {
                Err(DesktopError::BadRequest(message))
            }
            Err(DesktopError::Api(ApiError::Unauthorized {})) => Err(DesktopError::BadRequest(
                "Only the assistant's owner can change its models.".to_owned(),
            )),
            answer => answer,
        }
    }

    /// Picks `model`, an OpenRouter id, for `kind` of turns; `None` goes back
    /// to the server's own. A refused model says why in plain words.
    pub async fn set_owner_model(
        &self,
        kind: ModelUse,
        model: Option<String>,
    ) -> Result<OwnerModels> {
        match self.call(SetOwnerModel { kind, model }).await {
            Err(DesktopError::Api(ApiError::BadRequest { message })) => {
                Err(DesktopError::BadRequest(message))
            }
            Err(DesktopError::Api(ApiError::Unauthorized {})) => Err(DesktopError::BadRequest(
                "Only the assistant's owner can change its models.".to_owned(),
            )),
            answer => answer,
        }
    }

    /// Tries `model` with a tiny probe request on the server, which says how
    /// soon it answered or why it failed.
    pub async fn test_owner_model(
        &self,
        model: String,
        kind: Option<ModelUse>,
    ) -> Result<ModelTest> {
        match self.call(TestOwnerModel { model, kind }).await {
            Err(DesktopError::Api(ApiError::BadRequest { message })) => {
                Err(DesktopError::BadRequest(message))
            }
            Err(DesktopError::Api(ApiError::Unauthorized {})) => Err(DesktopError::BadRequest(
                "Only the assistant's owner can test its models.".to_owned(),
            )),
            answer => answer,
        }
    }
}
