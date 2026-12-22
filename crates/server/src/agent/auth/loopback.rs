//! Local loopback HTTP callback listener for CLI OAuth (`thingy-server login`).

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

/// Parsed query parameters from an OAuth loopback callback.
#[derive(Debug, Clone)]
pub struct CallbackParams {
    pub code: String,
    pub state: Option<String>,
    pub client_id: Option<String>,
}

/// Bound loopback listener waiting for one OAuth callback request.
pub struct LoopbackServer {
    listener: TcpListener,
    redirect_uri: String,
    expected_path: String,
}

impl LoopbackServer {
    pub async fn bind(path: &str) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .context("binding 127.0.0.1 loopback callback listener")?;
        let port = listener.local_addr()?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}{path}");
        Ok(Self {
            listener,
            redirect_uri,
            expected_path: path.to_owned(),
        })
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Waits up to `timeout` for a callback hitting `expected_path`.
    pub async fn wait_for_callback(
        self,
        expected_state: Option<&str>,
        timeout: Duration,
    ) -> Result<CallbackParams> {
        tokio::time::timeout(timeout, self.accept_loop(expected_state))
            .await
            .context("timed out waiting for browser OAuth callback")?
    }

    async fn accept_loop(&self, expected_state: Option<&str>) -> Result<CallbackParams> {
        loop {
            let (mut stream, _) = self
                .listener
                .accept()
                .await
                .context("accepting loopback OAuth connection")?;
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).await.unwrap_or(0);

            if n == 0 {
                continue;
            }

            let request = String::from_utf8_lossy(&buf[..n]);
            let Some(request_line) = request.lines().next() else {
                continue;
            };
            let mut parts = request_line.split_whitespace();
            let method = parts.next().unwrap_or("");
            let target = parts.next().unwrap_or("");

            if method != "GET" {
                let _ =
                    write_response(&mut stream, "405 Method Not Allowed", "Method not allowed.")
                        .await;
                continue;
            }

            let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
                let _ =
                    write_response(&mut stream, "400 Bad Request", "Invalid callback URL.").await;
                continue;
            };

            if url.path() != self.expected_path {
                let _ = write_response(&mut stream, "404 Not Found", "Not found.").await;
                continue;
            }

            match parse_callback_url(&url, expected_state) {
                Ok(params) => {
                    let _ = write_response(
                        &mut stream,
                        "200 OK",
                        "Sign-in complete. You can close this tab and return to Thingy.",
                    )
                    .await;
                    return Ok(params);
                }
                Err(error) => {
                    let _ = write_response(
                        &mut stream,
                        "400 Bad Request",
                        "Sign-in did not complete. Return to Thingy for details.",
                    )
                    .await;
                    return Err(error);
                }
            }
        }
    }
}

/// Parses an OAuth callback URL (either from loopback or pasted in headless CLI).
pub fn parse_callback_url(url: &Url, expected_state: Option<&str>) -> Result<CallbackParams> {
    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();

    if let Some(err) = query.get("error") {
        let desc = query
            .get("error_description")
            .map(String::as_str)
            .unwrap_or("");
        if desc.is_empty() {
            bail!("provider returned OAuth error: {err}");
        } else {
            bail!("provider returned OAuth error: {err} ({desc})");
        }
    }

    let state = query.get("state").cloned();

    if let Some(expected) = expected_state
        && state.as_deref() != Some(expected)
    {
        bail!("OAuth state mismatch");
    }

    let code = query
        .get("code")
        .filter(|c| !c.trim().is_empty())
        .cloned()
        .context("OAuth callback missing authorization code")?;

    Ok(CallbackParams {
        code,
        state,
        client_id: query
            .get("client_id")
            .filter(|c| !c.trim().is_empty())
            .cloned(),
    })
}

async fn write_response(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    message: &str,
) -> Result<()> {
    let body = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Thingy</title>\
         <style>body{{font-family:system-ui,-apple-system,sans-serif;max-width:460px;margin:15vh auto;\
         padding:24px;color:#111;line-height:1.5}}h1{{font-size:1.15rem;margin:0 0 8px}}</style>\
         </head><body><h1>Thingy</h1><p>{message}</p></body></html>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    let _ = stream.shutdown().await;
    Ok(())
}
