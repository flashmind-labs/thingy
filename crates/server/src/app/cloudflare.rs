//! Publishing the server on the owner's Cloudflare domain: who may, what is
//! saved, and when the tunnel runs.

use super::App;
use crate::{
    AsyncMutex,
    account::{credentials::ServerAuthOwner, user::User},
    agent::auth::{Pkce, random_state, validate_loopback_redirect},
    apps::cloudflare::{
        self, Api, CALLBACK_PATH, CloudflareError, Endpoints, Install, Plan, Published, Runner,
        Site, Zone,
    },
    protocol::{
        ApiError, CloudflarePublished, CloudflareRecord, CloudflareSite, CloudflareState,
        CloudflareZone, ProviderAuthStart, PublishOnCloudflare,
        http::{SERVER_PATH, ServerInfo, decode},
    },
};
use anyhow::{Context, Result};
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long a sign-in may take in the browser, and how long it is good for after.
const SIGN_IN_TTL: Duration = Duration::from_secs(10 * 60);
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// How long Settings waits for the public address to answer.
const CHECK_WAIT: Duration = Duration::from_secs(5);
/// How long a new tunnel is left alone. A look before the new name is out
/// would make the resolver remember that it does not exist.
const SETTLE: Duration = Duration::from_secs(10);
/// Names the record among the server's sealed values.
const SEALED_AS: &str = "cloudflare tunnel";
const SIGN_IN_FIRST: &str = "Sign in with Cloudflare first.";

/// A sign-in under way in the browser.
struct Pending {
    state: String,
    verifier: SecretString,
    redirect_uri: String,
    created: Instant,
}

/// A finished sign-in, kept in memory only.
#[derive(Clone)]
struct Session {
    token: SecretString,
    zones: Vec<Zone>,
    created: Instant,
}

/// What the server saves about its place on Cloudflare.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    site: Site,
    /// False after a stop, until the site is removed.
    active: bool,
}

pub(super) struct Cloudflare {
    client_id: Option<String>,
    endpoints: Endpoints,
    runner: Runner,
    pending: Mutex<Option<Pending>>,
    session: Mutex<Option<Session>>,
    /// Held while something on Cloudflare changes.
    changing: AsyncMutex<()>,
}

impl Cloudflare {
    pub(super) fn new(client_id: Option<String>) -> Self {
        Self::with(client_id, Endpoints::default(), Install::find())
    }

    fn with(client_id: Option<String>, endpoints: Endpoints, install: Option<Install>) -> Self {
        Self {
            client_id: client_id.filter(|id| !id.trim().is_empty()),
            endpoints,
            runner: Runner::new(install),
            pending: Mutex::default(),
            session: Mutex::default(),
            changing: AsyncMutex::default(),
        }
    }

    fn unavailable(&self) -> Option<String> {
        if !self.runner.installed() {
            return Some(
                "This server has no cloudflared. Use the Thingy server image, or install it."
                    .to_owned(),
            );
        }

        self.client_id.is_none().then(|| {
            "Cloudflare sign-in is not set up on this server. Set cloudflare_client_id in its \
             config.toml."
                .to_owned()
        })
    }

    fn session(&self) -> Option<Session> {
        let mut session = crate::lock(&self.session);
        session.take_if(|session| session.created.elapsed() >= SIGN_IN_TTL);
        session.clone()
    }

    fn api(&self, session: &Session) -> Result<Api, ApiError> {
        Ok(Api::new(client()?, &self.endpoints, session.token.clone()))
    }
}

fn client() -> Result<Client, ApiError> {
    let client = thingy_proto::https::client().timeout(HTTP_TIMEOUT).build();
    Ok(client.context("building the Cloudflare client")?)
}

fn refused(error: CloudflareError) -> ApiError {
    ApiError::bad_request(error.to_string())
}

