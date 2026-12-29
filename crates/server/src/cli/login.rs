//! `thingy-server login`: browser sign-in to a model provider from a terminal, which the first
//! start offers too.

use super::args::LoginProvider;
use anyhow::{Context, Result, bail};
use secrecy::{ExposeSecret, SecretString};
use std::{
    io::{self, Write},
    path::Path,
    time::Duration,
};
use thingy_server::{
    account::credentials::CredentialKey,
    agent::auth::{
        Pkce,
        chatgpt::{self, StoredChatGptAuth},
        loopback::{CallbackParams, LoopbackServer, parse_callback_url},
        openrouter, random_state,
    },
    config::{self, Config},
    memory::memories::embeddings::Embedders,
    store::{Seat, Store},
};
use url::Url;

/// How long a sign-in waits for the browser's callback or a pasted URL.
const OAUTH_TIMEOUT: Duration = Duration::from_secs(5 * 60);

pub async fn run(provider: LoginProvider, config_path: &Path) -> Result<()> {
    let config = Config::read(config_path)?;
    let secret_key = config::load_secret_key(config.secret_key.as_deref())?;
    let credential_key = CredentialKey::derive(&secret_key);
    let store = Store::open(&config.database_url()?, Embedders::empty()).await?;

    match provider {
        LoginProvider::ChatGpt => {
            let auth = sign_in_chatgpt(&store, &credential_key).await?;
            let who = auth.email.as_deref().unwrap_or(&auth.subject);
            println!("Connected ChatGPT plan usage ({who}).");
            println!("Manage usage: {}", chatgpt::USAGE_URL);
            Ok(())
        }
        LoginProvider::OpenRouter => {
            let _ = sign_in_openrouter(&store, &credential_key).await?;
            println!("Connected OpenRouter via OAuth.");
            Ok(())
        }
    }
}

/// What the first start's question about a model provider ended in.
pub enum StartupChoice {
    ChatGpt(StoredChatGptAuth),
    OpenRouter(SecretString),
    Skip,
}

/// Asks which model provider to sign in to, before a first start without one.
pub async fn startup_provider_setup(
    store: &Store,
    credential_key: &CredentialKey,
) -> Result<StartupChoice> {
    println!();
    println!("No model provider is configured yet.");
    println!("  1) Continue with ChatGPT (use your ChatGPT plan)");
    println!("  2) Connect with OpenRouter (OAuth)");
    println!("  3) Skip and connect later from the Thingy desktop app");
    print!("Choice [1-3]: ");
    io::stdout().flush()?;

    let line = read_stdin_line().await?;
    match line.trim() {
        "1" | "chatgpt" => Ok(StartupChoice::ChatGpt(
            sign_in_chatgpt(store, credential_key).await?,
        )),
        "2" | "openrouter" => Ok(StartupChoice::OpenRouter(
            sign_in_openrouter(store, credential_key).await?,
        )),
        "" | "3" | "skip" => Ok(StartupChoice::Skip),
        other => {
            println!("Skipping startup setup (unrecognized choice {other:?}).");
            Ok(StartupChoice::Skip)
        }
    }
}

async fn sign_in_chatgpt(
    store: &Store,
    credential_key: &CredentialKey,
) -> Result<StoredChatGptAuth> {
    let loopback = LoopbackServer::bind(chatgpt::CALLBACK_PATH).await?;
    let redirect_uri = loopback.redirect_uri().to_owned();
    let host_id = store.ensure_chatgpt_host_id().await?;
    let existing = chatgpt::load_auth(store, credential_key, &Seat::Admin)
        .await
        .ok()
        .flatten();
    let saved_client_id = existing.as_ref().map(|a| a.client_id.clone());
    let pkce = Pkce::generate();
    let state = random_state();
    let nonce = random_state();

    let auth_url = chatgpt::build_authorize_url(&chatgpt::AuthorizeParams {
        authorize_url: chatgpt::AUTHORIZE_URL,
        redirect_uri: &redirect_uri,
        host_id: &host_id,
        pkce: &pkce,
        state: &state,
        nonce: &nonce,
        saved_client_id: saved_client_id.as_deref(),
        id_token_hint: existing.as_ref().map(|a| a.id_token.expose_secret()),
        login_hint: existing.as_ref().and_then(|a| a.email.as_deref()),
    })?;

    println!();
    println!("Open this URL in your browser to sign in with ChatGPT:");
    println!("{auth_url}");
    println!();
    println!(
        "Waiting for callback on {redirect_uri} (or paste the redirected callback URL here if running on a remote machine):"
    );

    let callback = wait_for_callback_or_paste(loopback, &state).await?;
    let client_id = callback
        .client_id
        .as_deref()
        .or(saved_client_id.as_deref())
        .context("ChatGPT callback did not include a client_id")?;
    let http = thingy_proto::https::client()
        .timeout(Duration::from_secs(20))
        .build()?;
    let auth = chatgpt::exchange_code(
        &http,
        &chatgpt::ExchangeParams {
            endpoints: &chatgpt::Endpoints::default(),
            client_id,
            code: &callback.code,
            verifier: &pkce.verifier,
            redirect_uri: &redirect_uri,
            expected_nonce: &nonce,
        },
    )
    .await?;
    chatgpt::save_auth(store, credential_key, &Seat::Admin, &auth, "cli").await?;
    Ok(auth)
}

async fn sign_in_openrouter(store: &Store, credential_key: &CredentialKey) -> Result<SecretString> {
    let loopback = LoopbackServer::bind(openrouter::CALLBACK_PATH).await?;
    let redirect_uri = loopback.redirect_uri().to_owned();
    let pkce = Pkce::generate();
    let state = random_state();
    let auth_url = openrouter::build_authorize_url(
        openrouter::AUTHORIZE_URL,
        Some(&redirect_uri),
        &pkce,
        Some(&state),
    )?;

    println!();
    println!("Open this URL in your browser to connect OpenRouter:");
    println!("{auth_url}");
    println!();
    println!(
        "Waiting for callback on {redirect_uri} (or paste the redirected callback URL or authorization code here):"
    );

    let callback = wait_for_callback_or_paste(loopback, &state).await?;
    let http = thingy_proto::https::client()
        .timeout(Duration::from_secs(20))
        .build()?;
    let key = openrouter::exchange_code(
        &http,
        openrouter::EXCHANGE_URL,
        &callback.code,
        &pkce.verifier,
    )
    .await?;
    openrouter::save_key(store, credential_key, &key, "cli").await?;
    store.set_openrouter_config_disabled(false, "cli").await?;
    Ok(key)
}

async fn wait_for_callback_or_paste(
    loopback: LoopbackServer,
    state: &str,
) -> Result<CallbackParams> {
    tokio::select! {
        res = loopback.wait_for_callback(Some(state), OAUTH_TIMEOUT) => res,
        line = read_stdin_line() => {
            let trimmed = line?.trim().to_owned();
            if trimmed.is_empty() {
                bail!("cancelled");
            }
            if let Ok(url) = Url::parse(&trimmed) {
                parse_callback_url(&url, Some(state))
            } else {
                Ok(CallbackParams {
                    code: trimmed,
                    state: Some(state.to_owned()),
                    client_id: None,
                })
            }
        }
    }
}

async fn read_stdin_line() -> Result<String> {
    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        Ok::<_, io::Error>(line)
    })
    .await
    .context("reading stdin")?
    .context("reading stdin")
}
