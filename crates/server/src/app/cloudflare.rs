//! Publishing the server on the owner's Cloudflare domain: who may, what is
//! saved, and when the tunnel runs.

use super::App;
use crate::{
    account::{credentials::ServerAuthOwner, user::User},
    apps::cloudflare::{self, Api, CloudflareError, Install, Plan, Published, Runner, Site, Zone},
    protocol::{
        ApiError, CloudflarePublished, CloudflareRecord, CloudflareSite, CloudflareState,
        CloudflareZone, ProviderAuthStart, PublishOnCloudflare,
    },
};
use anyhow::{Context, Result};
use reqwest::{Client, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

/// How long the domains are shown before they are read again.
const ZONES_TTL: Duration = Duration::from_secs(10 * 60);
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// How long Settings waits for the public address to answer.
const CHECK_WAIT: Duration = Duration::from_secs(5);
/// How long a new tunnel is left alone. A look before the new name is out
/// would make the resolver remember that it does not exist.
const SETTLE: Duration = Duration::from_secs(10);
/// Names the record among the server's sealed values.
const SEALED_AS: &str = "cloudflare tunnel";
const SIGN_IN_FIRST: &str = "Sign in with Cloudflare first.";

/// What the server saves about its place on Cloudflare.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    site: Site,
    /// False after a stop, until the site is removed.
    active: bool,
}

/// The owner's domains and when they were read.
#[derive(Default)]
struct Zones(Mutex<Option<(Instant, Vec<Zone>)>>);

impl Zones {
    fn get(&self) -> Option<Vec<Zone>> {
        let known = crate::lock(&self.0);
        known
            .as_ref()
            .filter(|(read, _)| read.elapsed() < ZONES_TTL)
            .map(|(_, zones)| zones.clone())
    }

    fn set(&self, zones: Option<Vec<Zone>>) {
        *crate::lock(&self.0) = zones.map(|zones| (Instant::now(), zones));
    }
}

pub(super) struct Cloudflare {
    runner: Runner,
    /// The owner's domains, as last read.
    zones: Zones,
    /// Stands in for a webhook's token when the server looks whether the
    /// address reaches it, since little more than webhooks is open there.
    probe: String,
    /// Whether something on Cloudflare changes now.
    changing: AtomicBool,
}

/// A change on Cloudflare; nobody waits for it, and another one is refused until this drops.
struct Changing<'a>(&'a AtomicBool);

impl<'a> Changing<'a> {
    fn start(changing: &'a AtomicBool) -> Option<Self> {
        (!changing.swap(true, Ordering::AcqRel)).then_some(Self(changing))
    }
}

impl Drop for Changing<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Default for Cloudflare {
    fn default() -> Self {
        Self::new(Install::find())
    }
}

impl Cloudflare {
    fn new(install: Option<Install>) -> Self {
        Self {
            runner: Runner::new(install),
            zones: Zones::default(),
            probe: Uuid::new_v4().simple().to_string(),
            changing: AtomicBool::new(false),
        }
    }

