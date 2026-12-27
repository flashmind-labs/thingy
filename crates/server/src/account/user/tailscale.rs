//! The user's tailnet, as Settings shows and changes it.

use super::User;
use crate::{
    apps::tailscale::TailscaleError,
    protocol::{ApiError, TailscaleState},
};

impl User {
    pub async fn tailscale_state(&self) -> TailscaleState {
        self.networks.tailscale.state().await
    }

    /// Starts a sign-in, which the user finishes on the page in the answer.
    pub async fn sign_in_tailscale(&self) -> Result<TailscaleState, ApiError> {
        self.networks.tailscale.sign_in().await.map_err(refusal)?;
        Ok(self.tailscale_state().await)
    }

    /// Takes Thingy off the tailnet, or gives up a sign-in under way.
    pub async fn sign_out_tailscale(&self) -> Result<TailscaleState, ApiError> {
        self.networks.tailscale.sign_out().await.map_err(refusal)?;
        Ok(self.tailscale_state().await)
    }
}

fn refusal(error: TailscaleError) -> ApiError {
    ApiError::bad_request(error.to_string())
}
