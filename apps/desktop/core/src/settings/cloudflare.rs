//! Publishing the server on the owner's Cloudflare domain. The sign-in comes
//! back to this computer, and the server does the rest.

use super::apps::{Loopback, SIGN_IN_TIMEOUT};
use crate::{
    error::{DesktopError, Result, known},
    platform::open_url,
    thingy::Thingy,
};
use std::time::Duration;
use thingy_proto::{
    ApiError, CloudflarePublished, CloudflareState, FinishCloudflareSignIn, GetCloudflare,
    PublishOnCloudflare, RemoveCloudflare, RestartCloudflare, SetCloudflareAssistant,
    SignOutCloudflare, StartCloudflareSignIn, StopCloudflare,
};

/// How long a change may take: the server makes several calls to Cloudflare for one.
const CHANGE_WAIT: Duration = Duration::from_secs(150);
const CALLBACK_PATH: &str = "/cloudflare/callback";

impl Thingy {
    /// How the server is published; `None` from a server too old to say.
    pub async fn cloudflare(&self) -> Result<Option<CloudflareState>> {
        known(self.call(GetCloudflare {}).await)
    }

    /// Opens Cloudflare's sign-in in the browser and waits until it is over.
    pub async fn connect_cloudflare(&self) -> Result<CloudflareState> {
        let loopback = Loopback::bind(CALLBACK_PATH).await?;
        let redirect_uri = loopback.redirect_uri("127.0.0.1")?;
        let started = plain(self.call(StartCloudflareSignIn { redirect_uri }).await)?;
        open_url(&started.auth_url)?;

        loopback
            .wait(
                Some(started.state),
                SIGN_IN_TIMEOUT,
                |callback| async move {
                    let finish = FinishCloudflareSignIn {
                        code: callback.code,
                        state: callback.state,
                        issuer: callback.issuer,
                    };
                    plain(self.call_within(finish, CHANGE_WAIT).await).map(drop)
                },
            )
            .await?;

        plain(self.call(GetCloudflare {}).await)
    }

    pub async fn publish_on_cloudflare(
        &self,
        zone: String,
        name: String,
        replace: bool,
    ) -> Result<CloudflarePublished> {
        let publish = PublishOnCloudflare {
            zone,
            name,
            replace,
        };
        plain(self.call_within(publish, CHANGE_WAIT).await)
    }

    pub async fn stop_cloudflare(&self) -> Result<CloudflareState> {
        plain(self.call(StopCloudflare {}).await)
    }

    /// Publishes at the stopped address again, without a sign-in.
    pub async fn restart_cloudflare(&self) -> Result<CloudflareState> {
        plain(self.call(RestartCloudflare {}).await)
    }

    pub async fn sign_out_cloudflare(&self) -> Result<CloudflareState> {
        plain(self.call_within(SignOutCloudflare {}, CHANGE_WAIT).await)
    }

    /// Lets the assistant use the sign-in, or stops it.
    pub async fn set_cloudflare_assistant(&self, on: bool) -> Result<CloudflareState> {
        plain(self.call(SetCloudflareAssistant { on }).await)
    }

    /// Removes what a stop left on Cloudflare, or only forgets it.
    pub async fn remove_cloudflare(&self, forget: bool) -> Result<CloudflareState> {
        let remove = RemoveCloudflare { forget };
        plain(self.call_within(remove, CHANGE_WAIT).await)
    }
}

/// The server's own words, without the kind of error in front.
fn plain<T>(answer: Result<T>) -> Result<T> {
    answer.map_err(|error| match error {
        DesktopError::Api(ApiError::BadRequest { message } | ApiError::Conflict { message }) => {
            DesktopError::BadRequest(message)
        }
        DesktopError::Api(ApiError::Unauthorized {}) => {
            DesktopError::BadRequest("Only the server's owner can do this.".to_owned())
        }
        error => error,
    })
}