impl App {
    /// How the server is published now, as `user` sees it.
    pub(crate) async fn cloudflare_state(&self, user: &User) -> Result<CloudflareState> {
        let can_change = self.is_owner(user).await?;
        let saved = self.cloudflare_saved().await?;
        let session = self.cloudflare.session().filter(|_| can_change);
        let signed_in = session.is_some();
        let zones = session.map(|session| session.zones).unwrap_or_default();
        let (published, leftover) = match saved {
            Some(Saved { site, active: true }) => {
                let problem = self.site_problem(&site).await;
                let site = CloudflareSite {
                    url: site.url(),
                    connected: problem.is_none(),
                    problem,
                };
                (Some(site), None)
            }
            Some(Saved { site, .. }) => (None, Some(site.url())),
            None => (None, None),
        };

        Ok(CloudflareState {
            unavailable: self.cloudflare.unavailable(),
            can_change,
            signed_in,
            zones: zones
                .into_iter()
                .map(|zone| CloudflareZone {
                    id: zone.id,
                    name: zone.name,
                })
                .collect(),
            published,
            leftover,
        })
    }

    /// The page where the owner allows Thingy; it comes back to `redirect_uri`.
    pub(crate) async fn start_cloudflare_sign_in(
        &self,
        user: &User,
        redirect_uri: &str,
    ) -> Result<ProviderAuthStart, ApiError> {
        self.require_owner(user).await?;

        if let Some(why) = self.cloudflare.unavailable() {
            return Err(ApiError::bad_request(why));
        }

        validate_loopback_redirect(redirect_uri, CALLBACK_PATH)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let client_id = self.cloudflare.client_id.as_deref().unwrap_or_default();
        let pkce = Pkce::generate();
        let state = random_state();
        let url = cloudflare::authorize_url(
            &self.cloudflare.endpoints,
            client_id,
            redirect_uri,
            &pkce,
            &state,
        )
        .context("building the Cloudflare sign-in page")?;
        *crate::lock(&self.cloudflare.pending) = Some(Pending {
            state: state.clone(),
            verifier: pkce.verifier,
            redirect_uri: redirect_uri.to_owned(),
            created: Instant::now(),
        });

        Ok(ProviderAuthStart {
            auth_url: url.into(),
            state,
        })
    }

    /// Finishes the sign-in and reads the owner's domains.
    pub(crate) async fn finish_cloudflare_sign_in(
        &self,
        user: &User,
        code: &str,
        state: &str,
    ) -> Result<CloudflareState, ApiError> {
        self.require_owner(user).await?;
        let pending = crate::lock(&self.cloudflare.pending)
            .take_if(|pending| pending.state == state)
            .filter(|pending| pending.created.elapsed() < SIGN_IN_TTL)
            .ok_or_else(|| ApiError::bad_request("This sign-in expired. Start it again."))?;
        let client_id = self.cloudflare.client_id.as_deref().unwrap_or_default();
        let token = cloudflare::exchange(
            &client()?,
            &self.cloudflare.endpoints,
            client_id,
            &pending.redirect_uri,
            code,
            &pending.verifier,
        )
        .await
        .map_err(refused)?;
        let mut session = Session {
            token,
            zones: Vec::new(),
            created: Instant::now(),
        };
        session.zones = self
            .cloudflare
            .api(&session)?
            .zones()
            .await
            .map_err(refused)?;
        *crate::lock(&self.cloudflare.session) = Some(session);
        Ok(self.cloudflare_state(user).await?)
    }

    /// Publishes the server, in a task of its own: an app that goes away
    /// half way must not leave a tunnel nobody knows of.
    pub(crate) async fn publish_on_cloudflare(
        self: &Arc<Self>,
        user: &Arc<User>,
        request: PublishOnCloudflare,
    ) -> Result<CloudflarePublished, ApiError> {
        self.require_owner(user).await?;
        let (app, user) = (self.clone(), user.clone());
        let publishing = tokio::spawn(async move { app.publish(&user, request).await });
        publishing.await.context("publishing on Cloudflare")?
    }

