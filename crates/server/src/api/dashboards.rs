//! Saved dashboards API handlers.

use super::{Reply, found};
use crate::{api::router::Cx, protocol::*};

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
