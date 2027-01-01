//! Starts the server: its config, model providers, background work and the apps' connections.

use super::login;
use anyhow::{Context, Result};
use flashmind::{
    llm::{MistralProvider, OpenRouterProvider},
    types::{AgentLlmConfig, LlmProvider, Model},
};
use iroh::SecretKey;
use secrecy::{ExposeSecret, SecretString};
use std::{
    io::{self, IsTerminal},
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};
use thingy_proto::logging::{self, RollingFile};
use thingy_server::{
    account::credentials::CredentialKey,
    account::instance,
    agent::{
        auth::{
            chatgpt::{self, ChatGptTokens, StoredChatGptAuth},
            openrouter,
        },
        cache_session::SharedCacheSessions,
        decision::{DecisionKeys, DecisionTool},
        direct::DirectService,
        metering::Metered,
        models::ModelChoices,
        provider::MultiProvider,
        routing::Routed,
    },
    api::{http, peer, web},
    app::{
        App, BackgroundModel, ConfigServiceKeys, ProviderAuthRuntime, ServerKeysRuntime,
        ServerTools, ShareTimes, Sharing, admin, build_realtime, build_speaker,
    },
    config::{self, Config},
    memory::{
        memories::embeddings::{EmbedderConfig, Embedders},
        watchers::WatcherKind,
    },
    protocol::{ModelUse, OpenRouterAuthSource, ReasoningLevel, ServerServiceKey},
    push::{
        Pulse,
        apns::Apns,
        fcm::Firebase,
        remote::{Fallback, RemotePush},
    },
    reports::{self, Reports},
    store::{Seat, Store},
    tools::{Transitous, search::SearchTool},
    voice::realtime::Brains,
};

