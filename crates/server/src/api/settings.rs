//! Apps, models, agents and what each app may do.

use super::Reply;
use crate::app::TurnKind;
use crate::{
    agent::compaction,
    api::router::Cx,
    apps::custom_mcp::{icon, is_custom},
    apps::email,
    apps::feeds,
    apps::permissions,
    apps::permissions::ServerTool,
    apps::valid_slug,
    apps::{CatalogApp, catalog_app},
    memory::profile,
    protocol::*,
    store::Feed,
    voice::stt::Languages,
};
use secrecy::SecretString;

pub(super) async fn list_apps(
    cx: Cx,
    ListApps { telegram }: ListApps,
) -> Reply<Vec<AppIntegration>> {
    let apps = cx.user.apps_for(telegram).await?;
    // The first moment the server sees a mailbox or Slack connected through OAuth.
    let feeds: Vec<Feed> = apps
        .iter()
        .filter(|app| app.connected)
        .filter_map(|app| app.slug.parse::<Feed>().ok())
        .collect();
    if !feeds.is_empty() {
        feeds::spawn_sync(&cx.app, &cx.user, feeds);
    }

    let connected: Vec<String> = apps
        .iter()
        .filter(|app| app.connected)
        .map(|app| app.slug.clone())
        .collect();
    profile::spawn(&cx.app, &cx.user, &connected);
    Ok(apps)
}

pub(super) async fn search_apps(
    cx: Cx,
    SearchApps { query, telegram }: SearchApps,
) -> Reply<Vec<AppIntegration>> {
    cx.user.search_apps(&query, telegram).await
}

pub(super) async fn get_composio_integration(
    cx: Cx,
    _: GetComposioIntegration,
) -> Reply<ComposioIntegration> {
    cx.user.composio_integration().await
}

pub(super) async fn set_composio_integration(
    cx: Cx,
    SetComposioIntegration { api_key }: SetComposioIntegration,
) -> Reply<ComposioIntegration> {
    let secret = api_key.map(|text| SecretString::from(text.expose().to_owned()));
    cx.user.set_composio_integration(secret).await
}

/// Whose Firecrawl key the caller's chats use.
pub(super) async fn get_firecrawl_integration(
    cx: Cx,
    _: GetFirecrawlIntegration,
) -> Reply<FirecrawlIntegration> {
    cx.user
        .firecrawl_integration(cx.app.has_firecrawl_key(&cx.user))
        .await
}

/// Saves or removes the caller's own Firecrawl key.
pub(super) async fn set_firecrawl_integration(
    cx: Cx,
    SetFirecrawlIntegration { api_key }: SetFirecrawlIntegration,
) -> Reply<FirecrawlIntegration> {
    let secret = api_key.map(|text| SecretString::from(text.expose().to_owned()));
    cx.user.set_firecrawl_key(secret).await?;
    cx.user
        .firecrawl_integration(cx.app.has_firecrawl_key(&cx.user))
        .await
}

pub(super) async fn connect_app(cx: Cx, ConnectApp { slug }: ConnectApp) -> Reply<ConnectLink> {
    cx.user.connect_app(&slug).await
}

pub(super) async fn disconnect_app(cx: Cx, DisconnectApp { slug }: DisconnectApp) -> Reply<()> {
    cx.user.disconnect_app(&slug).await
}

pub(super) async fn get_models(cx: Cx, _: GetModels) -> Reply<Models> {
    Ok(picker(&cx))
}

/// What older apps show: no choices, so they hide their picker, and the server's pick.
fn picker(cx: &Cx) -> Models {
    cx.app.models.for_picker(
        &cx.app.model_for(cx.user.id(), TurnKind::Chat),
        cx.app.thinking_for(cx.user.id(), TurnKind::Chat),
    )
}

/// The models the assistant runs on, and whether the caller owns it and may change them.
pub(super) async fn get_owner_models(cx: Cx, _: GetOwnerModels) -> Reply<OwnerModels> {
    Ok(cx.app.owner_models(&cx.user).await?)
}

