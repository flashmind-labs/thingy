//! What the user wrote for the assistant, which the server adds to its
//! system prompt.

use crate::{
    error::{Result, known, worded},
    thingy::Thingy,
};
use thingy_proto::{GetCustomInstructions, SetCustomInstructions};

impl Thingy {
    /// The saved instructions; `None` from a server too old to have them.
    pub async fn custom_instructions(&self) -> Result<Option<String>> {
        known(self.call(GetCustomInstructions {}).await)
    }

    /// Saves `text` and returns what the server kept.
    pub async fn set_custom_instructions(&self, text: String) -> Result<String> {
        worded(self.call(SetCustomInstructions { text }).await)
    }
}
