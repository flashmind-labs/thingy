//! The Tractive channel, which tells about an account's pet trackers as it happens. Tractive
//! documents no API: this follows `Channel.listen` of aiotractive 2.1.2
//! (<https://github.com/zhulik/aiotractive>, MIT).

use super::{
    Format, TractiveSource,
    adapter::{Adapter, Dial, Failure, Messages},
    http::{bearer, messages, send},
    source::{TRACTIVE_API, TRACTIVE_CHANNEL},
};
use async_trait::async_trait;
use futures::{StreamExt, TryStreamExt, future::ready, stream};
use reqwest::{
    Response,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};
use tokio::time::sleep_until;

const TOKEN_PATH: &str = "/4/auth/token";
const CHANNEL_PATH: &str = "/3/channel";
/// The id aiotractive signs in with; it is public and the same for everyone.
const CLIENT_ID: &str = "625e533dc3c3b41c28a669f0";
/// The channel sends a keep-alive well within this.
const KEEP_ALIVE: Duration = Duration::from_secs(60);
/// A token is renewed this long before it ends, or at half its life when that is shorter.
const RENEW_BEFORE: Duration = Duration::from_secs(60 * 60);

/// Signs in with the account's secrets and keeps the token in memory alone.
pub(super) struct TractiveAdapter {
    source: TractiveSource,
    token: Option<Token>,
}

impl From<TractiveSource> for TractiveAdapter {
    fn from(source: TractiveSource) -> Self {
        Self {
            source,
            token: None,
        }
    }
}

#[derive(Clone)]
struct Token {
    user: String,
    value: SecretString,
    renew_at: tokio::time::Instant,
}

#[derive(Deserialize)]
struct SignedIn {
    user_id: String,
    access_token: SecretString,
    /// In seconds since 1970.
    expires_at: f64,
}

#[async_trait]
impl Adapter for TractiveAdapter {
    async fn open(&mut self, dial: &mut Dial<'_>) -> Result<Messages, Failure> {
        dial.idle = dial.idle.min(KEEP_ALIVE);

        // Read again each time, so a secret taken from a host ends the use of its token too.
        let hosts = [TRACTIVE_API, TRACTIVE_CHANNEL];
        let email = dial.secret(&self.source.email_secret, &hosts)?;
        let password = dial.secret(&self.source.password_secret, &hosts)?;
        let kept = self
            .token
            .take()
            .filter(|token| token.renew_at > tokio::time::Instant::now());

        // A kept token may have been taken back, so a refused one is renewed once.
        if let Some(token) = kept {
            let response = channel(dial, &token).await?;

            match Failure::of(&response) {
                Some(Failure::Refused) => {}
                Some(failure) => {
                    self.token = Some(token);
                    return Err(failure);
                }
                None => return Ok(self.listen(dial, token, response)),
            }
        }

        let token = sign_in(dial, &email, &password).await?;
        let response = channel(dial, &token).await?;

        match Failure::of(&response) {
            Some(Failure::Refused) => Err(Failure::Refused),
            Some(failure) => {
                self.token = Some(token);
                Err(failure)
            }
            None => Ok(self.listen(dial, token, response)),
        }
    }
}

impl TractiveAdapter {
    /// The events of `response`, until `token` is due for renewal.
    fn listen(&mut self, dial: &mut Dial<'_>, token: Token, response: Response) -> Messages {
        let renewal = stream::once(ready(Err(Failure::Renewal)));
        let renew_at = token.renew_at;
        dial.hide(token.value.clone());
        self.token = Some(token);

        messages(response, Format::JsonLines)
            .try_filter(|line| ready(is_event(line)))
            .take_until(sleep_until(renew_at))
            .chain(renewal)
            .boxed()
    }
}

/// Whether `line` is news, not the channel saying it is there.
fn is_event(line: &str) -> bool {
    serde_json::from_str::<Value>(line).is_ok_and(|message| {
        message["message"]
            .as_str()
            .is_some_and(|kind| !matches!(kind, "handshake" | "keep-alive"))
    })
}

fn headers() -> HeaderMap {
    HeaderMap::from_iter([(
        HeaderName::from_static("x-tractive-client"),
        HeaderValue::from_static(CLIENT_ID),
    )])
}

async fn sign_in(
    dial: &Dial<'_>,
    email: &SecretString,
    password: &SecretString,
) -> Result<Token, Failure> {
    let request = dial
        .network
        .http(dial.idle)?
        .post(format!("https://{TRACTIVE_API}{TOKEN_PATH}"))
        .headers(headers())
        .json(&json!({
            "platform_email": email.expose_secret(),
            "platform_token": password.expose_secret(),
            "grant_type": "tractive",
        }));
    let response = send(request, dial).await?;

    if let Some(failure) = Failure::of(&response) {
        return Err(failure);
    }

    let signed_in: SignedIn = response.json().await.map_err(|_| Failure::Protocol)?;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let ends = Duration::try_from_secs_f64(signed_in.expires_at).map_err(|_| Failure::Protocol)?;
    let life = ends.saturating_sub(now);
    let renew_in = life - RENEW_BEFORE.min(life / 2);

    Ok(Token {
        user: signed_in.user_id,
        value: signed_in.access_token,
        renew_at: tokio::time::Instant::now() + renew_in,
    })
}

async fn channel(dial: &Dial<'_>, token: &Token) -> Result<Response, Failure> {
    let user = HeaderValue::from_str(&token.user).map_err(|_| Failure::Protocol)?;
    let request = dial
        .network
        .http(dial.idle)?
        .post(format!("https://{TRACTIVE_CHANNEL}{CHANNEL_PATH}"))
        .headers(headers())
        .header("x-tractive-user", user)
        .header("authorization", bearer(&token.value)?)
        .header("accept", "application/json, text/plain, */*")
        .header("content-type", "application/json;charset=UTF-8");
    send(request, dial).await
}