/// What is left of the server's OpenRouter balance, ElevenLabs allowance,
/// and connected ChatGPT plan summary.
pub(super) async fn get_credits(cx: Cx, _: GetCredits) -> Reply<Credits> {
    Ok(cx.app.credits(&cx.user).await)
}

/// What the server's OpenRouter key spent, and the caller's chat's usage.
pub(super) async fn get_usage_details(
    cx: Cx,
    GetUsageDetails { session_id }: GetUsageDetails,
) -> Reply<UsageDetails> {
    Ok(cx.app.usage_details(&cx.user, session_id).await?)
}

/// The caller's model use per agent.
pub(super) async fn get_agent_metrics(cx: Cx, _: GetAgentMetrics) -> Reply<AgentMetrics> {
    Ok(cx.app.store.agent_metrics(cx.user.id()).await?)
}

/// Most time spans one breakdown counts tokens in.
const MAX_USAGE_SPANS: usize = 400;

/// The caller's model use over time.
pub(super) async fn get_usage_breakdown(cx: Cx, asked: GetUsageBreakdown) -> Reply<UsageBreakdown> {
    let spans = asked.starts.len();

    if spans == 0 || spans > MAX_USAGE_SPANS || !asked.starts.is_sorted_by(|a, b| a < b) {
        return Err(ApiError::bad_request(
            "The time spans must be 1 to 400 rising times.",
        ));
    }

    if asked
        .until
        .is_some_and(|until| asked.starts.last() >= Some(&until))
    {
        return Err(ApiError::bad_request(
            "The end must be after the last time span starts.",
        ));
    }

    Ok(cx.app.store.usage_breakdown(cx.user.id(), &asked).await?)
}

/// What background agents changed for the caller.
pub(super) async fn list_agent_log(
    cx: Cx,
    ListAgentLog { before }: ListAgentLog,
) -> Reply<AgentLogPage> {
    Ok(cx.app.store.agent_log(cx.user.id(), before).await?)
}

/// The OpenRouter models the owner may pick.
pub(super) async fn list_owner_model_choices(
    cx: Cx,
    _: ListOwnerModelChoices,
) -> Reply<OwnerModelChoices> {
    Ok(cx.app.owner_model_choices(&cx.user).await)
}

/// The owner tries a model with a tiny probe request.
pub(super) async fn test_owner_model(
    cx: Cx,
    TestOwnerModel { model, kind }: TestOwnerModel,
) -> Reply<ModelTest> {
    cx.app.test_owner_model(&cx.user, &model, kind).await
}

/// The owner picks the model for a kind of turn.
pub(super) async fn set_owner_model(
    cx: Cx,
    SetOwnerModel { kind, model }: SetOwnerModel,
) -> Reply<OwnerModels> {
    cx.app
        .set_owner_model(&cx.user, kind, model.as_deref())
        .await
}

/// The models that hear and speak for the assistant, and those the owner may pick.
pub(super) async fn get_voice_models(cx: Cx, _: GetVoiceModels) -> Reply<VoiceModels> {
    Ok(cx.app.voice_models(&cx.user).await?)
}

/// The logo of a model maker.
pub(super) async fn get_maker_icon(
    cx: Cx,
    GetMakerIcon { vendor }: GetMakerIcon,
) -> Reply<Option<String>> {
    Ok(cx.app.maker_icons.get(&vendor).await)
}

/// The icon a linked site's page declares, for a site with no `/favicon.ico`.
pub(super) async fn find_site_icon(
    _: Cx,
    FindSiteIcon { site }: FindSiteIcon,
) -> Reply<Option<String>> {
    Ok(icon::declared(&site).await)
}

/// The owner picks what hears them, or what speaks and its voice.
pub(super) async fn set_voice_model(
    cx: Cx,
    SetVoiceModel { job, model, voice }: SetVoiceModel,
) -> Reply<VoiceModels> {
    cx.app.set_voice_model(&cx.user, job, model, voice).await
}

/// The owner picks how long a job thinks.
pub(super) async fn set_job_thinking(
    cx: Cx,
    SetJobThinking { kind, thinking }: SetJobThinking,
) -> Reply<OwnerModels> {
    cx.app.set_job_thinking(&cx.user, kind, thinking).await
}

