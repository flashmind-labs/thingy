//! The models the assistant runs on, which its owner may change.

use crate::{
    error::{DesktopError, Result, known, worded},
    platform::open_url,
    thingy::Thingy,
};
use std::collections::HashMap;
use std::time::Duration;
use thingy_proto::{
    ApiError, Credits, DisconnectProviderAuth, FinishProviderAuth, FirecrawlIntegration,
    GetCredits, GetFirecrawlIntegration, GetMakerIcon, GetOwnerModels, GetProviderAuth,
    GetServerKeys, GetUsageDetails, GetVoiceModels, ListOwnerModelChoices, MediaModelKind,
    ModelProviderAuth, ModelTest, ModelUse, OwnerModelChoices, OwnerModels, ProviderAuthStatus,
    ReasoningLevel, Say, SecretText, ServerKeysStatus, ServerServiceKey, SetDirectChat,
    SetFirecrawlIntegration, SetJobThinking, SetOpenRouterChat, SetOwnerModel, SetProviderMedia,
    SetServerKey, SetVoiceModel, StartProviderAuth, TestOwnerModel, UsageDetails, VoiceJob,
    VoiceModels,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;
use uuid::Uuid;

/// What a voice says when it is tried in Settings.
const VOICE_SAMPLE: &str = "Hi, I'm Thingy. This is how I sound.";
const OAUTH_CALLBACK_PATH: &str = "/auth/callback";
const OAUTH_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How often a sign-in with a code is asked about, as often as xAI allows.
const DEVICE_POLL_INTERVAL: Duration = Duration::from_secs(5);

impl Thingy {
    /// The assistant's models; `None` from a server too old to say.
    pub async fn owner_models(&self) -> Result<Option<OwnerModels>> {
        known(self.call(GetOwnerModels {}).await)
    }

    /// What is left of the assistant's OpenRouter balance; `None` from a
    /// server too old to say.
    pub async fn credits(&self) -> Result<Option<Credits>> {
        known(self.call(GetCredits {}).await)
    }

    /// What the assistant's OpenRouter key spent, and the tokens and cost of
    /// chat `session`; `None` from a server too old to say.
    pub async fn usage_details(&self, session: Option<Uuid>) -> Result<Option<UsageDetails>> {
        known(
            self.call(GetUsageDetails {
                session_id: session,
            })
            .await,
        )
    }

    /// The OpenRouter models the owner may pick; `None` from a server too old
    /// to list them.
    pub async fn owner_model_choices(&self) -> Result<Option<OwnerModelChoices>> {
        known(self.call(ListOwnerModelChoices {}).await)
    }

    /// Picks how long the job `kind` thinks; `None` goes back to its default.
    pub async fn set_job_thinking(
        &self,
        kind: ModelUse,
        thinking: Option<ReasoningLevel>,
    ) -> Result<OwnerModels> {
        owners(
            self.call(SetJobThinking { kind, thinking }).await,
            "change its models",
        )
    }

    /// Picks `model`, an OpenRouter id, for `kind` of turns; `None` goes back
    /// to the server's own. A refused model says why in plain words.
    pub async fn set_owner_model(
        &self,
        kind: ModelUse,
        model: Option<String>,
    ) -> Result<OwnerModels> {
        owners(
            self.call(SetOwnerModel { kind, model }).await,
            "change its models",
        )
    }

    /// Tries `model` with a tiny probe request on the server, which says how
    /// soon it answered or why it failed.
    pub async fn test_owner_model(
        &self,
        model: String,
        kind: Option<ModelUse>,
    ) -> Result<ModelTest> {
        owners(
            self.call(TestOwnerModel { model, kind }).await,
            "test its models",
        )
    }

    /// The SVG logo of a model maker; `None` when there is none, or the server
    /// is too old to say.
    pub async fn maker_icon(&self, vendor: String) -> Result<Option<String>> {
        Ok(known(self.call(GetMakerIcon { vendor }).await)?.flatten())
    }

    /// What hears the user and what reads aloud; `None` from a server too old to say.
    pub async fn voice_models(&self) -> Result<Option<VoiceModels>> {
        known(self.call(GetVoiceModels {}).await)
    }

    /// Picks `model` for `job`, and for speech one of its voices; `None` goes
    /// back to the server's own. A refused model says why in plain words.
    pub async fn set_voice_model(
        &self,
        job: VoiceJob,
        model: Option<String>,
        voice: Option<String>,
    ) -> Result<VoiceModels> {
        owners(
            self.call(SetVoiceModel { job, model, voice }).await,
            "change its models",
        )
    }

    /// A line in the voice picked now, as MP3.
    pub async fn voice_sample(&self) -> Result<Vec<u8>> {
        let text = VOICE_SAMPLE.to_owned();

        match worded(self.call(Say { text }).await) {
            Ok(note) => Ok(note.audio.data),
            Err(DesktopError::Api(ApiError::Internal {})) => Err(DesktopError::BadRequest(
                "This voice did not answer. Try another one.".to_owned(),
            )),
            Err(error) => Err(error),
        }
    }

    /// Connected status of ChatGPT plan usage and OpenRouter on the server;
    /// `None` from a server too old to say.
    pub async fn provider_auth(&self) -> Result<Option<ProviderAuthStatus>> {
        known(self.call(GetProviderAuth {}).await)
    }

    /// Runs the local loopback OAuth flow in the user's browser for ChatGPT or
    /// OpenRouter and finishes it on the server.
    pub async fn connect_provider_auth(
        &self,
        provider: ModelProviderAuth,
    ) -> Result<ProviderAuthStatus> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| {
            DesktopError::BadRequest(format!("Could not bind local OAuth callback port: {e}"))
        })?;
        let port = listener
            .local_addr()
            .map_err(|e| {
                DesktopError::BadRequest(format!("Could not read local callback port: {e}"))
            })?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}{OAUTH_CALLBACK_PATH}");

        let start = owners(
            self.call(StartProviderAuth {
                provider,
                redirect_uri,
            })
            .await,
            "connect model providers",
        )?;

        open_url(&start.auth_url)?;

        // A sign-in with a code has no redirect: ask until it was approved in the browser.
        if start.user_code.is_some() {
            return self.await_provider_approval(provider, start.state).await;
        }

        let callback = tokio::time::timeout(
            OAUTH_TIMEOUT,
            wait_loopback_callback(listener, &start.state),
        )
        .await
        .map_err(|_| {
            DesktopError::BadRequest(
                "Sign-in timed out waiting for the browser callback. Try again.".to_owned(),
            )
        })??;

        owners(
            self.call(FinishProviderAuth {
                provider,
                code: callback.code,
                state: callback.state,
                client_id: callback.client_id,
            })
            .await,
            "connect model providers",
        )
    }

    async fn await_provider_approval(
        &self,
        provider: ModelProviderAuth,
        state: String,
    ) -> Result<ProviderAuthStatus> {
        let approved = async {
            loop {
                tokio::time::sleep(DEVICE_POLL_INTERVAL).await;
                let status = owners(
                    self.call(FinishProviderAuth {
                        provider,
                        code: String::new(),
                        state: state.clone(),
                        client_id: None,
                    })
                    .await,
                    "connect model providers",
                )?;

                if status.grok_connected == Some(true) {
                    return Ok(status);
                }
            }
        };

        tokio::time::timeout(OAUTH_TIMEOUT, approved)
            .await
            .map_err(|_| {
                DesktopError::BadRequest(
                    "Sign-in timed out waiting for approval in the browser. Try again.".to_owned(),
                )
            })?
    }

    /// Disconnects a ChatGPT, Grok or OpenRouter sign-in on the server.
    pub async fn disconnect_provider_auth(
        &self,
        provider: ModelProviderAuth,
    ) -> Result<ProviderAuthStatus> {
        owners(
            self.call(DisconnectProviderAuth { provider }).await,
            "disconnect model providers",
        )
    }

    /// Lets chat models run on OpenRouter, or keeps them off it.
    pub async fn set_openrouter_chat(&self, allowed: bool) -> Result<ProviderAuthStatus> {
        owners(
            self.call(SetOpenRouterChat { allowed }).await,
            "change what chat runs on",
        )
    }

    /// Lets chats run on a direct service, or keeps them off it.
    pub async fn set_direct_chat(
        &self,
        service: ServerServiceKey,
        allowed: bool,
    ) -> Result<ProviderAuthStatus> {
        owners(
            self.call(SetDirectChat { service, allowed }).await,
            "change what chat runs on",
        )
    }

    /// Lets image or video generation run on OpenRouter (`service` is `None`) or a service key,
    /// or turns it off.
    pub async fn set_provider_media(
        &self,
        service: Option<ServerServiceKey>,
        kind: MediaModelKind,
        allowed: bool,
    ) -> Result<ProviderAuthStatus> {
        owners(
            self.call(SetProviderMedia {
                service,
                kind,
                allowed,
            })
            .await,
            "change what media runs on",
        )
    }

    /// Status of configurable server API keys (Firecrawl, ElevenLabs, Mistral, OpenAI, Google);
    /// `None` from a server too old to say.
    pub async fn server_keys(&self) -> Result<Option<ServerKeysStatus>> {
        known(self.call(GetServerKeys {}).await)
    }

    /// Whether the user saved a Firecrawl key of their own; `None` from a server too old to say.
    pub async fn firecrawl_integration(&self) -> Result<Option<FirecrawlIntegration>> {
        known(self.call(GetFirecrawlIntegration {}).await)
    }

    /// Saves the user's own Firecrawl key, or removes it.
    pub async fn set_firecrawl_integration(
        &self,
        api_key: Option<String>,
    ) -> Result<FirecrawlIntegration> {
        worded(
            self.call(SetFirecrawlIntegration {
                api_key: api_key.map(SecretText::new),
            })
            .await,
        )
    }

    /// Saves or clears a configurable server API key (owner only).
    pub async fn set_server_key(
        &self,
        service: ServerServiceKey,
        api_key: Option<String>,
    ) -> Result<ServerKeysStatus> {
        owners(
            self.call(SetServerKey {
                service,
                api_key: api_key.map(SecretText::new),
            })
            .await,
            "change server API keys",
        )
    }
}

