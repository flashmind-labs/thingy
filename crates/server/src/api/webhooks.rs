//! Inbound HTTP webhook receiver (`POST /webhooks/{token}`).

use crate::{
    api::{Reply, router::Cx},
    app::App,
    memory::memories::clip,
    protocol::{
        ApiError, CreateWebhook, CreatedWebhook, DeleteWebhook, ListWebhookCalls, ListWebhooks,
        SetPublicUrl, UpdateWebhook as UpdateWebhookReq, WebhookCallOutcome, WebhookCalls,
        WebhookInfo, WebhooksState,
    },
    routines::callback::{self, Ended},
    routines::events::{AppEvent, DedupeKey, EventApp, EventKind, Source, submit},
    store::{NewWebhook, NewWebhookCall, UpdateWebhook, WebhookRow},
    tools::webhooks::validate_custom_domain,
};
use axum::{
    Json,
    body::Bytes,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::Utc;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use std::{net::IpAddr, sync::Arc, time::SystemTime};
use uuid::Uuid;

/// Maximum accepted inbound webhook body (1 MiB).
pub(crate) const MAX_BODY_BYTES: usize = 1024 * 1024;
/// Maximum characters of payload preview kept in the event detail.
const PREVIEW_CHARS: usize = 500;
/// Maximum characters of payload handed directly to a woken webhook turn.
const WAKE_PAYLOAD_CHARS: usize = 4000;
/// Maximum characters of the caller's program and of the event name kept in the log.
const LOGGED_CHARS: usize = 200;

type HmacSha256 = Hmac<Sha256>;

/// Handles `POST /webhooks/{token}`, called from the address `caller` when it is known.
pub(crate) async fn receive(
    app: Arc<App>,
    token: String,
    caller: Option<IpAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if body.len() > MAX_BODY_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "error": "webhook payload exceeds 1 MiB limit" })),
        )
            .into_response();
    }

    if app.is_cloudflare_probe(&token) {
        return StatusCode::NO_CONTENT.into_response();
    }

    let webhook = match app.store.get_webhook_by_token(&token).await {
        Ok(Some(row)) => row,
        Ok(None) => return not_found(),
        Err(error) => {
            log::warn!("webhooks: lookup failed: {error:#}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "internal error" })),
            )
                .into_response();
        }
    };

    let raw: Value = serde_json::from_slice(&body).unwrap_or_else(|_| {
        let text = String::from_utf8_lossy(&body);
        json!({ "text": text })
    });
    let event_name = event_name(&headers, &raw);
    if !webhook.enabled {
        log_call(
            &app,
            &webhook,
            caller,
            &headers,
            event_name.as_deref(),
            WebhookCallOutcome::Off,
            None,
        )
        .await;
        return not_found();
    }

    if let Some(secret) = webhook.secret.as_deref()
        && !verify_secret(secret, &headers, &body)
    {
        log_call(
            &app,
            &webhook,
            caller,
            &headers,
            event_name.as_deref(),
            WebhookCallOutcome::BadSignature,
            None,
        )
        .await;
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid webhook signature or secret" })),
        )
            .into_response();
    }

    let delivery_id = delivery_id(&headers);
    let event = build_event(&webhook, &delivery_id, event_name.as_deref(), raw);

    if let Err(error) = app.store.touch_webhook_triggered(&webhook.id).await {
        log::warn!("webhooks: failed to update last_triggered_at: {error:#}");
    }

    let chat = webhook
        .chat_id
        .as_deref()
        .and_then(|id| Uuid::parse_str(id).ok());
    let has_prompt = webhook
        .prompt
        .as_deref()
        .is_some_and(|text| !text.trim().is_empty());
    let mut outcome = WebhookCallOutcome::Accepted;
    let direct_wake = webhook.bot_id.is_some() || has_prompt || chat.is_some();

    if direct_wake && let Some(user) = app.user(&webhook.user_id) {
        let raw_text = clip(&event.raw.to_string(), WAKE_PAYLOAD_CHARS);
        let wake_event = crate::routines::wake::Event {
            label: event.summary.clone(),
            description: match webhook
                .prompt
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
            {
                Some(prompt) => format!("{}\n\nInstructions: {prompt}", event.summary),
                None => event.summary.clone(),
            },
            data: json!({
                "webhook_id": webhook.id,
                "webhook_name": webhook.name,
                "delivery_id": delivery_id,
                "payload": raw_text,
            }),
        };
        let woken = crate::routines::wake::wake_or_queue_webhook(
            &app,
            &user,
            &webhook.id,
            webhook.bot_id.as_deref(),
            chat,
            wake_event,
        )
        .await;

        match woken {
            Ok(crate::routines::wake::WebhookWake::Accepted) => {}
            Ok(crate::routines::wake::WebhookWake::Dropped) => {
                log::warn!(
                    "webhooks: delivery not started (server restarting or queue full); webhook_id={}",
                    webhook.id
                );
                outcome = WebhookCallOutcome::Failed;
            }
            Err(error) => {
                log::warn!("webhooks: failed to wake webhook {}: {error:#}", webhook.id);
                outcome = WebhookCallOutcome::Failed;
            }
        }
    } else {
        submit(&app, &webhook.user_id, event).await;
    }

    let stored_payload = (outcome == WebhookCallOutcome::Accepted && !body.is_empty())
        .then(|| String::from_utf8_lossy(&body).into_owned());
    log_call(
        &app,
        &webhook,
        caller,
        &headers,
        event_name.as_deref(),
        outcome,
        stored_payload.as_deref(),
    )
    .await;

    (
        StatusCode::ACCEPTED,
        Json(json!({
            "accepted": true,
            "delivery_id": delivery_id,
        })),
    )
        .into_response()
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": "webhook not found" })),
    )
        .into_response()
}