/// Connected status of ChatGPT plan usage and OpenRouter on this server.
pub(super) async fn get_provider_auth(cx: Cx, _: GetProviderAuth) -> Reply<ProviderAuthStatus> {
    Ok(cx.app.provider_auth_status(&cx.user).await?)
}

/// Starts a ChatGPT or OpenRouter OAuth flow for the desktop app's loopback callback.
pub(super) async fn start_provider_auth(
    cx: Cx,
    StartProviderAuth {
        provider,
        redirect_uri,
    }: StartProviderAuth,
) -> Reply<ProviderAuthStart> {
    cx.app
        .start_provider_auth(&cx.user, provider, &redirect_uri)
        .await
}

/// Completes a ChatGPT or OpenRouter OAuth flow and activates the provider live.
pub(super) async fn finish_provider_auth(
    cx: Cx,
    FinishProviderAuth {
        provider,
        code,
        state,
        client_id,
    }: FinishProviderAuth,
) -> Reply<ProviderAuthStatus> {
    cx.app
        .finish_provider_auth(&cx.user, provider, &code, &state, client_id.as_deref())
        .await
}

/// Disconnects a ChatGPT or OpenRouter OAuth provider from this server.
pub(super) async fn disconnect_provider_auth(
    cx: Cx,
    DisconnectProviderAuth { provider }: DisconnectProviderAuth,
) -> Reply<ProviderAuthStatus> {
    cx.app.disconnect_provider_auth(&cx.user, provider).await
}

/// The owner lets chats run on a direct service, or keeps them off it.
pub(super) async fn set_direct_chat(
    cx: Cx,
    SetDirectChat { service, allowed }: SetDirectChat,
) -> Reply<ProviderAuthStatus> {
    cx.app.set_direct_chat(&cx.user, service, allowed).await
}

/// The owner lets chat models run on OpenRouter, or keeps them off it.
pub(super) async fn set_openrouter_chat(
    cx: Cx,
    SetOpenRouterChat { allowed }: SetOpenRouterChat,
) -> Reply<ProviderAuthStatus> {
    cx.app.set_openrouter_chat(&cx.user, allowed).await
}

/// The owner lets image or video generation run on OpenRouter or a service key, or turns it off.
pub(super) async fn set_provider_media(
    cx: Cx,
    SetProviderMedia {
        service,
        kind,
        allowed,
    }: SetProviderMedia,
) -> Reply<ProviderAuthStatus> {
    cx.app
        .set_provider_media(&cx.user, service, kind, allowed)
        .await
}

/// Configurable server API keys (Firecrawl, ElevenLabs, Mistral, OpenAI, Google).
pub(super) async fn get_server_keys(cx: Cx, _: GetServerKeys) -> Reply<ServerKeysStatus> {
    Ok(cx.app.server_keys_status(&cx.user).await?)
}

/// Saves or clears a configurable server API key and activates it live.
pub(super) async fn set_server_key(
    cx: Cx,
    SetServerKey { service, api_key }: SetServerKey,
) -> Reply<ServerKeysStatus> {
    let secret = api_key.map(|text| SecretString::from(text.expose().to_owned()));
    cx.app.set_server_key(&cx.user, service, secret).await
}

/// The languages the caller speaks to Thingy.
pub(super) async fn get_speaking_languages(
    cx: Cx,
    _: GetSpeakingLanguages,
) -> Reply<SpeakingLanguages> {
    Ok(cx.user.speaking_languages().await?)
}

/// The caller speaks only the languages picked, or none for automatic.
pub(super) async fn set_speaking_languages(
    cx: Cx,
    SetSpeakingLanguages { languages }: SetSpeakingLanguages,
) -> Reply<SpeakingLanguages> {
    let languages = Languages::try_from(languages.as_slice())
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    cx.user.set_speaking_languages(&languages).await?;
    Ok(cx.user.speaking_languages().await?)
}

/// What the caller wrote for the assistant.
pub(super) async fn get_custom_instructions(cx: Cx, _: GetCustomInstructions) -> Reply<String> {
    Ok(cx.user.custom_instructions().await?)
}

