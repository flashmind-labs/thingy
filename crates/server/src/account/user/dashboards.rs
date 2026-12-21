//! The user's persistent interactive OpenUI dashboards.

use super::User;
use crate::store::{DashboardRow, SaveDashboard};
use anyhow::Result;

impl User {
    /// Lists the user's saved dashboards, most recently updated first.
    pub async fn list_dashboards(&self) -> Result<Vec<DashboardRow>> {
        self.store.list_dashboards(&self.key).await
    }

    /// Fetches one saved dashboard owned by the user.
    pub async fn get_dashboard(&self, id: &str) -> Result<Option<DashboardRow>> {
        self.store.get_dashboard(&self.key, id).await
    }

    /// Creates or updates a saved dashboard.
    pub async fn save_dashboard(&self, save: SaveDashboard<'_>) -> Result<DashboardRow> {
        let row = self.store.save_dashboard(&self.key, save).await?;
        self.changed("");
        Ok(row)
    }

    /// Deletes a saved dashboard owned by the user.
    pub async fn delete_dashboard(&self, id: &str) -> Result<bool> {
        let deleted = self.store.delete_dashboard(&self.key, id).await?;

        if deleted {
            self.changed("");
        }

        Ok(deleted)
    }
}