/// Puts a call in the webhook's log. A log that cannot be written stops no delivery.
async fn log_call(
    app: &App,
    webhook: &WebhookRow,
    caller: Option<IpAddr>,
    headers: &HeaderMap,
    event: Option<&str>,
    outcome: WebhookCallOutcome,
    payload: Option<&str>,
) {
    let address = caller.map(|ip| ip.to_canonical().to_string());
    let agent =
        header_str(headers, header::USER_AGENT.as_str()).map(|agent| clip(agent, LOGGED_CHARS));
    // Postgres keeps no NUL in a text, and JSON can hold one.
    let event = event.map(|event| clip(&event.replace('\0', ""), LOGGED_CHARS));
    let payload = payload.map(|text| clip(&text.replace('\0', ""), WAKE_PAYLOAD_CHARS));

    let call = NewWebhookCall {
        webhook_id: &webhook.id,
        address: address.as_deref(),
        agent: agent.as_deref(),
        event: event.as_deref(),
        outcome,
        payload: payload.as_deref(),
    };
    if let Err(error) = app.store.add_webhook_call(call).await {
        log::warn!(
            "webhooks: failed to log a call of {}: {error:#}",
            webhook.id
        );
    }
}

/// What the address of a `wake_me` call says; any other webhook's is not read.
#[derive(Deserialize)]
pub(crate) struct EndedWork {
    /// The exit code, as text: a shell may send nothing or something else.
    exit: Option<String>,
}