/// Saves what the caller wrote for the assistant; empty text removes it.
pub(super) async fn set_custom_instructions(
    cx: Cx,
    SetCustomInstructions { text }: SetCustomInstructions,
) -> Reply<String> {
    let text = text.trim();

    if text.len() > MAX_CUSTOM_INSTRUCTIONS_BYTES {
        return Err(ApiError::bad_request("Instructions must be at most 16 KB."));
    }

    cx.user.set_custom_instructions(text).await?;
    Ok(cx.user.custom_instructions().await?)
}

/// When the caller's chats compact on their own.
pub(super) async fn get_compaction_settings(
    cx: Cx,
    _: GetCompactionSettings,
) -> Reply<CompactionSettings> {
    Ok(cx.app.store.compaction_settings(cx.user.id()).await?)
}

/// Saves when the caller's chats compact on their own.
pub(super) async fn set_compaction_settings(
    cx: Cx,
    SetCompactionSettings { settings }: SetCompactionSettings,
) -> Reply<CompactionSettings> {
    if let Some(refusal) = compaction::refusal(&settings) {
        return Err(ApiError::bad_request(refusal));
    }

    cx.user.set_compaction_settings(&settings).await?;
    Ok(cx.app.store.compaction_settings(cx.user.id()).await?)
}

/// How closely a memory must match before automatic recall includes it.
pub(super) async fn get_recall_sensitivity(
    cx: Cx,
    _: GetRecallSensitivity,
) -> Reply<RecallSensitivity> {
    Ok(cx.user.recall_sensitivity().await?)
}

/// Saves how closely a memory must match before automatic recall includes it.
pub(super) async fn set_recall_sensitivity(
    cx: Cx,
    SetRecallSensitivity { sensitivity }: SetRecallSensitivity,
) -> Reply<RecallSensitivity> {
    if sensitivity == RecallSensitivity::Unknown {
        return Err(ApiError::bad_request(
            "Pick off, strict, balanced or broad.",
        ));
    }

    cx.user.set_recall_sensitivity(sensitivity).await?;
    Ok(cx.user.recall_sensitivity().await?)
}

/// Accepted and ignored: the server picks the model.
pub(super) async fn set_model(cx: Cx, _: SetModel) -> Reply<Models> {
    Ok(picker(&cx))
}

/// Accepted and ignored: the server picks the thinking.
pub(super) async fn set_thinking(cx: Cx, _: SetThinking) -> Reply<Models> {
    Ok(picker(&cx))
}

/// Accepted and ignored: Auto follows the server's config.
pub(super) async fn set_auto_model(cx: Cx, _: SetAutoModel) -> Reply<Models> {
    Ok(picker(&cx))
}

/// The per-prompt agents are gone: the list is empty and they are off.
pub(super) async fn get_agents(_: Cx, _: GetAgents) -> Reply<Agents> {
    Ok(no_agents())
}

/// Accepted and ignored: there are no agents to turn on.
pub(super) async fn set_agents(_: Cx, _: SetAgents) -> Reply<Agents> {
    Ok(no_agents())
}

fn no_agents() -> Agents {
    Agents {
        enabled: false,
        agents: Vec::new(),
    }
}

/// Every tool offered for the catalog app `app`; none when it does not answer, so
/// Settings still shows the catalog's.
async fn catalog_offers(cx: &Cx, app: &CatalogApp) -> Vec<ServerTool> {
    match app.kind {
        AppKind::Composio {} => cx
            .user
            .composio_toolkit_tools(app.slug)
            .await
            .unwrap_or_default(),
        AppKind::Telegram {} => cx.user.telegram_server_tools().await.unwrap_or_default(),
        AppKind::Fastmail {} => Vec::new(),
    }
}

pub(super) async fn get_app_permissions(
    cx: Cx,
    GetAppPermissions { slug }: GetAppPermissions,
) -> Reply<AppPermissions> {
    let rules = cx.user.app_rules().await?;

    if let Some(app) = catalog_app(&slug) {
        let offered = catalog_offers(&cx, app).await;
        return Ok(permissions::app_permissions(app, &offered, &rules));
    }

    if valid_slug(&slug) {
        let tools = cx.user.composio_toolkit_tools(&slug).await?;
        return Ok(permissions::added_permissions(&slug, &tools, &rules));
    }

    Err(ApiError::NotFound {})
}

