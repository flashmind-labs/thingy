use anyhow::{Context, Result};
use flashmind::{
    llm::{ElevenLabsProvider, MistralProvider, OpenRouterProvider},
    types::{AgentLlmConfig, LlmProvider, Model},
};
use iroh::SecretKey;
use secrecy::SecretString;
use std::{
    env, fs,
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};
use thingy_proto::logging::{self, RollingFile};
use thingy_server::{
    account::credentials::CredentialKey,
    account::instance,
    agent::cache_session::SharedCacheSessions,
    agent::decision::DecisionTool,
    agent::metering::Metered,
    agent::models::ModelChoices,
    agent::routing::Routed,
    api::{http, peer},
    app::{App, BackgroundModel, ServerTools, admin},
    apps::ComposioSettings,
    config::{self, Config},
    memory::{memories, watchers::WatcherKind},
    protocol::{ModelUse, ReasoningLevel},
    push::Pulse,
    push::apns::Apns,
    push::fcm::Firebase,
    push::remote::{Fallback, RemotePush},
    reports::{self, Reports},
    store::Store,
    tools::Transitous,
    tools::search::SearchTool,
    voice::realtime::Brains,
    voice::stt::{ElevenLabsStt, MistralStt, RealtimeStt},
};

/// `thingy-server [config]` serves; `thingy-server link [config]` prints the link code.
#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let first = args.next();

    if first.as_deref() == Some("link") {
        let config_path = args.next().unwrap_or_else(|| "config.toml".into());
        return print_link(&read_config(&config_path)?);
    }

    let config_path = first.unwrap_or_else(|| "config.toml".into());
    let config = read_config(&config_path)?;
    start_logging(&config)?;

    let model: Model = config.model.parse()?;
    let mut llm = AgentLlmConfig::new(model).with_reasoning(config.reasoning);
    // Reasoning shares this budget with the reply, and at high effort it can
    // use most of 8k before a long table is written.
    llm.max_tokens = Some(32_000);
    llm.provider_preferences = Some(config.routing.clone());
    let key = config
        .provider_key
        .as_deref()
        .context("provider_key is required for OpenRouter")?;
    let embedders = memories::embeddings::Embedders::from_config(&config)?;
    let store = Store::open(&config.database_url()?, embedders).await?;
    // Loaded before the provider, which names its cache sessions after it.
    let secret_key = config::load_secret_key(config.secret_key.as_deref())?;
    let metered = Arc::new(
        Metered::new(
            Arc::new(SharedCacheSessions::new(
                // Requests that send no routing of their own, such as a voice turn on a
                // model the config does not route, keep to the server's.
                Arc::new(
                    OpenRouterProvider::new(key.to_owned())
                        .with_provider_preferences(config.routing.clone()),
                ),
                &secret_key.public(),
            )),
            store.clone(),
        )
        .await,
    );
    // Outermost, so a retry after a leak is metered with its own provider.
    let provider = Arc::new(Routed::new(metered, store.clone(), config.routing.clone()));
    let models = ModelChoices::resolve(
        provider.as_ref(),
        llm.model.clone(),
        config.model_choices.clone(),
    )
    .await
    .with_routing(config.model_routing())
    .with_auto(config.auto_models.clone());

    let search = config
        .firecrawl_key
        .as_ref()
        .map(|key| SearchTool::new(key.clone()).map(Arc::new))
        .transpose()?;
    let decision = Some(Arc::new(DecisionTool::new(SecretString::from(key))?));
    let composio = config.composio_key.as_deref().map(|key| ComposioSettings {
        key: SecretString::from(key),
        callback_url: config.composio_callback_url.clone(),
    });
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

    let mistral = config
        .mistral_key
        .clone()
        .map(|key| Arc::new(MistralProvider::new(key)));
    let app = App::new(
        store,
        provider,
        llm,
        ServerTools {
            search,
            firecrawl_key: config.firecrawl_key.as_deref().map(SecretString::from),
            decision,
            composio,
            vision_model,
            transitous: Some(Arc::new(Transitous::new()?)),
            voice: config.voice.clone(),
            realtime: realtime(mistral.as_ref(), &config),
            mistral: mistral.map(|m| m as Arc<dyn LlmProvider>),
            speaker: speaker(&config)?,
            instance: config.instance.clone(),
            credential_key: Some(CredentialKey::derive(&secret_key)),
            brains: Brains::from_config(&config.live),
            memory_model: Some(config.memory_model.clone()),
            background_models: background_models(&config),
            openrouter_key: Some(SecretString::from(key)),
            public_url: config.public_url.clone(),
            http_listen: Some(config.http_listen()),
            server_id: Some(secret_key.public()),
        },
        models,
    );
    // Turns the last server left running are saved, as cut off, before
    // anything starts a run.
    app.recover().await?;
    // Subscribed before users start, so notices from their first crons are
    // logged instead of dropped.
    let notices = app.notifications.subscribe();
    app.load_owner_models().await?;
    app.load_public_url().await?;
    app.start_users().await?;
    // Turns the last stop cut off carry on before the apps connect, so they
    // find them running.
    if let Err(error) = app.resume_cut_off(RESUME_WITHIN).await {
        log::warn!("unable to pick up runs a restart cut off: {error:#}");
    }

    admin::serve(app.clone(), admin::default_path(Path::new(&config_path)))?;
    thingy_server::agent::compaction::start(app.clone());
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
    let service = http::service(app.clone(), &secret_key, Pulse::every(HEARTBEAT))
        .await?
        .merge(reports::routes(Reports::new(
            &config.reports,
            thingy_proto::https::client().build()?,
        )?));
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

    stop_signal().await?;
    // Apps stay connected while turns finish, so the replies still reach them.
    app.drain(config.drain()).await;
    // Turns still going end as interrupted and are saved before the
    // connections close, so the apps hear how they ended.
    app.shutdown().await;
    drop(stopped);

    match serving.await {
        Ok(served) => served?,
        Err(e) => log::warn!("the apps' HTTP ended badly: {e}"),
    }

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