/// Serves the apps until the process is told to stop.
pub async fn run(config_path: &Path) -> Result<()> {
    let config = Config::read(config_path)?;
    start_logging(&config)?;

    let model: Model = config.model.parse()?;
    let mut llm = AgentLlmConfig::new(model).with_reasoning(config.reasoning);
    // Reasoning shares this budget with the reply, and at high effort it can
    // use most of 8k before a long table is written.
    llm.max_tokens = Some(32_000);
    llm.provider_preferences = Some(config.routing.clone());

    // Loaded before the store credentials and provider cache sessions.
    let secret_key = config::load_secret_key(config.secret_key.as_deref())?;
    let credential_key = Arc::new(CredentialKey::derive(&secret_key));
    let store = Store::open(&config.database_url()?, Embedders::empty()).await?;

    // Without the folder, dashboards are read from the database as before.
    match store.keep_dashboards_in(&config.dashboards_dir()).await {
        Ok(0) => {}
        Ok(moved) => log::info!("dashboards: moved {moved} from the database to their folders"),
        Err(error) => log::warn!("dashboards: no folder to keep them in: {error:#}"),
    }

    let openrouter_config_present = config.provider_key.is_some();
    let saved_openrouter = match openrouter::load_key(&store, &credential_key).await {
        Ok(saved) => saved,
        Err(error) => {
            log::warn!("ignoring unreadable saved OpenRouter OAuth key: {error:#}");
            None
        }
    };
    let openrouter_config_disabled = store.openrouter_config_disabled().await.unwrap_or(false);
    let (mut openrouter_key, mut openrouter_source) = match saved_openrouter {
        Some(key) => (Some(key), OpenRouterAuthSource::Oauth),
        None if openrouter_config_disabled => (None, OpenRouterAuthSource::None),
        None => match config.provider_key.as_deref() {
            Some(key) => (Some(SecretString::from(key)), OpenRouterAuthSource::Config),
            None => (None, OpenRouterAuthSource::None),
        },
    };

    let mut chatgpt_auth: Option<StoredChatGptAuth> =
        match chatgpt::load_auth(&store, &credential_key, &Seat::Admin).await {
            Ok(saved) => saved,
            Err(error) => {
                log::warn!("ignoring unreadable saved ChatGPT OAuth session: {error:#}");
                None
            }
        };

    let grok_saved = store.grok_auth_sealed(&Seat::Admin).await?.is_some();

    if openrouter_key.is_none() && chatgpt_auth.is_none() && !grok_saved {
        if io::stdin().is_terminal() {
            match login::startup_provider_setup(&store, &credential_key).await {
                Ok(login::StartupChoice::ChatGpt(auth)) => chatgpt_auth = Some(auth),
                Ok(login::StartupChoice::OpenRouter(key)) => {
                    let _ = store.set_openrouter_config_disabled(false, "cli").await;
                    openrouter_key = Some(key);
                    openrouter_source = OpenRouterAuthSource::Oauth;
                }
                Ok(login::StartupChoice::Skip) => {}
                Err(error) => {
                    eprintln!("Provider setup did not complete: {error:#}");
                    eprintln!(
                        "Continuing startup. You can connect ChatGPT or OpenRouter in the desktop app or run `thingy-server login chatgpt|openrouter`."
                    );
                }
            }
        } else {
            log::info!(
                "no model provider configured yet: run `thingy-server login chatgpt` or \
                 `thingy-server login openrouter`, or connect a provider in Settings > Models"
            );
        }
    }

    let server_keys = Arc::new(
        ServerKeysRuntime::load(
            &store,
            &credential_key,
            &ConfigServiceKeys {
                firecrawl: config.firecrawl_key.as_deref().map(SecretString::from),
                elevenlabs: config.elevenlabs_key.clone(),
                mistral: config.mistral_key.clone(),
                openai: config.openai_key.as_deref().map(SecretString::from),
                google: config.google_key.clone(),
            },
        )
        .await,
    );
    let firecrawl_key = server_keys.key(ServerServiceKey::Firecrawl);
    let elevenlabs_key = server_keys.key(ServerServiceKey::ElevenLabs);
    let mistral_key = server_keys.key(ServerServiceKey::Mistral);
    let google_key = server_keys.key(ServerServiceKey::Google);
    let openai_key = server_keys
        .key(ServerServiceKey::OpenAi)
        .map(|k| k.expose_secret().to_owned());

    let mut embedder_config = EmbedderConfig::from_config(&config);
    embedder_config.openai_key = openai_key;
    embedder_config.google_key = google_key.clone();
    let embedders = Embedders::from_settings(
        &embedder_config,
        openrouter_key.as_ref().map(|k| k.expose_secret()),
    )?;
    store.set_embedders(embedders).await?;

    let openrouter_provider: Option<Arc<dyn LlmProvider>> = openrouter_key.as_ref().map(|key| {
        // Requests that send no routing of their own, such as a voice turn on a
        // model the config does not route, keep to the server's.
        Arc::new(
            OpenRouterProvider::new(key.expose_secret().to_owned())
                .with_provider_preferences(config.routing.clone()),
        ) as Arc<dyn LlmProvider>
    });
    let chatgpt_tokens = chatgpt_auth.map(|auth| {
        Arc::new(ChatGptTokens::new(
            Seat::Admin,
            auth,
            store.clone(),
            credential_key.clone(),
        ))
    });
    let multi = Arc::new(MultiProvider::new(
        store.access().clone(),
        openrouter_provider,
        chatgpt_tokens,
    ));
    multi.set_openrouter_chat(store.openrouter_chat().await?);
    for service in DirectService::ALL {
        multi.set_direct_chat(service, store.direct_chat(service).await?);
    }
    let provider_auth = ProviderAuthRuntime::with_openrouter_state(
        multi.clone(),
        openrouter_config_present,
        openrouter_source,
        openrouter_key.clone(),
        config.routing.clone(),
        embedder_config,
        config.decision_model.clone(),
    );
    // Before the first model list, which prices their models.
    for service in DirectService::ALL {
        provider_auth.set_chat_key(service, server_keys.key(service.key()))?;
    }
    let provider_auth = Arc::new(provider_auth);

    let cached = Arc::new(SharedCacheSessions::new(multi, &secret_key.public()));
    let metered = Arc::new(Metered::new(cached, store.clone()).await);
    // Outermost, so a retry after a leak is metered with its own provider.
    let provider = Arc::new(Routed::new(metered, store.clone(), config.routing.clone()));
    let models = ModelChoices::resolve(
        provider.as_ref(),
        llm.model.clone(),
        config.model_choices.clone(),
    )
    .await
    .with_routing(config.model_routing());

    let search = firecrawl_key
        .as_ref()
        .map(|key| SearchTool::new(key.expose_secret().to_owned()).map(Arc::new))
        .transpose()?;
    let decision = DecisionTool::connect(
        &DecisionKeys {
            openrouter: openrouter_key.clone(),
            google: google_key,
        },
        config.decision_model.as_deref(),
    )?
    .map(Arc::new);
    let vision_model = config
        .vision_model
        .as_deref()
        .map(str::parse::<Model>)
        .transpose()?;
    if config.has_login() {
        log::warn!(
            "[login] is no longer used: website sign-in was removed and this server has one \
             owner, the first app to connect or [instance] owner; remove it from the config"
        );
    }

    if config.sandbox_dir.is_some() {
        log::warn!(
            "sandbox_dir is no longer used: code and files go to the user's environment, a \
             node started with --workspace; remove it from the config"
        );
    }

    let mistral = mistral_key.map(|key| Arc::new(MistralProvider::new(key)));
    let realtime = build_realtime(elevenlabs_key.as_ref(), mistral.as_ref(), &config.voice);
    let speaker = build_speaker(elevenlabs_key.as_ref())?;
    let app = App::new(
        store,
        provider,
        llm,
        ServerTools {
            browser: None,
            search,
            firecrawl_key,
            decision,
            composio_callback_url: config.composio_callback_url.clone(),
            vision_model,
            transitous: Some(Arc::new(Transitous::new()?)),
            voice: config.voice.clone(),
            realtime: Some(realtime),
            mistral: mistral.map(|m| m as Arc<dyn LlmProvider>),
            speaker,
            instance: config.instance.clone(),
            credential_key: Some(CredentialKey::derive(&secret_key)),
            brains: Brains::from_config(&config.live),
            memory_model: Some(config.memory_model.clone()),
            background_models: background_models(&config),
            openrouter_key,
            elevenlabs_key,
            public_url: config.public_url.clone(),
            http_listen: Some(config.http_listen()),
            server_id: Some(secret_key.public()),
            sharing: Sharing::new(config.iroh, config.secret_key.is_some()),
            share_times: ShareTimes::default(),
            command_idle: None,
            provider_auth: Some(provider_auth),
            server_keys: Some(server_keys),
        },
        models,
    );
    app.set_memory_defaults(config.memory.clone());
    // Turns the last server left running are saved, as cut off, before
    // anything starts a run.
    app.recover().await?;
    // Subscribed before users start, so notices from their first crons are
    // logged instead of dropped.
    let notices = app.notifications.subscribe();
    app.load_owner_models().await?;
    app.load_voice_models().await?;
    app.refresh_admin_plan_model().await;
    app.load_saved_plans().await?;
    app.load_public_url().await?;
    app.load_kitesurf_browser().await?;
    app.start_cloudflare().await;
    app.start_users().await?;

    admin::serve(app.clone(), admin::default_path(config_path))?;
    thingy_server::agent::titles::start(app.clone());
    thingy_server::memory::memories::start_purge(app.clone());
    thingy_server::memory::memories::moves::start_moves(app.clone());
    thingy_server::store::start_pruning(app.store.clone());
    thingy_server::routines::events::start(
        &app,
        thingy_server::routines::events::Settings {
            triage: config.events.triage_model.clone(),
            ..thingy_server::routines::events::Settings::default()
        },
    );
    thingy_server::routines::listeners::start(
        &app,
        thingy_server::routines::listeners::Settings::default(),
    )?;
    thingy_server::memory::watchers::start(
        &app,
        thingy_server::memory::watchers::Settings::new(&config.watchers, app.llm()),
    );
    let cron_runner = thingy_server::routines::cron::start(app.clone(), &config.log_dir());
    tokio::spawn(async move {
        if let Err(e) = cron_runner.start().await {
            log::error!("cron runner failed: {e}");
        }
    });

    // First run: nobody owns it yet, so show how to connect.
    if app.instance_owner().await?.is_none() {
        println!(
            "{}",
            instance::link_code(&secret_key, app.instance().name(), SystemTime::now())?
        );
    }

    let firebase = match &config.fcm_credentials {
        Some(path) => Some(Firebase::new(path)?),
        None => {
            log::info!("fcm_credentials not set: notices do not go through Firebase");
            None
        }
    };
    let apns = match &config.apns {
        Some(apns) => Some(Apns::new(apns)?),
        None => {
            log::info!("apns not set: notices do not go through APNs");
            None
        }
    };
    let fallback = (firebase.is_some() || apns.is_some())
        .then(|| Arc::new(RemotePush::new(app.store.clone(), firebase, apns)) as Arc<dyn Fallback>);
    let _notices = thingy_server::push::notices::start(
        app.store.clone(),
        notices,
        fallback,
        thingy_server::push::notices::ACK_WAIT,
    );
    let mut service = http::service(app.clone(), &secret_key, Pulse::every(HEARTBEAT))
        .await?
        .merge(reports::routes(Reports::new(
            &config.reports,
            thingy_proto::https::client().build()?,
        )?));

    if let Some(web_dir) = &config.web_dir {
        log::info!("serving web app; dir={}", web_dir.display());
        service = service.merge(web::routes(web_dir.clone()));
    }
    let listen = config.http_listen();
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding the apps' HTTP on {listen}"))?;
    log::info!("serving the apps; http={listen}");
    let (stopped, stop) = tokio::sync::oneshot::channel::<()>();
    let over_iroh = if config.iroh {
        serve_over_iroh(&config, &secret_key, service.clone(), app.clone()).await
    } else {
        log::info!("iroh is off: the apps reach the server over HTTP only");
        None
    };
    let serving = tokio::spawn(http::serve(listener, service, async {
        // A dropped sender stops it too.
        let _ = stop.await;
    }));
    let mac_grace = if over_iroh.is_some() {
        MAC_RECONNECT_GRACE
    } else {
        Duration::ZERO
    };
    // Picked up once HTTP and iroh are serving, so a linked Mac can reconnect
    // before its resumed turn checks connected devices.
    let resuming = {
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(error) = app.resume_cut_off_with_grace(mac_grace).await {
                log::warn!("unable to pick up runs a restart cut off: {error:#}");
            }
        })
    };

    stop_signal().await?;
    // Apps stay connected while turns finish, so the replies still reach them.
    app.drain(config.drain()).await;
    let _ = resuming.await;
    // Turns still going end as interrupted and are saved before the
    // connections close, so the apps hear how they ended.
    app.shutdown().await;
    drop(stopped);

    match serving.await {
        Ok(served) => served?,
        Err(e) => log::warn!("the apps' HTTP ended badly: {e}"),
    }

    app.stop_tunnel().await;

    if let Some(router) = over_iroh
        && let Err(e) = router.shutdown().await
    {
        log::warn!("the apps' iroh connections ended badly: {e}");
    }

    Ok(())
}