pub(super) async fn set_app_permissions(cx: Cx, req: SetAppPermissions) -> Reply<()> {
    let row = if req.slug == permissions::MAC_APP {
        permissions::tools_row(
            &req.slug,
            req.level,
            req.allowed,
            &permissions::mac_actions(),
        )
    } else if is_custom(&req.slug) {
        let known = permissions::added_actions(&cx.user.server_tools(&req.slug).await?);
        permissions::tools_row(
            &req.slug.to_ascii_lowercase(),
            req.level,
            req.allowed,
            &known,
        )
    } else if let Some(app) = catalog_app(&req.slug) {
        permissions::row(app, req.level, req.allowed)
    } else if valid_slug(&req.slug) {
        let known = permissions::added_actions(&cx.user.composio_toolkit_tools(&req.slug).await?);
        permissions::tools_row(&req.slug, req.level, req.allowed, &known)
    } else {
        return Err(ApiError::NotFound {});
    };
    Ok(cx.user.save_app_permissions(&row).await?)
}

/// One email an approval card names, read whole for the reader. A read that fails, such as
/// for an email deleted since, is `Conflict`, never the mailbox's own answer.
pub(super) async fn read_email(cx: Cx, ReadEmail { email }: ReadEmail) -> Reply<Email> {
    if email.app == MailApp::Unknown || email.id.trim().is_empty() {
        return Err(ApiError::bad_request("not an email Thingy can read"));
    }

    email::read_email(&cx.user, &email).await.map_err(|error| {
        log::debug!("email: unable to read a {} email: {error:#}", email.app);
        ApiError::Conflict {
            message: "Could not read this email".to_owned(),
        }
    })
}

/// One file of an email the reader shows, downloaded without asking first.
pub(super) async fn get_email_attachment(
    cx: Cx,
    request: GetEmailAttachment,
) -> Reply<EmailAttachmentData> {
    email_attachment(cx.user.as_ref(), request).await
}

/// `get_email_attachment` from `mailboxes`: a reason the app can show when it fails, never the
/// mailbox's own answer.
async fn email_attachment(
    mailboxes: &impl email::Mailboxes,
    GetEmailAttachment {
        email,
        attachment,
        name,
    }: GetEmailAttachment,
) -> Reply<EmailAttachmentData> {
    use email::AttachmentError;

    email::email_attachment(mailboxes, &email, &attachment, &name)
        .await
        .map_err(|error| match error {
            AttachmentError::Invalid => ApiError::bad_request("not a file Thingy can download"),
            AttachmentError::TooLarge => ApiError::bad_request(format!(
                "This file is larger than {} MB, more than Thingy downloads from an email",
                MAX_EMAIL_ATTACHMENT >> 20
            )),
            AttachmentError::NotFromFastmail => ApiError::Conflict {
                message: "Fastmail gives Thingy only PDFs and pictures from an email".to_owned(),
            },
            AttachmentError::Unread(error) => {
                log::debug!(
                    "email: unable to download a {} attachment: {error:#}",
                    email.app
                );
                ApiError::Conflict {
                    message: "Could not download this file".to_owned(),
                }
            }
        })
}

pub(super) async fn get_app_tools(cx: Cx, GetAppTools { slug }: GetAppTools) -> Reply<AppTools> {
    if slug == permissions::MAC_APP {
        return Ok(permissions::mac_tools(&cx.user.app_rules().await?));
    }

    if is_custom(&slug) {
        let tools = cx.user.server_tools(&slug).await?;
        let rules = cx.user.app_rules().await?;
        return Ok(permissions::added_tools(
            &slug.to_ascii_lowercase(),
            &tools,
            &rules,
        ));
    }

    if let Some(app) = catalog_app(&slug) {
        let offered = catalog_offers(&cx, app).await;
        let rules = cx.user.app_rules().await?;
        return Ok(permissions::app_tools(app, &offered, &rules));
    }

    if valid_slug(&slug) {
        let tools = cx.user.composio_toolkit_tools(&slug).await?;
        let rules = cx.user.app_rules().await?;
        return Ok(permissions::added_tools(&slug, &tools, &rules));
    }

    Err(ApiError::NotFound {})
}