    async fn publish(
        &self,
        user: &User,
        PublishOnCloudflare {
            zone,
            name,
            replace,
        }: PublishOnCloudflare,
    ) -> Result<CloudflarePublished, ApiError> {
        let _changing = self.change_cloudflare()?;

        if let Some(why) = self.cloudflare.unavailable() {
            return Err(ApiError::bad_request(why));
        }

        let listen = self
            .http_listen
            .ok_or_else(|| ApiError::bad_request("This server does not listen on HTTP."))?;
        let session = self
            .cloudflare
            .session()
            .ok_or_else(|| ApiError::bad_request(SIGN_IN_FIRST))?;
        let zone = session
            .zones
            .iter()
            .find(|known| known.id == zone)
            .ok_or_else(|| ApiError::bad_request("Pick one of your domains."))?;
        let host = cloudflare::hostname(&name, &zone.name).map_err(refused)?;
        let api = self.cloudflare.api(&session)?;

        match self.cloudflare_saved().await? {
            Some(Saved { active: true, .. }) => {
                return Err(ApiError::Conflict {
                    message: "Stop publishing the current address first.".to_owned(),
                });
            }
            // One address at a time: what a stop left goes first.
            Some(Saved { site, .. }) => {
                api.remove(&site, &[]).await.map_err(|error| {
                    ApiError::bad_request(format!(
                        "{} is still on Cloudflare. Remove or forget it first. {error}",
                        site.host
                    ))
                })?;
                self.save_cloudflare(None, user.id()).await?;
            }
            None => {}
        }

        let plan = Plan {
            zone,
            host: &host,
            origin: &cloudflare::origin(listen),
            replace,
        };
        let (site, replaced) = match api.publish(&plan).await.map_err(refused)? {
            Published::Done { site, replaced } => (site, replaced),
            Published::InUse(records) => {
                return Ok(CloudflarePublished {
                    state: self.cloudflare_state(user).await?,
                    in_use: records
                        .into_iter()
                        .map(|record| CloudflareRecord {
                            kind: record.kind,
                            content: record.content,
                        })
                        .collect(),
                });
            }
        };
        let saved = Saved {
            site: site.clone(),
            active: true,
        };

        if let Err(error) = self.save_cloudflare(Some(&saved), user.id()).await {
            // Without the record nobody could run or remove it later.
            if let Err(left) = api.remove(&site, &replaced).await {
                log::error!("cloudflare: a tunnel that was not saved stayed: {left}");
            }

            return Err(error.into());
        }

        self.cloudflare.runner.start(site.token()).await;
        self.set_public_url(Some(site.url()), user.id()).await?;
        *crate::lock(&self.cloudflare.session) = None;
        Ok(CloudflarePublished {
            state: self.cloudflare_state(user).await?,
            in_use: Vec::new(),
        })
    }

    /// Ends the tunnel at once; what it made stays on Cloudflare.
    pub(crate) async fn stop_cloudflare(&self, user: &User) -> Result<CloudflareState, ApiError> {
        self.require_owner(user).await?;
        let _changing = self.change_cloudflare()?;

        if let Some(mut saved) = self.cloudflare_saved().await? {
            // Saved first, so a restart now does not publish it again.
            saved.active = false;
            self.save_cloudflare(Some(&saved), user.id()).await?;
            self.cloudflare.runner.stop().await;
            self.match_public_url(&saved, user.id()).await?;
        }

        Ok(self.cloudflare_state(user).await?)
    }

    /// Removes the tunnel and record a stop left on Cloudflare; `forget`
    /// leaves them there and only drops them from the server.
    pub(crate) async fn remove_cloudflare(
        &self,
        user: &User,
        forget: bool,
    ) -> Result<CloudflareState, ApiError> {
        self.require_owner(user).await?;
        let _changing = self.change_cloudflare()?;

        match self.cloudflare_saved().await? {
            Some(Saved { active: true, .. }) => {
                return Err(ApiError::bad_request("Stop publishing first."));
            }
            Some(Saved { site, .. }) => {
                if !forget {
                    let session = self
                        .cloudflare
                        .session()
                        .ok_or_else(|| ApiError::bad_request(SIGN_IN_FIRST))?;
                    let api = self.cloudflare.api(&session)?;
                    api.remove(&site, &[]).await.map_err(refused)?;
                }

                self.save_cloudflare(None, user.id()).await?;
            }
            None => {}
        }

        Ok(self.cloudflare_state(user).await?)
    }

    /// Runs the saved tunnel again after a restart. The server starts without
    /// it when it cannot: only the public address needs it.
    pub async fn start_cloudflare(&self) {
        let saved = match self.cloudflare_saved().await {
            Ok(Some(saved)) => saved,
            Ok(None) => return,
            Err(error) => {
                log::error!("cloudflare: unable to start the tunnel: {error:#}");
                return;
            }
        };

        if saved.active {
            self.cloudflare.runner.start(saved.site.token()).await;
        }

        // A crash may have come between the record and the URL.
        if let Err(error) = self.match_public_url(&saved, SEALED_AS).await {
            log::error!("cloudflare: unable to set the public URL: {error:#}");
        }
    }