    fn unavailable(&self) -> Option<String> {
        (!self.runner.installed()).then(|| {
            "This server has no cloudflared. Use the Thingy server image, or install it.".to_owned()
        })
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
        let active = saved.as_ref().is_some_and(|saved| saved.active);
        // The domains matter only while there is an address to pick.
        let zones = match can_change && !active {
            true => self.cloudflare_zones(user).await.unwrap_or_else(|error| {
                log::warn!("cloudflare: unable to use the sign-in: {error}");
                None
            }),
            false => None,
        };
        let signed_in = match active {
            true => can_change && user.has_cloudflare().await?,
            false => zones.is_some(),
        };
        let can_restart = can_change && saved.as_ref().is_some_and(|saved| self.restarts(saved));
        let (published, leftover) = match saved {
            Some(Saved { site, active: true }) => {
                let problem = self.site_problem(&site).await;
                let site = CloudflareSite {
                    url: site.url(),
                    share_page: site.share_page,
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
                .unwrap_or_default()
                .into_iter()
                .map(|zone| CloudflareZone {
                    id: zone.id,
                    name: zone.name,
                })
                .collect(),
            published,
            leftover,
            can_restart,
            assistant: Some(signed_in && self.store.cloudflare_assistant().await?),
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

        user.start_cloudflare_auth(redirect_uri).await
    }

    /// Finishes the sign-in and reads the owner's domains.
    pub(crate) async fn finish_cloudflare_sign_in(
        &self,
        user: &User,
        code: &str,
        state: &str,
        issuer: Option<&str>,
    ) -> Result<CloudflareState, ApiError> {
        self.require_owner(user).await?;
        user.finish_cloudflare_auth(code, state, issuer)
            .await
            .map_err(|error| {
                log::warn!("cloudflare: the sign-in did not finish: {error:#}");
                ApiError::bad_request("The Cloudflare sign-in did not finish. Start it again.")
            })?;
        self.cloudflare.zones.set(None);
        self.cloudflare_zones(user).await.map_err(refused)?;
        Ok(self.cloudflare_state(user).await?)
    }

    /// The owner's domains; `None` when the owner has to sign in.
    async fn cloudflare_zones(&self, user: &User) -> Result<Option<Vec<Zone>>, CloudflareError> {
        let signed_in = user.has_cloudflare().await;

        if !signed_in.map_err(CloudflareError::Unreachable)? {
            self.cloudflare.zones.set(None);
            return Ok(None);
        }

        if let Some(zones) = self.cloudflare.zones.get() {
            return Ok(Some(zones));
        }

        match Api::new(user).zones().await {
            Ok(zones) => {
                self.cloudflare.zones.set(Some(zones.clone()));
                Ok(Some(zones))
            }
            Err(CloudflareError::SignedOut) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Forgets the sign-in. A running tunnel stays.
    pub(crate) async fn sign_out_cloudflare(
        &self,
        user: &User,
    ) -> Result<CloudflareState, ApiError> {
        self.require_owner(user).await?;
        user.remove_cloudflare_login().await?;
        self.cloudflare.zones.set(None);
        Ok(self.cloudflare_state(user).await?)
    }

    /// Lets the assistant use the sign-in, or stops it.
    pub(crate) async fn set_cloudflare_assistant(
        &self,
        user: &User,
        on: bool,
    ) -> Result<CloudflareState, ApiError> {
        self.require_owner(user).await?;

        if on && !user.has_cloudflare().await? {
            return Err(ApiError::bad_request(SIGN_IN_FIRST));
        }

        user.let_assistant_use_cloudflare(on).await?;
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
        let zones = self
            .cloudflare_zones(user)
            .await
            .map_err(refused)?
            .ok_or_else(|| ApiError::bad_request(SIGN_IN_FIRST))?;
        let zone = zones
            .iter()
            .find(|known| known.id == zone)
            .ok_or_else(|| ApiError::bad_request("Pick one of your domains."))?;
        let host = cloudflare::hostname(&name, &zone.name).map_err(refused)?;
        let api = Api::new(user);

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

    /// Runs a stopped tunnel again, which needs no sign-in.
    pub(crate) async fn restart_cloudflare(
        &self,
        user: &User,
    ) -> Result<CloudflareState, ApiError> {
        self.require_owner(user).await?;
        let _changing = self.change_cloudflare()?;
        let mut saved = self
            .cloudflare_saved()
            .await?
            .filter(|saved| self.restarts(saved))
            .ok_or_else(|| ApiError::bad_request("Publish the address again instead."))?;
        saved.active = true;
        self.save_cloudflare(Some(&saved), user.id()).await?;
        self.cloudflare.runner.start(saved.site.token()).await;
        self.match_public_url(&saved, user.id()).await?;
        Ok(self.cloudflare_state(user).await?)
    }

    /// Whether `saved` is stopped and opens no more than webhooks and the share page.
    fn restarts(&self, Saved { site, active }: &Saved) -> bool {
        !active
            && site.webhooks_only
            && self.cloudflare.runner.installed()
            && self.http_listen.map(cloudflare::origin).as_ref() == Some(&site.origin)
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
                    if !user.has_cloudflare().await? {
                        return Err(ApiError::bad_request(SIGN_IN_FIRST));
                    }

                    Api::new(user).remove(&site, &[]).await.map_err(refused)?;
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
        let mut saved = match self.cloudflare_saved().await {
            Ok(Some(saved)) => saved,
            Ok(None) => return,
            Err(error) => {
                log::error!("cloudflare: unable to start the tunnel: {error:#}");
                return;
            }
        };

        // It would open all of the server: only publishing it again closes the rest.
        if saved.active && !saved.site.webhooks_only {
            log::warn!("cloudflare: stopped a tunnel that opened more than webhooks");
            saved.active = false;

            if let Err(error) = self.save_cloudflare(Some(&saved), SEALED_AS).await {
                log::error!("cloudflare: unable to save the stop: {error:#}");
            }
        }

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

    /// Whether the public URL is a tunnel that does not let the share page through.
    pub(super) async fn tunnel_hides_share_page(&self) -> Result<bool> {
        let saved = self.cloudflare_saved().await?;
        Ok(saved.is_some_and(|Saved { site, active }| active && !site.share_page))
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

    /// Whether `token` is this server looking for itself, not a webhook's.
    pub(crate) fn is_cloudflare_probe(&self, token: &str) -> bool {
        token == self.cloudflare.probe
    }

    /// Why `base` does not reach this server; `None` when it does.
    async fn address_problem(&self, base: &str) -> Option<String> {
        let url = format!("{base}/webhooks/{}", self.cloudflare.probe);
        let look = async { Some(client().ok()?.post(url).send().await.ok()?.status()) };

        match tokio::time::timeout(CHECK_WAIT, look).await {
            Ok(Some(StatusCode::NO_CONTENT)) => None,
            _ => Some("The address does not reach this server yet.".to_owned()),
        }
    }

    async fn require_owner(&self, user: &User) -> Result<(), ApiError> {
        match self.is_owner(user).await? {
            true => Ok(()),
            false => Err(ApiError::Unauthorized {}),
        }
    }

    fn change_cloudflare(&self) -> Result<Changing<'_>, ApiError> {
        Changing::start(&self.cloudflare.changing).ok_or_else(|| ApiError::Conflict {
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
