//! The languages the user speaks to Thingy, which the server's transcription
//! listens for and its replies follow.

use crate::{error::Result, thingy::Service};
use thingy_proto::SpeakingLanguages;

/// The languages setting; `None` from a server too old to have it.
#[tauri::command]
pub async fn speaking_languages(thingy: Service<'_>) -> Result<Option<SpeakingLanguages>> {
    thingy.speaking_languages().await
}

/// The user speaks only `languages`, ISO 639-3 codes; none goes back to automatic.
#[tauri::command]
pub async fn set_speaking_languages(
    thingy: Service<'_>,
    languages: Vec<String>,
) -> Result<SpeakingLanguages> {
    thingy.set_speaking_languages(languages).await
}