/// How old a turn a restart cut off may be and still be picked up on start.
const RESUME_WITHIN: Duration = Duration::from_secs(30 * 60);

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

fn read_config(path: &str) -> Result<Config> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    toml::from_str::<Config>(&text)
        .with_context(|| format!("reading {path}"))?
        .with_env(|name| env::var(name).ok())
}

/// Prints the link code for the server's key, making the key if missing.
fn print_link(config: &Config) -> Result<()> {
    let path = config
        .secret_key
        .as_deref()
        .context("set secret_key in the config, or the server's key changes on every start")?;
    let key = config::load_secret_key(Some(path))?;
    println!(
        "{}",
        instance::link_code(&key, &config.instance.name, SystemTime::now())?
    );
    Ok(())
}

/// Live transcription through ElevenLabs when the server has its key, else
/// through Mistral when it has that one.
fn realtime(
    mistral: Option<&Arc<MistralProvider>>,
    config: &Config,
) -> Option<Arc<dyn RealtimeStt>> {
    if let Some(key) = &config.elevenlabs_key {
        return Some(Arc::new(ElevenLabsStt::new(
            key.clone(),
            config.voice.elevenlabs_realtime_model.clone(),
            config.voice.elevenlabs_silence_secs,
        )));
    }

    let mistral = mistral?;
    Some(Arc::new(MistralStt::new(
        mistral.clone(),
        config.voice.realtime_model.clone(),
    )))
}

/// ElevenLabs speech when the server has its key.
fn speaker(config: &Config) -> Result<Option<Arc<dyn LlmProvider>>> {
    let Some(key) = &config.elevenlabs_key else {
        return Ok(None);
    };
    let provider = ElevenLabsProvider::new(key.clone()).context("starting ElevenLabs speech")?;
    Ok(Some(Arc::new(provider)))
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
        (
            WatcherKind::Improvement,
            "Chat review: improvements",
            ModelUse::ImprovementReviewer,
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