/// Handles `POST /webhooks/wake-{token}`: work left running has ended.
pub(crate) async fn work_ended(
    app: &Arc<App>,
    token: &str,
    work: EndedWork,
    body: &[u8],
) -> Response {
    // The caller tries again, and the server is back by then.
    if app.draining() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let ended = Ended {
        exit_code: work.exit.and_then(|code| code.trim().parse().ok()),
        output: String::from_utf8_lossy(body).into_owned(),
    };

    match callback::called(app, token, ended).await {
        Ok(true) => (StatusCode::ACCEPTED, Json(json!({ "accepted": true }))).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "already called, or past its time" })),
        )
            .into_response(),
        Err(error) => {
            log::warn!("webhooks: ended work was not taken: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Verifies `secret` against standard webhook headers:
/// - `X-Hub-Signature-256: sha256=<hex>` or `X-Webhook-Signature: sha256=<hex>`
/// - Standard Webhooks / Svix (`webhook-signature: v1,<base64>` with `webhook-id` & `webhook-timestamp`)
/// - `X-Webhook-Secret: <secret>` or `Authorization: Bearer <secret>`
pub(crate) fn verify_secret(secret: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    if let Some(sig) = header_str(headers, "x-hub-signature-256")
        .or_else(|| header_str(headers, "x-webhook-signature"))
    {
        return verify_hmac_sha256(secret, sig, body);
    }

    if let Some(sig) = header_str(headers, "webhook-signature")
        && let Some(msg_id) = header_str(headers, "webhook-id")
        && let Some(ts) = header_str(headers, "webhook-timestamp")
    {
        return verify_standard_webhook(secret, msg_id, ts, sig, body);
    }

    if let Some(given) = header_str(headers, "x-webhook-secret") {
        return constant_time_eq(secret.as_bytes(), given.as_bytes());
    }

    if let Some(auth) = header_str(headers, header::AUTHORIZATION.as_str())
        && let Some(token) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
    {
        return constant_time_eq(secret.as_bytes(), token.trim().as_bytes());
    }

    false
}

/// Verifies Standard Webhooks / Svix / Composio HMAC-SHA256 (`v1,<base64>` over
/// `<id>.<timestamp>.<body>`). Checks both raw secret bytes (used by Composio) and
/// base64-decoded bytes after stripping `whsec_` (used by Svix / Standard Webhooks).
fn verify_standard_webhook(
    secret: &str,
    msg_id: &str,
    timestamp: &str,
    header_value: &str,
    body: &[u8],
) -> bool {
    let mut keys: Vec<Vec<u8>> = vec![secret.as_bytes().to_vec()];
    if let Some(rest) = secret.strip_prefix("whsec_")
        && let Ok(decoded) = BASE64.decode(rest)
        && decoded != keys[0]
    {
        keys.push(decoded);
    }

    keys.iter().any(|key_bytes| {
        let Ok(mut mac) = HmacSha256::new_from_slice(key_bytes) else {
            return false;
        };
        mac.update(msg_id.as_bytes());
        mac.update(b".");
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(body);
        let expected = mac.finalize().into_bytes();

        header_value.split_whitespace().any(|entry| {
            entry
                .strip_prefix("v1,")
                .and_then(|b64| BASE64.decode(b64).ok())
                .is_some_and(|given| constant_time_eq(&expected, &given))
        })
    })
}

fn verify_hmac_sha256(secret: &str, header_value: &str, body: &[u8]) -> bool {
    let hex_sig = header_value
        .trim()
        .strip_prefix("sha256=")
        .unwrap_or(header_value.trim());

    let Ok(expected) = hex::decode(hex_sig) else {
        return false;
    };

    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&expected).is_ok()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }

    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn delivery_id(headers: &HeaderMap) -> String {
    header_str(headers, "webhook-id")
        .or_else(|| header_str(headers, "x-delivery-id"))
        .or_else(|| header_str(headers, "x-github-delivery"))
        .or_else(|| header_str(headers, "x-request-id"))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string())
}

/// What the caller names the event it sends, in a header or the payload.
fn event_name(headers: &HeaderMap, raw: &Value) -> Option<String> {
    header_str(headers, "x-github-event")
        .or_else(|| header_str(headers, "x-webhook-event"))
        .or_else(|| raw.get("event").and_then(Value::as_str))
        .or_else(|| raw.get("type").and_then(Value::as_str))
        .map(str::to_owned)
}

