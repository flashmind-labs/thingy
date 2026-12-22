use super::Phone;
use anyhow::{Context, Result, bail, ensure};
use std::{net::Ipv4Addr, time::Duration};
use tauri::{AppHandle, State, Url};
use tauri_plugin_opener::OpenerExt;
use thingy_proto::{
    AddAppAccount, FinishAppAuth, FinishProviderAuth, ModelProviderAuth, ProviderAuthStatus,
    StartAppAuth, StartProviderAuth,
};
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
    let redirect = Url::parse(&format!("http://{}/auth/callback", listener.local_addr()?))?;
    let client = phone.current()?;
    let start = client
        .call(&StartProviderAuth {
            provider,
            redirect_uri: redirect.to_string(),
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

    let callback = callback(listener, &redirect, &start.state).await?;
    client
        .call(&FinishProviderAuth {
            provider,
            code: callback.code,
            state: start.state,
            client_id: callback.client_id,
        })
        .await
}

#[tauri::command]
pub(super) async fn connect_fastmail(
    app: AppHandle,
    phone: State<'_, Phone>,
    add: bool,
) -> tauri::Result<()> {
    Ok(fastmail(app, &phone, add).await?)
}

async fn fastmail(app: AppHandle, phone: &Phone, add: bool) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let redirect = Url::parse(&format!(
        "http://localhost:{}/callback",
        listener.local_addr()?.port()
    ))?;
    let redirect_uri = redirect.to_string();
    let client = phone.current()?;
    let slug = String::from("fastmail");
    let link = if add {
        client
            .call(&AddAppAccount {
                slug: slug.clone(),
                redirect_uri,
            })
            .await?
    } else {
        client
            .call(&StartAppAuth {
                slug: slug.clone(),
                redirect_uri,
            })
            .await?
    };

    let url = Url::parse(&link.url)?;
    ensure!(
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|h| h == "fastmail.com" || h.ends_with(".fastmail.com")),
        "Unexpected Fastmail sign-in address"
    );
    let state = url
        .query_pairs()
        .find(|(k, v)| k == "state" && !v.is_empty())
        .context("Missing sign-in state")?
        .1
        .into_owned();
    app.opener().open_url(link.url, None::<&str>)?;
    let callback = callback(listener, &redirect, &state).await?;
    client
        .call(&FinishAppAuth {
            slug,
            code: callback.code,
            state,
            issuer: callback.issuer,
        })
        .await
}

struct Callback {
    code: String,
    client_id: Option<String>,
    issuer: Option<String>,
}

async fn callback(listener: TcpListener, redirect: &Url, expected: &str) -> Result<Callback> {
    timeout(
        Duration::from_secs(300),
        wait_for_browser(listener, redirect, expected),
    )
    .await
    .context("Sign-in timed out. Try again.")?
}

async fn wait_for_browser(
    listener: TcpListener,
    redirect: &Url,
    expected: &str,
) -> Result<Callback> {
    let host = redirect.authority();
    loop {
        let (mut socket, _) = listener.accept().await?;
        let Ok(Ok(url)) = timeout(
            Duration::from_secs(3),
            request(&mut socket, host, redirect.path()),
        )
        .await
        else {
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
        return Ok(Callback {
            code: code.context("Sign-in cancelled")?,
            issuer: field("iss"),
            client_id: field("client_id"),
        });
    }
}

async fn request(socket: &mut TcpStream, host: &str, path: &str) -> Result<Url> {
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
            target.split_once('?').is_some_and(|(p, _)| p == path),
            "Unexpected callback path"
        );
        return Ok(Url::parse(&format!("http://{host}{target}"))?);
    }
}

#[cfg(test)]
#[path = "tests/providers.rs"]
mod tests;
