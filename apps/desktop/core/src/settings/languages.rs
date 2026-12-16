//! The languages the user speaks to Thingy, which the server's transcription
//! listens for and its replies follow.

use crate::{
    error::{DesktopError, Result, known},
    thingy::Thingy,
};
use thingy_proto::{ApiError, GetSpeakingLanguages, SetSpeakingLanguages, SpeakingLanguages};

impl Thingy {
    /// The languages setting; `None` from a server too old to have it.
    pub async fn speaking_languages(&self) -> Result<Option<SpeakingLanguages>> {
        known(self.call(GetSpeakingLanguages {}).await)
    }

    /// The user speaks only `languages`, ISO 639-3 codes; none goes back to
    /// automatic.
    pub async fn set_speaking_languages(
        &self,
        languages: Vec<String>,
    ) -> Result<SpeakingLanguages> {
        match self.call(SetSpeakingLanguages { languages }).await {
            Err(DesktopError::Api(ApiError::BadRequest { message })) => {
                Err(DesktopError::BadRequest(message))
            }
            answer => answer,
        }
    }
}
