//! What the user wrote for the assistant, which the server adds to its
//! system prompt.

use crate::{
    error::{DesktopError, Result, known},
    thingy::Thingy,
};
use thingy_proto::{ApiError, GetCustomInstructions, SetCustomInstructions};

impl Thingy {
    /// The saved instructions; `None` from a server too old to have them.
    pub async fn custom_instructions(&self) -> Result<Option<String>> {
        known(self.call(GetCustomInstructions {}).await)
    }

    /// Saves `text` and returns what the server kept.
    pub async fn set_custom_instructions(&self, text: String) -> Result<String> {
        match self.call(SetCustomInstructions { text }).await {
            Err(DesktopError::Api(ApiError::BadRequest { message })) => {
                Err(DesktopError::BadRequest(message))
            }
            answer => answer,
        }
    }
}
