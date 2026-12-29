//! Credentials a user adds once, kept sealed.

mod check;
pub(crate) mod net;
mod seal;

pub use check::host_client;
pub use seal::{CredentialKey, IntegrationOwner, Owner, SecretOwner, ServerAuthOwner};
pub(crate) use seal::{ShareOwner, ShareValue};

use thingy_projects::model::ForgejoUrl;

/// Whether every address `url`'s host resolves to is public.
pub async fn is_public(url: &ForgejoUrl) -> bool {
    net::resolves_public(url.url()).await
}