pub(super) async fn refresh_app_tools(
    cx: Cx,
    RefreshAppTools { slug }: RefreshAppTools,
) -> Reply<AppTools> {
    if slug == permissions::MAC_APP {
        return Ok(permissions::mac_tools(&cx.user.app_rules().await?));
    }

    if is_custom(&slug) {
        let _ = cx.user.reconnect_custom_mcp(&slug, None).await?;
        let tools = cx.user.server_tools(&slug).await?;
        let rules = cx.user.app_rules().await?;
        return Ok(permissions::added_tools(
            &slug.to_ascii_lowercase(),
            &tools,
            &rules,
        ));
    }

    if let Some(app) = catalog_app(&slug) {
        let offered = match app.kind {
            AppKind::Composio {} => cx.user.refresh_composio_toolkit_tools(app.slug).await?,
            AppKind::Telegram {} => cx.user.telegram_server_tools().await.unwrap_or_default(),
            AppKind::Fastmail {} => Vec::new(),
        };
        let rules = cx.user.app_rules().await?;
        return Ok(permissions::app_tools(app, &offered, &rules));
    }

    if valid_slug(&slug) {
        let tools = cx.user.refresh_composio_toolkit_tools(&slug).await?;
        let rules = cx.user.app_rules().await?;
        return Ok(permissions::added_tools(&slug, &tools, &rules));
    }

    Err(ApiError::NotFound {})
}

pub(super) async fn start_app_auth(
    cx: Cx,
    StartAppAuth { slug, redirect_uri }: StartAppAuth,
) -> Reply<ConnectLink> {
    cx.user.start_app_auth(&slug, &redirect_uri, false).await
}

pub(super) async fn start_telegram_auth(
    cx: Cx,
    StartTelegramAuth { phone, add }: StartTelegramAuth,
) -> Reply<TelegramAuthStep> {
    cx.user.start_telegram_auth(&phone, add).await
}

pub(super) async fn submit_telegram_code(
    cx: Cx,
    SubmitTelegramCode { account_id, code }: SubmitTelegramCode,
) -> Reply<TelegramAuthStep> {
    cx.user.submit_telegram_code(&account_id, &code).await
}

pub(super) async fn submit_telegram_password(
    cx: Cx,
    SubmitTelegramPassword {
        account_id,
        password,
    }: SubmitTelegramPassword,
) -> Reply<TelegramAuthStep> {
    cx.user
        .submit_telegram_password(&account_id, password)
        .await
}

pub(super) async fn list_app_accounts(
    cx: Cx,
    ListAppAccounts { slug }: ListAppAccounts,
) -> Reply<Vec<AppAccount>> {
    cx.user.app_accounts(&slug).await
}

pub(super) async fn add_app_account(
    cx: Cx,
    AddAppAccount { slug, redirect_uri }: AddAppAccount,
) -> Reply<ConnectLink> {
    cx.user.start_app_auth(&slug, &redirect_uri, true).await
}

pub(super) async fn remove_app_account(
    cx: Cx,
    RemoveAppAccount { slug, id }: RemoveAppAccount,
) -> Reply<()> {
    cx.user.remove_app_account(&slug, &id).await
}

pub(super) async fn finish_app_auth(cx: Cx, req: FinishAppAuth) -> Reply<()> {
    cx.user
        .finish_app_auth(&req.slug, &req.code, &req.state, req.issuer.as_deref())
        .await
}

pub(super) async fn list_mcp_servers(cx: Cx, _: ListMcpServers) -> Reply<Vec<McpServer>> {
    let servers = cx.user.list_custom_mcp().await?;
    let connected: Vec<String> = servers
        .iter()
        .filter(|server| server.connected)
        .map(|server| server.id.clone())
        .collect();
    profile::spawn(&cx.app, &cx.user, &connected);
    Ok(servers)
}