    /// Makes the public URL the published address, or clears it once stopped.
    async fn match_public_url(&self, Saved { site, active }: &Saved, by: &str) -> Result<()> {
        let ours = self.public_url() == Some(site.url());

        match active {
            true if !ours => self.set_public_url(Some(site.url()), by).await,
            false if ours => self.set_public_url(None, by).await,
            _ => Ok(()),
        }
    }

    /// Ends the tunnel's process as the server stops; it starts again with it.
    pub async fn stop_tunnel(&self) {
        self.cloudflare.runner.stop().await;
    }

    /// Refuses a change of the public URL while Cloudflare publishing sets it.
    pub(crate) async fn check_public_url_free(&self) -> Result<(), ApiError> {
        match self.cloudflare_saved().await? {
            Some(Saved { active: true, .. }) => Err(ApiError::bad_request(
                "Cloudflare publishing sets the public URL. Stop publishing to change it.",
            )),
            _ => Ok(()),
        }
    }

    /// Why the address does not reach this server; `None` when it does.
    async fn site_problem(&self, site: &Site) -> Option<String> {
        let origin = self.http_listen.map(cloudflare::origin);

        if origin.as_ref() != Some(&site.origin) {
            return Some(
                "The server's local address changed. Stop publishing, then publish again."
                    .to_owned(),
            );
        }

        match self.cloudflare.runner.age() {
            None => return Some("The tunnel is not running.".to_owned()),
            Some(age) if age < SETTLE => return Some("Starting.".to_owned()),
            Some(_) => {}
        }

        self.address_problem(&site.url()).await
    }

    /// Why `base` does not reach this server; `None` when it does.
    async fn address_problem(&self, base: &str) -> Option<String> {
        let url = format!("{base}{SERVER_PATH}");
        let look = async {
            let answer = client().ok()?.get(url).send().await.ok()?;
            let info: ServerInfo = decode(&answer.bytes().await.ok()?).ok()?;
            Some(info.id)
        };

        match tokio::time::timeout(CHECK_WAIT, look).await {
            Ok(Some(id)) if self.server_id.is_some_and(|ours| ours.to_string() == id) => None,
            Ok(Some(_)) => Some("Another server answers at this address.".to_owned()),
            _ => Some("The address does not answer yet.".to_owned()),
        }
    }

    async fn require_owner(&self, user: &User) -> Result<(), ApiError> {
        match self.is_owner(user).await? {
            true => Ok(()),
            false => Err(ApiError::Unauthorized {}),
        }
    }

    fn change_cloudflare(&self) -> Result<tokio::sync::MutexGuard<'_, ()>, ApiError> {
        self.cloudflare
            .changing
            .try_lock()
            .map_err(|_| ApiError::Conflict {
                message: "Another change to Cloudflare is under way.".to_owned(),
            })
    }

    async fn cloudflare_saved(&self) -> Result<Option<Saved>> {
        let Some(sealed) = self.store.cloudflare_sealed().await? else {
            return Ok(None);
        };
        let owner = ServerAuthOwner {
            provider: SEALED_AS,
        };
        let saved = self
            .credential_key
            .open_server_auth(&owner, &sealed)
            .and_then(|plain| Ok(serde_json::from_str(plain.expose_secret())?));

        // Counts as none, as after a change of the server's key: it can never
        // be read again, and must not keep the owner from publishing.
        Ok(saved
            .inspect_err(|error| {
                log::error!("cloudflare: the saved tunnel is unreadable: {error:#}")
            })
            .ok())
    }

    async fn save_cloudflare(&self, saved: Option<&Saved>, by: &str) -> Result<()> {
        let sealed = match saved {
            Some(saved) => {
                let owner = ServerAuthOwner {
                    provider: SEALED_AS,
                };
                let plain = SecretString::from(serde_json::to_string(saved)?);
                Some(self.credential_key.seal_server_auth(&owner, &plain)?)
            }
            None => None,
        };
        self.store
            .set_cloudflare_sealed(sealed.as_deref(), by)
            .await
    }
}

#[cfg(test)]
#[path = "../tests/app_cloudflare.rs"]
mod tests;