/// `worded`, and in plain words that only the owner can do `what`.
fn owners<T>(answer: Result<T>, what: &str) -> Result<T> {
    match worded(answer) {
        Err(DesktopError::Api(ApiError::Unauthorized {})) => Err(DesktopError::BadRequest(
            format!("Only the assistant's owner can {what}."),
        )),
        answer => answer,
    }
}

struct LoopbackCallback {
    code: String,
    state: String,
    client_id: Option<String>,
}

async fn wait_loopback_callback(
    listener: TcpListener,
    expected_state: &str,
) -> Result<LoopbackCallback> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| {
            DesktopError::BadRequest(format!("OAuth callback listener failed: {e}"))
        })?;
        let mut buf = [0u8; 8192];
        let n = stream.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            continue;
        }

        let request = String::from_utf8_lossy(&buf[..n]);
        let Some(first_line) = request.lines().next() else {
            continue;
        };
        let mut parts = first_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");

        if method != "GET" {
            let _ =
                write_callback_html(&mut stream, "405 Method Not Allowed", "Method not allowed.")
                    .await;
            continue;
        }

        let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
            let _ =
                write_callback_html(&mut stream, "400 Bad Request", "Invalid callback URL.").await;
            continue;
        };

        if url.path() != OAUTH_CALLBACK_PATH {
            let _ = write_callback_html(&mut stream, "404 Not Found", "Not found.").await;
            continue;
        }

        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();

        if let Some(error) = query.get("error") {
            let detail = query
                .get("error_description")
                .map(String::as_str)
                .unwrap_or("");
            let _ = write_callback_html(
                &mut stream,
                "400 Bad Request",
                "Sign-in was cancelled or failed. Return to Thingy.",
            )
            .await;
            let message = if detail.is_empty() {
                format!("Sign-in failed: {error}")
            } else {
                format!("Sign-in failed: {error} ({detail})")
            };
            return Err(DesktopError::BadRequest(message));
        }

        let state = query.get("state").cloned().unwrap_or_default();
        if state != expected_state {
            let _ = write_callback_html(
                &mut stream,
                "400 Bad Request",
                "Sign-in state did not match. Return to Thingy and try again.",
            )
            .await;
            return Err(DesktopError::BadRequest(
                "Sign-in state did not match. Try connecting again.".to_owned(),
            ));
        }

        let Some(code) = query.get("code").filter(|c| !c.trim().is_empty()).cloned() else {
            let _ = write_callback_html(
                &mut stream,
                "400 Bad Request",
                "Missing authorization code. Return to Thingy and try again.",
            )
            .await;
            return Err(DesktopError::BadRequest(
                "OAuth callback did not include an authorization code.".to_owned(),
            ));
        };

        let _ = write_callback_html(
            &mut stream,
            "200 OK",
            "Sign-in complete. You can close this tab and return to Thingy.",
        )
        .await;

        return Ok(LoopbackCallback {
            code,
            state,
            client_id: query
                .get("client_id")
                .filter(|c| !c.trim().is_empty())
                .cloned(),
        });
    }
}

async fn write_callback_html(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    message: &str,
) -> std::io::Result<()> {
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
    stream.shutdown().await
}
