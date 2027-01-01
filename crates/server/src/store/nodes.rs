//! The machines that ran `beep-node`, which memories can still be scoped to.

use super::Store;
use crate::account::user::UserKey;
use anyhow::Result;
use iroh::EndpointId;
use sqlx::Row;

/// A node as the store keeps it.
#[derive(Debug, Clone)]
pub struct NodeRow {
    pub endpoint: String,
    pub name: String,
}

/// A node that just said hello.
pub struct NewNode<'a> {
    pub endpoint: EndpointId,
    pub name: &'a str,
    pub version: &'a str,
}

impl Store {
    pub(crate) async fn nodes(&self, user: &UserKey) -> Result<Vec<NodeRow>> {
        let rows =
            sqlx::query("SELECT endpoint_id, name FROM nodes WHERE user_id=$1 ORDER BY name")
                .bind(user.as_ref())
                .fetch_all(&self.pool)
                .await?;
        rows.iter()
            .map(|row| {
                Ok(NodeRow {
                    endpoint: row.try_get(0)?,
                    name: row.try_get(1)?,
                })
            })
            .collect()
    }
}
