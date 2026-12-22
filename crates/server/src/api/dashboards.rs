//! Saved dashboards API handlers.

use super::{Reply, found};
use crate::{api::router::Cx, protocol::*};
use serde_json::Value;

pub(super) async fn list_dashboards(cx: Cx, _: ListDashboards) -> Reply<Vec<Dashboard>> {
    let rows = cx.user.list_dashboards().await?;
    Ok(rows.into_iter().map(|row| row.to_proto()).collect())
}

pub(super) async fn get_dashboard(cx: Cx, GetDashboard { id }: GetDashboard) -> Reply<Dashboard> {
    let Some(row) = cx.user.get_dashboard(id.trim()).await? else {
        return Err(ApiError::NotFound {});
    };

    Ok(row.to_proto())
}

pub(super) async fn delete_dashboard(cx: Cx, DeleteDashboard { id }: DeleteDashboard) -> Reply<()> {
    found(cx.user.delete_dashboard(id.trim()).await?)
}

pub(super) async fn query_dashboard_tool(
    cx: Cx,
    QueryDashboardTool { tool, arguments }: QueryDashboardTool,
) -> Reply<String> {
    crate::tools::dashboard_query::execute(&cx.user, &tool, &arguments).await
}

pub(super) async fn get_dashboard_file(
    cx: Cx,
    GetDashboardFile { id, path, offset }: GetDashboardFile,
) -> Reply<FilePart> {
    cx.user
        .dashboard_file(id.trim(), &path, offset)
        .await?
        .ok_or(ApiError::NotFound {})
}

/// Runs a query the dashboard declared: the page names it and never picks the tool or its
/// arguments.
pub(super) async fn query_dashboard_data(
    cx: Cx,
    QueryDashboardData { id, name }: QueryDashboardData,
) -> Reply<String> {
    let query = cx
        .user
        .get_dashboard(id.trim())
        .await?
        .and_then(|row| row.queries.into_iter().find(|query| query.name == name))
        .ok_or_else(|| {
            ApiError::bad_request(format!("this dashboard declares no query named '{name}'"))
        })?;

    crate::tools::dashboard_query::run(&cx.user, &query.tool, Value::Object(query.arguments)).await
}