/// Serves the apps over iroh too. A server that cannot start iroh keeps
/// serving HTTP, so this only warns.
async fn serve_over_iroh(
    config: &Config,
    key: &SecretKey,
    service: axum::Router,
    app: Arc<App>,
) -> Option<iroh::protocol::Router> {
    if config.secret_key.is_none() {
        log::warn!("secret_key is not set: the server's endpoint id changes on every start");
    }

    match peer::bind(key.clone(), config.port).await {
        Ok(endpoint) => {
            log::info!("serving the apps over iroh; address=iroh:{}", endpoint.id());
            Some(peer::serve(endpoint, service, app))
        }
        Err(e) => {
            log::warn!("the apps cannot reach the server over iroh: {e:#}");
            None
        }
    }
}

/// How often open events streams send a heartbeat.
const HEARTBEAT: Duration = thingy_proto::http::HEARTBEAT;
/// How long startup waits for a linked Mac to reconnect over iroh before resuming cut-off turns.
const MAC_RECONNECT_GRACE: Duration = Duration::from_secs(12);

/// Waits for ctrl-c, or the SIGTERM Docker sends by default.
async fn stop_signal() -> Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! {
            stopped = tokio::signal::ctrl_c() => stopped?,
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    log::info!("stopping");
    Ok(())
}