pub(super) async fn add_mcp_server(
    cx: Cx,
    AddMcpServer {
        name,
        url,
        redirect_uri,
        token,
    }: AddMcpServer,
) -> Reply<McpConnect> {
    let token = token.map(|token| SecretString::from(token.expose()));
    cx.user
        .add_custom_mcp(&name, &url, token, redirect_uri.as_deref())
        .await
}

pub(super) async fn add_mcp_server_with(
    cx: Cx,
    AddMcpServerWith {
        name,
        mut transport,
        redirect_uri,
    }: AddMcpServerWith,
) -> Reply<McpConnect> {
    // "This Mac" is the computer that asks, not the one linked last.
    if let McpTransport::Stdio {
        place: McpPlace::Mac,
        computer: computer @ None,
        ..
    }
    | McpTransport::StdioWithSecrets {
        place: McpPlace::Mac,
        computer: computer @ None,
        ..
    } = &mut transport
    {
        *computer = cx
            .user
            .computers()
            .await?
            .iter()
            .any(|known| known.id == cx.key)
            .then(|| cx.key.to_string());
    }

    cx.user
        .add_custom_mcp_with(&name, transport, redirect_uri.as_deref())
        .await
}

pub(super) async fn set_mcp_auth(
    cx: Cx,
    SetMcpAuth {
        id,
        auth,
        redirect_uri,
    }: SetMcpAuth,
) -> Reply<McpConnect> {
    cx.user
        .set_custom_mcp_auth(&id, auth, redirect_uri.as_deref())
        .await
}

pub(super) async fn set_mcp_proxy(
    cx: Cx,
    SetMcpProxy { id, proxy }: SetMcpProxy,
) -> Reply<McpServer> {
    cx.user.set_custom_mcp_proxy(&id, proxy).await
}

pub(super) async fn set_mcp_computer(
    cx: Cx,
    SetMcpComputer { id, computer }: SetMcpComputer,
) -> Reply<McpServer> {
    cx.user.set_mcp_computer(&id, &computer).await
}

pub(super) async fn use_rayfish_for_mcp(
    cx: Cx,
    UseRayfishForMcp { id }: UseRayfishForMcp,
) -> Reply<McpServer> {
    cx.user.use_rayfish_for_mcp(&id).await
}

pub(super) async fn use_tailscale_for_mcp(
    cx: Cx,
    UseTailscaleForMcp { id }: UseTailscaleForMcp,
) -> Reply<McpServer> {
    cx.user.use_tailscale_for_mcp(&id).await
}

pub(super) async fn get_tailscale(cx: Cx, _: GetTailscale) -> Reply<TailscaleState> {
    Ok(cx.user.tailscale_state().await)
}

pub(super) async fn get_kitesurf(cx: Cx, _: GetKitesurf) -> Reply<KitesurfState> {
    Ok(cx.app.kitesurf_state(&cx.user).await?)
}

pub(super) async fn set_kitesurf(
    cx: Cx,
    SetKitesurf { enabled }: SetKitesurf,
) -> Reply<KitesurfState> {
    cx.app.set_kitesurf(&cx.user, enabled).await
}

pub(super) async fn sign_in_tailscale(cx: Cx, _: SignInTailscale) -> Reply<TailscaleState> {
    cx.user.sign_in_tailscale().await
}

pub(super) async fn sign_out_tailscale(cx: Cx, _: SignOutTailscale) -> Reply<TailscaleState> {
    cx.user.sign_out_tailscale().await
}

pub(super) async fn get_onepassword(cx: Cx, _: GetOnePassword) -> Reply<OnePasswordState> {
    cx.user.onepassword_state().await
}

pub(super) async fn set_onepassword(
    cx: Cx,
    SetOnePassword { token }: SetOnePassword,
) -> Reply<OnePasswordState> {
    let secret = token.map(|s| secrecy::SecretString::from(s.expose().to_owned()));
    cx.user.set_onepassword(secret).await
}

pub(super) async fn refresh_onepassword(cx: Cx, _: RefreshOnePassword) -> Reply<OnePasswordState> {
    cx.user.refresh_onepassword().await
}

pub(super) async fn get_rayfish(cx: Cx, _: GetRayfish) -> Reply<RayfishState> {
    Ok(cx.user.rayfish_state().await)
}