fn build_event(
    webhook: &WebhookRow,
    delivery_id: &str,
    event_name: Option<&str>,
    raw: Value,
) -> AppEvent {
    let summary = match event_name {
        Some(kind) => format!("Webhook {}: {}", webhook.name, kind),
        None => format!("Webhook {}", webhook.name),
    };

    let preview = match &raw {
        Value::String(text) => clip(text, PREVIEW_CHARS),
        other => clip(&other.to_string(), PREVIEW_CHARS),
    };

    let detail = match webhook
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(prompt) => Some(format!("Instructions: {prompt}\nPayload: {preview}")),
        None => Some(format!("Payload: {preview}")),
    };

    let mut ids = json!({
        "webhook_id": webhook.id,
        "webhook_name": webhook.name,
        "delivery_id": delivery_id,
    });
    if let Some(chat_id) = &webhook.chat_id {
        ids["chat_id"] = json!(chat_id);
    }
    if let Some(prompt) = &webhook.prompt {
        ids["prompt"] = json!(prompt);
    }

    AppEvent {
        app: EventApp::Webhook,
        kind: EventKind::Webhook,
        key: DedupeKey::new(&["webhook", &webhook.id, delivery_id]),
        summary,
        detail,
        ids,
        raw,
        source: Source::Webhook,
        occurred: Utc::now(),
    }
}

/// Builds the full URL for a webhook, preferring its custom domain, then the
/// server's configured `public_url`, and falling back to the relative path.
pub(crate) fn webhook_url(
    public_url: Option<&str>,
    custom_domain: Option<&str>,
    token: &str,
) -> String {
    let base = custom_domain
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or(public_url)
        .map(|value| value.trim_end_matches('/'));

    match base {
        Some(base) => format!("{base}/webhooks/{token}"),
        None => format!("/webhooks/{token}"),
    }
}

fn webhook_info(row: WebhookRow, public_url: Option<&str>) -> WebhookInfo {
    let url = webhook_url(public_url, row.custom_domain.as_deref(), &row.token);
    WebhookInfo {
        id: row.id,
        name: row.name,
        url,
        custom_domain: row.custom_domain,
        has_secret: row.secret.is_some(),
        prompt: row.prompt,
        chat_id: row.chat_id,
        bot_id: row.bot_id,
        enabled: row.enabled,
        last_triggered_at: row.last_triggered_at.map(SystemTime::from),
        created_at: SystemTime::from(row.created_at),
        updated_at: SystemTime::from(row.updated_at),
    }
}

pub(super) async fn list_webhooks(cx: Cx, _: ListWebhooks) -> Reply<WebhooksState> {
    let public_url = cx.app.public_url();
    let rows = cx.app.store.list_webhooks(cx.user.id()).await?;
    let webhooks = rows
        .into_iter()
        .map(|row| webhook_info(row, public_url.as_deref()))
        .collect();

    Ok(WebhooksState {
        public_url,
        http_listen: cx.app.http_listen().map(|addr| format!("http://{addr}")),
        webhooks,
    })
}

pub(super) async fn create_webhook(cx: Cx, req: CreateWebhook) -> Reply<CreatedWebhook> {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(ApiError::bad_request(
            "Webhook name must be 1 to 120 characters.",
        ));
    }

    let custom_domain = match req
        .custom_domain
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(validate_custom_domain(raw).map_err(ApiError::bad_request)?),
        None => None,
    };

    let prompt = req
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(text) = prompt
        && text.chars().count() > 2000
    {
        return Err(ApiError::bad_request(
            "Webhook instructions must be at most 2000 characters.",
        ));
    }

    let explicit_secret = req
        .secret
        .as_ref()
        .map(|s| s.expose().trim().to_owned())
        .filter(|s| !s.is_empty());
    let (secret, generated_secret) = match explicit_secret {
        Some(value) => (Some(value), None),
        None if req.generate_secret => {
            let generated = format!("whsec_{}", Uuid::new_v4().simple());
            (Some(generated.clone()), Some(generated))
        }
        None => (None, None),
    };

    let bot_id = match req
        .bot_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => {
            if cx.user.get_bot(id).await?.is_none() {
                return Err(ApiError::bad_request("Bot not found."));
            }
            Some(id)
        }
        None => None,
    };

    let row = cx
        .app
        .store
        .create_webhook(
            cx.user.id(),
            NewWebhook {
                name,
                secret: secret.as_deref(),
                custom_domain: custom_domain.as_deref(),
                prompt,
                chat_id: req.chat_id.as_deref(),
                bot_id,
            },
        )
        .await?;

    let public_url = cx.app.public_url();
    Ok(CreatedWebhook {
        webhook: webhook_info(row, public_url.as_deref()),
        generated_secret,
    })
}

