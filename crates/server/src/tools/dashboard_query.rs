//! Strictly read-only query executor for live OpenUI `Query(...)` statements.
//!
//! Only two sources may run here:
//! 1. Built-in structured read-only queries (`fetch_json`, `stock_quote`, `list_routines`, `list_places`).
//! 2. Connected app and custom MCP tools that Thingy's permission model guarantees are strictly
//!    read-only (`permissions::is_strictly_read_only`). Acting, conditional, and unknown tools
//!    are always rejected.

use crate::{
    account::user::User,
    apps::permissions::{self, ToolSlug},
    protocol::{ApiError, ChartRange},
    tools::{
        fetch,
        stocks::{self, Symbol},
    },
};
use flashmind::{
    core::CancellationToken,
    types::tool::{Tool, ToolContext, ToolResult},
};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// Largest JSON body `fetch_json` reads from a public HTTPS endpoint.
const MAX_FETCH_JSON_BYTES: u64 = 256 * 1024;
/// Largest serialized JSON response returned to the desktop renderer.
const MAX_RESULT_BYTES: usize = 512 * 1024;
/// Maximum time a single dashboard query may run before timing out.
const QUERY_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FetchJsonArgs {
    url: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StockQuoteArgs {
    symbol: String,
    #[serde(default)]
    range: Option<ChartRange>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

/// Runs a read-only dashboard query for `user` and returns its JSON payload as text.
pub(crate) async fn execute(
    user: &User,
    tool: &str,
    raw_arguments: &str,
) -> Result<String, ApiError> {
    run(user, tool, parse_arguments(raw_arguments)?).await
}

/// [`execute`] with the arguments parsed.
pub(crate) async fn run(user: &User, tool: &str, args: Value) -> Result<String, ApiError> {
    let tool = tool.trim();

    if tool.is_empty() {
        return Err(ApiError::bad_request("query tool name is required"));
    }

    let value = match tool {
        "fetch_json" => run_fetch_json(args).await?,
        "stock_quote" => run_stock_quote(args).await?,
        "list_routines" => run_list_routines(user, args).await?,
        "list_places" => run_list_places(user, args).await?,
        other => run_connected_read_tool(user, other, args).await?,
    };

    serialize_bounded(&value)
}

/// Whether a dashboard may query `tool` for `user`: it is one of the built-in queries or a
/// read-only tool of a connected app.
pub(crate) async fn check(user: &User, tool: &str) -> Result<(), ApiError> {
    match tool {
        "fetch_json" | "stock_quote" | "list_routines" | "list_places" => Ok(()),
        other => connected_read_tool(user, other).await.map(drop),
    }
}

fn parse_arguments(raw: &str) -> Result<Value, ApiError> {
    let trimmed = raw.trim();

    if trimmed.is_empty() {
        return Ok(json!({}));
    }

    let value: Value = serde_json::from_str(trimmed)
        .map_err(|e| ApiError::bad_request(format!("query arguments must be valid JSON: {e}")))?;

    if !value.is_object() {
        return Err(ApiError::bad_request(
            "query arguments must be a JSON object",
        ));
    }

    Ok(value)
}

fn validate_https_url(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed)
        .map_err(|_| ApiError::bad_request("fetch_json requires a valid https:// URL"))?;

    if parsed.scheme() != "https" {
        return Err(ApiError::bad_request(
            "fetch_json only allows public https:// URLs",
        ));
    }

    Ok(parsed.to_string())
}

async fn run_fetch_json(args: Value) -> Result<Value, ApiError> {
    let FetchJsonArgs { url } = serde_json::from_value(args)
        .map_err(|e| ApiError::bad_request(format!("invalid fetch_json arguments: {e}")))?;
    let url = validate_https_url(&url)?;

    let fetched = tokio::time::timeout(
        QUERY_TIMEOUT,
        fetch::fetch_up_to(&url, MAX_FETCH_JSON_BYTES),
    )
    .await
    .map_err(|_| ApiError::bad_request("fetch_json timed out"))?
    .map_err(|e| ApiError::bad_request(format!("fetch_json failed: {e}")))?;

    serde_json::from_slice::<Value>(&fetched.data)
        .map_err(|_| ApiError::bad_request("the URL did not return valid JSON"))
}

async fn run_stock_quote(args: Value) -> Result<Value, ApiError> {
    let StockQuoteArgs { symbol, range } = serde_json::from_value(args)
        .map_err(|e| ApiError::bad_request(format!("invalid stock_quote arguments: {e}")))?;
    let symbol = Symbol::parse(&symbol).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let range = range.unwrap_or(ChartRange::Day);

    let mut histories = tokio::time::timeout(QUERY_TIMEOUT, stocks::fetch(&[symbol], range))
        .await
        .map_err(|_| ApiError::bad_request("stock_quote timed out"))?
        .map_err(|e| ApiError::bad_request(e.to_string()))?;

    let history = histories
        .pop()
        .ok_or_else(|| ApiError::bad_request("no quote returned"))?;
    let change = history.change();
    let points: Vec<Value> = history
        .points
        .iter()
        .map(|p| json!({ "time": p.x, "value": p.y }))
        .collect();

    Ok(json!({
        "symbol": history.info.symbol,
        "name": history.info.name,
        "exchange": history.info.exchange,
        "currency": history.info.currency,
        "range": history.info.range.as_ref(),
        "last": history.info.last,
        "previous": history.info.previous,
        "change": change.absolute,
        "change_pct": change.percent,
        "points": points,
    }))
}

async fn run_list_routines(user: &User, args: Value) -> Result<Value, ApiError> {
    let _: EmptyArgs = serde_json::from_value(args)
        .map_err(|e| ApiError::bad_request(format!("invalid list_routines arguments: {e}")))?;

    let routines = user.list_crons().await.map_err(|error| {
        log::error!("dashboard query list_routines failed: {error:#}");
        ApiError::Internal {}
    })?;

    let items: Vec<Value> = routines
        .into_iter()
        .map(|cron| {
            json!({
                "id": cron.id,
                "label": cron.label,
                "schedule": cron.schedule,
                "enabled": cron.enabled,
                "run_once": cron.run_once,
                "last_run_at": cron.last_run_at,
                "next_run_at": cron.next_run_at,
            })
        })
        .collect();

    Ok(json!({ "routines": items }))
}

async fn run_list_places(user: &User, args: Value) -> Result<Value, ApiError> {
    let _: EmptyArgs = serde_json::from_value(args)
        .map_err(|e| ApiError::bad_request(format!("invalid list_places arguments: {e}")))?;

    let places = user.list_places().await.map_err(|error| {
        log::error!("dashboard query list_places failed: {error:#}");
        ApiError::Internal {}
    })?;

    let items: Vec<Value> = places
        .into_iter()
        .map(|place| {
            json!({
                "id": place.id.to_string(),
                "name": place.name,
                "latitude": place.latitude,
                "longitude": place.longitude,
                "radius": place.radius,
                "address": place.address,
                "inside": place.inside,
                "last_here_at": place.last_here_at.map(|ts| ts.to_rfc3339()),
                "routines": place.routines,
            })
        })
        .collect();

    Ok(json!({ "places": items }))
}

/// The connected app's tool named `tool`, if it only reads.
async fn connected_read_tool(user: &User, tool: &str) -> Result<Arc<dyn Tool>, ApiError> {
    let (app_tools, mcp_tools) = tokio::join!(user.app_tools(), user.mcp_tools());

    let mut said = app_tools.said;
    said.extend(mcp_tools.said);

    let requested = ToolSlug::new(tool);
    let matched = app_tools
        .tools
        .into_iter()
        .chain(mcp_tools.tools)
        .find(|candidate| ToolSlug::new(candidate.name()) == requested);

    let Some(candidate) = matched else {
        return Err(ApiError::bad_request(format!(
            "query tool '{tool}' is not available"
        )));
    };

    if !permissions::is_strictly_read_only(candidate.name(), &app_tools.hinted, &said) {
        return Err(ApiError::bad_request(format!(
            "tool '{tool}' cannot be queried from a dashboard: only read-only tools are allowed"
        )));
    }

    Ok(candidate)
}

async fn run_connected_read_tool(user: &User, tool: &str, args: Value) -> Result<Value, ApiError> {
    let candidate = connected_read_tool(user, tool).await?;
    let cancel = CancellationToken::new();
    let call_id = format!("dashboard-query-{}", uuid::Uuid::new_v4());
    let result = tokio::time::timeout(
        QUERY_TIMEOUT,
        candidate.execute(ToolContext::new(&call_id, args, None, &cancel)),
    )
    .await
    .map_err(|_| {
        cancel.cancel();
        ApiError::bad_request(format!("query '{tool}' timed out"))
    })?
    .map_err(|e| ApiError::bad_request(format!("query '{tool}' failed: {e}")))?;

    match result {
        ToolResult::Success { .. } => Ok(decode_tool_output(&result.output())),
        ToolResult::Failure { .. } => Err(ApiError::bad_request(format!(
            "query '{tool}' returned an error: {}",
            truncate_error(&result.output())
        ))),
        ToolResult::Interrupt { .. } => Err(ApiError::bad_request(format!(
            "tool '{tool}' requires approval and cannot run in a dashboard query"
        ))),
    }
}

fn decode_tool_output(raw: &str) -> Value {
    let trimmed = raw.trim();

    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
        return parsed;
    }

    json!({ "text": raw })
}

fn truncate_error(raw: &str) -> String {
    raw.chars().take(240).collect()
}

fn serialize_bounded(value: &Value) -> Result<String, ApiError> {
    let text = serde_json::to_string(value).map_err(|error| {
        log::error!("dashboard query serialization failed: {error:#}");
        ApiError::Internal {}
    })?;

    if text.len() > MAX_RESULT_BYTES {
        return Err(ApiError::bad_request(
            "query result exceeded the dashboard size limit",
        ));
    }

    Ok(text)
}

#[cfg(test)]
#[path = "../tests/tools_dashboard_query.rs"]
mod tests;
