//! Inbound webhooks and server public URL in Settings: listing, creating,
//! updating, deleting, and saving the server's public base URL, or having
//! Cloudflare publish it.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use serde::Serialize;
use thingy_desktop_core::thingy::epoch_ms;
use thingy_proto::{
    ApiError, CloudflarePublished, CloudflareState, CreateWebhook, CreatedWebhook, DeleteWebhook,
    ListWebhookCalls, ListWebhooks, SecretText, SetPublicUrl, UpdateWebhook, WebhookCall,
    WebhookCallOutcome, WebhookCalls, WebhookInfo, WebhookPost, WebhooksState,
};

/// One inbound webhook as Settings lists it. Times are epoch milliseconds.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WebhookView {
    pub id: String,
    pub name: String,
    pub url: String,
    pub custom_domain: Option<String>,
    pub has_secret: bool,
    pub prompt: Option<String>,
    pub chat_id: Option<String>,
    pub bot_id: Option<String>,
    pub post: Option<WebhookPost>,
    pub enabled: bool,
    pub last_triggered_at: Option<u64>,
    pub created_at: u64,
    pub updated_at: u64,
}

impl From<WebhookInfo> for WebhookView {
    fn from(info: WebhookInfo) -> Self {
        Self {
            id: info.id,
            name: info.name,
            url: info.url,
            custom_domain: info.custom_domain,
            has_secret: info.has_secret,
            prompt: info.prompt,
            chat_id: info.chat_id,
            bot_id: info.bot_id,
            post: info.post,
            enabled: info.enabled,
            last_triggered_at: info.last_triggered_at.map(epoch_ms),
            created_at: epoch_ms(info.created_at),
            updated_at: epoch_ms(info.updated_at),
        }
    }
}

/// One call in a webhook's log. The time is epoch milliseconds.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WebhookCallView {
    pub id: i64,
    pub at: u64,
    pub address: Option<String>,
    pub agent: Option<String>,
    pub event: Option<String>,
    pub outcome: WebhookCallOutcome,
    pub payload: Option<String>,
}

impl From<WebhookCall> for WebhookCallView {
    fn from(call: WebhookCall) -> Self {
        Self {
            id: call.id,
            at: epoch_ms(call.at),
            address: call.address,
            agent: call.agent,
            event: call.event,
            outcome: call.outcome,
            payload: call.payload,
        }
    }
}

/// One page of a webhook's log, newest first.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WebhookCallsView {
    pub calls: Vec<WebhookCallView>,
    pub more: bool,
}

impl From<WebhookCalls> for WebhookCallsView {
    fn from(page: WebhookCalls) -> Self {
        Self {
            calls: page.calls.into_iter().map(WebhookCallView::from).collect(),
            more: page.more,
        }
    }
}

/// The server's public URL, local HTTP origin, and webhooks.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WebhooksStateView {
    pub public_url: Option<String>,
    pub http_listen: Option<String>,
    pub webhooks: Vec<WebhookView>,
}

impl From<WebhooksState> for WebhooksStateView {
    fn from(state: WebhooksState) -> Self {
        Self {
            public_url: state.public_url,
            http_listen: state.http_listen,
            webhooks: state.webhooks.into_iter().map(WebhookView::from).collect(),
        }
    }
}

/// Created webhook plus any generated secret (shown once).
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CreatedWebhookView {
    pub webhook: WebhookView,
    pub generated_secret: Option<String>,
}

impl From<CreatedWebhook> for CreatedWebhookView {
    fn from(created: CreatedWebhook) -> Self {
        Self {
            webhook: WebhookView::from(created.webhook),
            generated_secret: created.generated_secret,
        }
    }
}