/// Daily log files kept before the oldest is deleted.
const LOG_FILES_KEPT: usize = 14;

/// Logs to stderr and a daily file; debug by default except html5ever and
/// iroh's networking crates. `RUST_LOG` overrides it.
fn start_logging(config: &Config) -> Result<()> {
    let dir = config.log_dir();
    let file = RollingFile::new(&dir.join("thingy.log"), LOG_FILES_KEPT)?;
    logging::start(
        "debug,html5ever=info,iroh=warn,noq=warn,n0=warn,netwatch=warn,netdev=warn,portmapper=warn,igd_next=warn",
        true,
        Some(file),
    )?;
    log::info!("logging to {}", dir.display());
    Ok(())
}

/// The config's models for work beside the chats, besides the memory
/// keeper's, as Settings > Models > Providers lists them.
fn background_models(config: &Config) -> Vec<BackgroundModel> {
    let mut models = vec![BackgroundModel {
        label: "Event triage",
        job: ModelUse::EventTriage,
        model: config.events.triage_model.model.clone(),
        thinking: config.events.triage_model.thinking,
        tools: true,
    }];

    for (kind, label, job) in [
        (
            WatcherKind::Memory,
            "Chat review: memories",
            ModelUse::Background,
        ),
        (
            WatcherKind::Skills,
            "Chat review: skills",
            ModelUse::SkillReviewer,
        ),
    ] {
        if config.watchers.watcher(kind).enabled {
            models.push(BackgroundModel {
                label,
                job,
                model: config.watchers.model(kind).clone(),
                // A review's plain completions think a little.
                thinking: ReasoningLevel::Low,
                tools: true,
            });
        }
    }

    models
}
