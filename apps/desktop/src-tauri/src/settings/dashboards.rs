//! Saved dashboards: listing, reading, and deleting persistent OpenUI dashboards.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use thingy_proto::{
    ApiError, Dashboard, DeleteDashboard, GetDashboard, ListDashboards, QueryDashboardTool,
};

/// Lists the user's saved dashboards; empty on servers older than dashboards support.
#[tauri::command]
pub async fn list_dashboards(thingy: Service<'_>) -> Result<Vec<Dashboard>> {
    match thingy.call(ListDashboards {}).await {
        Ok(dashboards) => Ok(dashboards),
        Err(e) if unknown_op(&e) => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn get_dashboard(thingy: Service<'_>, id: String) -> Result<Dashboard> {
    plain(thingy.call(GetDashboard { id }).await)
}

#[tauri::command]
pub async fn delete_dashboard(thingy: Service<'_>, id: String) -> Result<()> {
    plain(thingy.call(DeleteDashboard { id }).await)
}

#[tauri::command]
pub async fn query_dashboard_tool(
    thingy: Service<'_>,
    tool: String,
    arguments: String,
) -> Result<String> {
    plain(thingy.call(QueryDashboardTool { tool, arguments }).await)
}

fn plain<T>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(
            "That dashboard is gone. It may have been deleted elsewhere.".into(),
        )),
        answer => answer,
    }
}