pub(super) async fn create_rayfish_network(
    cx: Cx,
    CreateRayfishNetwork { name }: CreateRayfishNetwork,
) -> Reply<RayfishState> {
    cx.user.create_rayfish_network(&name).await
}

pub(super) async fn join_rayfish_network(
    cx: Cx,
    JoinRayfishNetwork { code }: JoinRayfishNetwork,
) -> Reply<RayfishState> {
    cx.user.join_rayfish_network(&code).await
}

pub(super) async fn invite_to_rayfish_network(
    cx: Cx,
    InviteToRayfishNetwork { network }: InviteToRayfishNetwork,
) -> Reply<RayfishInvite> {
    cx.user.invite_to_rayfish_network(&network).await
}

pub(super) async fn leave_rayfish_network(
    cx: Cx,
    LeaveRayfishNetwork { network }: LeaveRayfishNetwork,
) -> Reply<RayfishState> {
    cx.user.leave_rayfish_network(&network).await
}

pub(super) async fn rename_mcp_server(
    cx: Cx,
    RenameMcpServer { id, name }: RenameMcpServer,
) -> Reply<McpServer> {
    cx.user.rename_custom_mcp(&id, &name).await
}

pub(super) async fn connect_mcp_server(
    cx: Cx,
    ConnectMcpServer { id, redirect_uri }: ConnectMcpServer,
) -> Reply<McpConnect> {
    cx.user
        .reconnect_custom_mcp(&id, redirect_uri.as_deref())
        .await
}

pub(super) async fn finish_mcp_auth(cx: Cx, req: FinishMcpAuth) -> Reply<McpServer> {
    cx.user
        .finish_custom_mcp(&req.code, &req.state, req.issuer.as_deref())
        .await
}

pub(super) async fn list_mcp_tools(cx: Cx, ListMcpTools { id }: ListMcpTools) -> Reply<McpTools> {
    cx.user.list_mcp_tools(&id).await
}

pub(super) async fn set_mcp_tool(
    cx: Cx,
    SetMcpTool { id, tool, enabled }: SetMcpTool,
) -> Reply<McpTools> {
    cx.user.set_mcp_tool(&id, &tool, enabled).await
}

pub(super) async fn remove_mcp_server(
    cx: Cx,
    RemoveMcpServer { id }: RemoveMcpServer,
) -> Reply<()> {
    cx.user.remove_custom_mcp(&id).await
}

/// How the caller's calls to a model pick providers.
pub(super) async fn get_provider_routing(
    cx: Cx,
    GetProviderRouting { model }: GetProviderRouting,
) -> Reply<ProviderRoutingSettings> {
    cx.app.provider_routing(&cx.user, model.as_deref()).await
}

/// Saves how the caller's calls to a model pick providers.
pub(super) async fn set_provider_routing(
    cx: Cx,
    SetProviderRouting { routing, model }: SetProviderRouting,
) -> Reply<ProviderRoutingSettings> {
    cx.app
        .set_provider_routing(&cx.user, model.as_deref(), routing)
        .await
}

/// What the caller asks of every OpenRouter provider.
pub(super) async fn get_model_privacy(cx: Cx, _: GetModelPrivacy) -> Reply<ModelPrivacy> {
    cx.app.model_privacy(&cx.user).await
}

/// Saves what the caller asks of every OpenRouter provider.
pub(super) async fn set_model_privacy(
    cx: Cx,
    SetModelPrivacy { privacy }: SetModelPrivacy,
) -> Reply<ModelPrivacy> {
    cx.app.set_model_privacy(&cx.user, privacy).await
}

/// The OpenRouter endpoints serving a model.
pub(super) async fn list_model_endpoints(
    cx: Cx,
    ListModelEndpoints { model }: ListModelEndpoints,
) -> Reply<Vec<ModelEndpoint>> {
    cx.app.model_endpoints(&cx.user, model.as_deref()).await
}

/// Every model the server calls for the caller, by use case.
pub(super) async fn list_routed_models(cx: Cx, _: ListRoutedModels) -> Reply<RoutedModels> {
    Ok(cx.app.routed_models(&cx.user).await?)
}
