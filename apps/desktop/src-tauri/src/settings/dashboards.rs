//! Saved dashboards: listing, reading, and deleting persistent OpenUI dashboards.

use crate::{
    error::{Result, known, plain},
    thingy::Service,
};
use thingy_proto::{Dashboard, DeleteDashboard, GetDashboard, ListDashboards, QueryDashboardTool};

/// Lists the user's saved dashboards; empty on servers older than dashboards support.
#[tauri::command]
pub async fn list_dashboards(thingy: Service<'_>) -> Result<Vec<Dashboard>> {
    Ok(known(thingy.call(ListDashboards {}).await)?.unwrap_or_default())
}

#[tauri::command]
pub async fn get_dashboard(thingy: Service<'_>, id: String) -> Result<Dashboard> {
    plain(thingy.call(GetDashboard { id }).await, "dashboard")
}

#[tauri::command]
pub async fn delete_dashboard(thingy: Service<'_>, id: String) -> Result<()> {
    plain(thingy.call(DeleteDashboard { id }).await, "dashboard")
}

#[tauri::command]
pub async fn query_dashboard_tool(
    thingy: Service<'_>,
    tool: String,
    arguments: String,
) -> Result<String> {
    plain(
        thingy.call(QueryDashboardTool { tool, arguments }).await,
        "dashboard",
    )
}
