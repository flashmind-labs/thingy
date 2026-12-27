//! The user's Rayfish networks, as Settings shows and changes them.

use super::User;
use crate::{
    apps::rayfish::RayfishError,
    protocol::{ApiError, RayfishInvite, RayfishState, SecretText},
};

/// The longest name for a new network, in characters.
const MAX_NAME: usize = 60;

impl User {
    /// The user's networks, or why there are none to show now.
    pub async fn rayfish_state(&self) -> RayfishState {
        self.networks.rayfish.state().await
    }

    /// Makes a closed network with Thingy on it.
    pub async fn create_rayfish_network(&self, name: &str) -> Result<RayfishState, ApiError> {
        let name = name.trim();

        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(ApiError::bad_request(format!(
                "Give the network a name of 1 to {MAX_NAME} characters."
            )));
        }

        self.networks.rayfish.create(name).await.map_err(refusal)?;
        Ok(self.rayfish_state().await)
    }

    /// Joins a network with an invite code, or asks to with a network key.
    pub async fn join_rayfish_network(&self, code: &SecretText) -> Result<RayfishState, ApiError> {
        self.networks.rayfish.join(code).await.map_err(refusal)?;
        Ok(self.rayfish_state().await)
    }

    /// A code that lets one more machine join `network`.
    pub async fn invite_to_rayfish_network(
        &self,
        network: &str,
    ) -> Result<RayfishInvite, ApiError> {
        self.networks.rayfish.invite(network).await.map_err(refusal)
    }

    pub async fn leave_rayfish_network(&self, network: &str) -> Result<RayfishState, ApiError> {
        self.networks
            .rayfish
            .leave(network)
            .await
            .map_err(refusal)?;
        Ok(self.rayfish_state().await)
    }
}

fn refusal(error: RayfishError) -> ApiError {
    ApiError::bad_request(error.to_string())
}
