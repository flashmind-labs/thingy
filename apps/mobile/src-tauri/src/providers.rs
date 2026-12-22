use super::Phone;
use anyhow::{Context, Result, bail, ensure};
use std::{net::Ipv4Addr, time::Duration};
use tauri::{AppHandle, State, Url};
use tauri_plugin_opener::OpenerExt;
use thingy_proto::{FinishProviderAuth, ModelProviderAuth, ProviderAuthStatus, StartProviderAuth};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

#[tauri::command]
pub(super) async fn connect_provider_auth(
    app: AppHandle,
    phone: State<'_, Phone>,
    provider: ModelProviderAuth,
) -> tauri::Result<ProviderAuthStatus> {
    Ok(connect(app, &phone, provider).await?)
}

async fn connect(
    app: AppHandle,
    phone: &Phone,
    provider: ModelProviderAuth,
) -> Result<ProviderAuthStatus> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let redirect_uri = format!("http://{}/auth/callback", listener.local_addr()?);
    let client = phone.current()?;
    let start = client
        .call(&StartProviderAuth {
            provider,
            redirect_uri,
        })
        .await?;
    let url = Url::parse(&start.auth_url)?;
    let origin = match provider {
        ModelProviderAuth::ChatGpt => "https://auth.openai.com",
        ModelProviderAuth::OpenRouter => "https://openrouter.ai",
        ModelProviderAuth::Unknown => bail!("Unknown model provider"),
    };
    ensure!(
        url.origin().ascii_serialization() == origin && !start.state.is_empty(),
        "Unexpected provider sign-in address"
    );
    app.opener().open_url(start.auth_url, None::<&str>)?;

    let finish = timeout(
        Duration::from_secs(300),
        callback(listener, provider, &start.state),
    )
    .await
    .context("Sign-in timed out. Try again.")??;
    client.call(&finish).await
}

async fn callback(
    listener: TcpListener,
    provider: ModelProviderAuth,
    expected: &str,
) -> Result<FinishProviderAuth> {
    let host = listener.local_addr()?.to_string();
    loop {
        let (mut socket, _) = listener.accept().await?;
        let Ok(Ok(url)) = timeout(Duration::from_secs(3), request(&mut socket, &host)).await else {
            continue;
        };
        let field = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        if field("state").as_deref() != Some(expected) {
            continue;
        }
        let code = field("code").filter(|c| !c.is_empty());
        let message = if code.is_some() {
            "Return to Thingy to finish signing in."
        } else {
            "Sign-in cancelled. Return to Thingy."
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{message}"
        );
        let _ = socket.write_all(response.as_bytes()).await;
        return Ok(FinishProviderAuth {
            provider,
            code: code.context("Sign-in cancelled")?,
            state: expected.to_owned(),
            client_id: field("client_id"),
        });
    }
}

async fn request(socket: &mut TcpStream, host: &str) -> Result<Url> {
    let mut buffer = [0; 8192];
    let mut n = 0;
    loop {
        let count = socket.read(&mut buffer[n..]).await?;
        ensure!(count > 0, "Incomplete callback");
        n += count;
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        if request.parse(&buffer[..n])?.is_partial() {
            continue;
        }
        ensure!(
            request.method == Some("GET")
                && request
                    .headers
                    .iter()
                    .any(|h| h.name.eq_ignore_ascii_case("host") && h.value == host.as_bytes()),
            "Unexpected callback"
        );
        let target = request.path.context("Missing callback")?;
        ensure!(
            target.starts_with("/auth/callback?"),
            "Unexpected callback path"
        );
        return Ok(Url::parse(&format!("http://{host}{target}"))?);
    }
}

#[cfg(test)]
#[path = "tests/providers.rs"]
mod tests;