/// Lists the server's public URL and the user's webhooks; `None` on servers
/// from before webhooks support.
#[tauri::command]
pub async fn list_webhooks(thingy: Service<'_>) -> Result<Option<WebhooksStateView>> {
    match thingy.call(ListWebhooks {}).await {
        Ok(state) => Ok(Some(WebhooksStateView::from(state))),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn create_webhook(
    thingy: Service<'_>,
    name: String,
    custom_domain: Option<String>,
    secret: Option<SecretText>,
    generate_secret: bool,
    prompt: Option<String>,
    bot_id: Option<String>,
    post: Option<WebhookPost>,
    chat_id: Option<String>,
) -> Result<CreatedWebhookView> {
    let request = CreateWebhook {
        name: name.trim().to_owned(),
        custom_domain: tidy_text(custom_domain),
        secret: secret.and_then(tidy_secret),
        generate_secret,
        prompt: tidy_text(prompt),
        chat_id: tidy_text(chat_id),
        bot_id: tidy_text(bot_id),
        post,
    };

    plain(thingy.call(request).await).map(CreatedWebhookView::from)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn update_webhook(
    thingy: Service<'_>,
    id: String,
    name: Option<String>,
    custom_domain: Option<String>,
    clear_custom_domain: bool,
    secret: Option<SecretText>,
    clear_secret: bool,
    prompt: Option<String>,
    clear_prompt: bool,
    bot_id: Option<String>,
    clear_bot: Option<bool>,
    enabled: Option<bool>,
    post: Option<WebhookPost>,
    chat_id: Option<String>,
    clear_post: Option<bool>,
) -> Result<WebhookView> {
    let request = UpdateWebhook {
        id,
        name: tidy_text(name),
        custom_domain: tidy_text(custom_domain),
        clear_custom_domain,
        secret: secret.and_then(tidy_secret),
        clear_secret,
        prompt: tidy_text(prompt),
        clear_prompt,
        bot_id: tidy_text(bot_id),
        clear_bot: clear_bot.unwrap_or(false),
        enabled,
        post,
        chat_id: tidy_text(chat_id),
        clear_post: clear_post.unwrap_or(false),
    };

    plain(thingy.call(request).await).map(WebhookView::from)
}

#[tauri::command]
pub async fn delete_webhook(thingy: Service<'_>, id: String) -> Result<()> {
    plain(thingy.call(DeleteWebhook { id }).await)
}

/// A page of the calls of webhook `id`, those before call `before` or the latest; `None` on
/// servers from before the log.
#[tauri::command]
pub async fn list_webhook_calls(
    thingy: Service<'_>,
    id: String,
    before: Option<i64>,
) -> Result<Option<WebhookCallsView>> {
    let request = ListWebhookCalls {
        webhook: id,
        before,
    };
    match thingy.call(request).await {
        Err(e) if unknown_op(&e) => Ok(None),
        answer => plain(answer).map(|page| Some(WebhookCallsView::from(page))),
    }
}

#[tauri::command]
pub async fn set_public_url(thingy: Service<'_>, url: Option<String>) -> Result<Option<String>> {
    plain(
        thingy
            .call(SetPublicUrl {
                url: tidy_text(url),
            })
            .await,
    )
}

/// How the server is published on Cloudflare; `None` on servers from before it.
#[tauri::command]
pub async fn get_cloudflare(thingy: Service<'_>) -> Result<Option<CloudflareState>> {
    thingy.cloudflare().await
}

/// Signs in with Cloudflare in the browser, and answers once it came back.
#[tauri::command]
pub async fn connect_cloudflare(thingy: Service<'_>) -> Result<CloudflareState> {
    thingy.connect_cloudflare().await
}

#[tauri::command]
pub async fn publish_on_cloudflare(
    thingy: Service<'_>,
    zone: String,
    name: String,
    replace: bool,
) -> Result<CloudflarePublished> {
    thingy.publish_on_cloudflare(zone, name, replace).await
}

#[tauri::command]
pub async fn stop_cloudflare(thingy: Service<'_>) -> Result<CloudflareState> {
    thingy.stop_cloudflare().await
}

#[tauri::command]
pub async fn restart_cloudflare(thingy: Service<'_>) -> Result<CloudflareState> {
    thingy.restart_cloudflare().await
}

#[tauri::command]
pub async fn sign_out_cloudflare(thingy: Service<'_>) -> Result<CloudflareState> {
    thingy.sign_out_cloudflare().await
}

#[tauri::command]
pub async fn set_cloudflare_assistant(thingy: Service<'_>, on: bool) -> Result<CloudflareState> {
    thingy.set_cloudflare_assistant(on).await
}

#[tauri::command]
pub async fn remove_cloudflare(thingy: Service<'_>, forget: bool) -> Result<CloudflareState> {
    thingy.remove_cloudflare(forget).await
}

fn tidy_text(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn tidy_secret(value: SecretText) -> Option<SecretText> {
    match value.expose().trim() {
        "" => None,
        text => Some(SecretText::new(text)),
    }
}

fn plain<T>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(
            "That webhook is gone. It may have been deleted elsewhere.".into(),
        )),
        answer => answer,
    }
}
