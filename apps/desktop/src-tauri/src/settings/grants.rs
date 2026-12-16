//! Routine grants: what the user let a routine do without asking, until the
//! grant ends, and revoking one so the routine asks again.

use crate::{error::Result, thingy::Service};
use thingy_proto::RevokeGrant;

use thingy_desktop_core::settings::grants::GrantView;

/// The grants still in force, newest first.
#[tauri::command]
pub async fn list_grants(thingy: Service<'_>) -> Result<Vec<GrantView>> {
    thingy.list_grants().await
}

#[tauri::command]
pub async fn revoke_grant(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(RevokeGrant { id }).await
}