pub(super) async fn update_webhook(cx: Cx, req: UpdateWebhookReq) -> Reply<WebhookInfo> {
    let name = match req.name.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 120 {
                return Err(ApiError::bad_request(
                    "Webhook name must be 1 to 120 characters.",
                ));
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };

    let custom_domain = if req.clear_custom_domain {
        Some(None)
    } else if let Some(raw) = req.custom_domain.as_deref() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            Some(None)
        } else {
            Some(Some(
                validate_custom_domain(trimmed).map_err(ApiError::bad_request)?,
            ))
        }
    } else {
        None
    };

    let secret = if req.clear_secret {
        Some(None)
    } else if let Some(raw) = req.secret.as_ref() {
        let trimmed = raw.expose().trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(Some(trimmed.to_owned()))
        }
    } else {
        None
    };

    let prompt = if req.clear_prompt {
        Some(None)
    } else if let Some(raw) = req.prompt.as_deref() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            Some(None)
        } else if trimmed.chars().count() > 2000 {
            return Err(ApiError::bad_request(
                "Webhook instructions must be at most 2000 characters.",
            ));
        } else {
            Some(Some(trimmed.to_owned()))
        }
    } else {
        None
    };

    let bot_id = if req.clear_bot {
        Some(None)
    } else if let Some(raw) = req.bot_id.as_deref() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            Some(None)
        } else {
            if cx.user.get_bot(trimmed).await?.is_none() {
                return Err(ApiError::bad_request("Bot not found."));
            }
            Some(Some(trimmed.to_owned()))
        }
    } else {
        None
    };

    let updated = cx
        .app
        .store
        .update_webhook(
            cx.user.id(),
            req.id.trim(),
            UpdateWebhook {
                name: name.as_deref(),
                secret: secret.as_ref().map(|opt| opt.as_deref()),
                custom_domain: custom_domain.as_ref().map(|opt| opt.as_deref()),
                prompt: prompt.as_ref().map(|opt| opt.as_deref()),
                chat_id: None,
                bot_id: bot_id.as_ref().map(|opt| opt.as_deref()),
                enabled: req.enabled,
            },
        )
        .await?;

    let Some(row) = updated else {
        return Err(ApiError::NotFound {});
    };
    let public_url = cx.app.public_url();
    Ok(webhook_info(row, public_url.as_deref()))
}

pub(super) async fn delete_webhook(cx: Cx, DeleteWebhook { id }: DeleteWebhook) -> Reply<()> {
    match cx.app.store.delete_webhook(cx.user.id(), id.trim()).await? {
        true => Ok(()),
        false => Err(ApiError::NotFound {}),
    }
}

pub(super) async fn list_webhook_calls(
    cx: Cx,
    ListWebhookCalls { webhook, before }: ListWebhookCalls,
) -> Reply<WebhookCalls> {
    cx.app
        .store
        .webhook_calls(cx.user.id(), &webhook, before)
        .await?
        .ok_or(ApiError::NotFound {})
}

pub(super) async fn set_public_url(
    cx: Cx,
    SetPublicUrl { url }: SetPublicUrl,
) -> Reply<Option<String>> {
    let validated = match url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_custom_domain(raw).map_err(ApiError::bad_request)?),
        None => None,
    };

    if cx.user.is_member() {
        return Err(ApiError::Unauthorized {});
    }

    cx.app.check_public_url_free().await?;
    cx.app
        .set_public_url(validated.clone(), cx.user.id())
        .await?;
    Ok(validated)
}

#[cfg(test)]
#[path = "../tests/api_webhooks.rs"]
mod tests;
