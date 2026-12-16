//! Routine grants: what the user let a routine do without asking, until the
//! grant ends.

use crate::{
    error::Result,
    thingy::{Field, Thingy, epoch_ms},
};
use serde::Serialize;
use thingy_proto::{Grant, ListGrants};

/// A grant as the windows list it. Times are in milliseconds since the Unix
/// epoch.
#[derive(Debug, Serialize)]
pub struct GrantView {
    pub id: String,
    pub routine_id: String,
    /// The routine's label, or its prompt when it has none.
    pub routine: String,
    pub app: String,
    pub action: String,
    pub fields: Vec<Field>,
    pub per_run: u32,
    pub expires_at: u64,
    pub created_at: u64,
    pub last_used_at: Option<u64>,
}

impl From<Grant> for GrantView {
    fn from(grant: Grant) -> Self {
        Self {
            id: grant.id,
            routine_id: grant.routine_id,
            routine: grant.routine,
            app: grant.app,
            action: grant.action,
            fields: grant.fields.into_iter().map(Field::from).collect(),
            per_run: grant.per_run,
            expires_at: epoch_ms(grant.expires_at),
            created_at: epoch_ms(grant.created_at),
            last_used_at: grant.last_used_at.map(epoch_ms),
        }
    }
}

impl Thingy {
    /// The grants still in force, newest first.
    pub async fn list_grants(&self) -> Result<Vec<GrantView>> {
        let grants = self.call(ListGrants {}).await?;
        Ok(grants.into_iter().map(GrantView::from).collect())
    }
}
