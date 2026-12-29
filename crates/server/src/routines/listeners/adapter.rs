//! What every source has in common: it opens with the user's secrets and gives its messages one
//! by one, until it fails.

use super::{
    Source, http::HttpAdapter, mqtt::MqttAdapter, network::Network, tractive::TractiveAdapter,
    websocket::WebSocketAdapter,
};
use crate::{account::user::User, store::OpenedSecret, vault::SecretName};
use async_trait::async_trait;
use futures::stream::BoxStream;
use reqwest::{StatusCode, header::RETRY_AFTER};
use secrecy::{ExposeSecret, SecretString};
use std::time::Duration;

/// The longest message taken.
pub(super) const MAX_MESSAGE: usize = 256 * 1024;
/// The longest a source's own wait is honored for.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// Why a connection ended or never opened. It goes to the logs and the status, so it holds
/// nothing a source sent, and no address.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Failure {
    #[error("it refused the saved sign-in")]
    Refused,
    #[error("it needs the secret {0}, which is not in Settings > Secrets")]
    NoSecret(SecretName),
    #[error("the secret {0} is not allowed for every host it connects to")]
    SecretHost(SecretName),
    /// An error in the reply to a request it was sent, with the code the reply gives.
    #[error("it answered a message sent to it with an error{}", .0.map(|code| format!(" ({code})")).unwrap_or_default())]
    Rejected(Option<i64>),
    #[error("its settings are no longer taken")]
    Settings,
    #[error("it answered {status}")]
    Status {
        status: StatusCode,
        retry_after: Option<Duration>,
    },
    #[error("its host has no public address")]
    NotPublic,
    #[error("it could not be reached")]
    Unreachable,
    #[error("it said nothing for too long")]
    Silent,
    #[error("it closed the connection")]
    Closed,
    #[error("it sent a message that is too long")]
    TooLong,
    #[error("it did not speak the protocol")]
    Protocol,
    #[error("its sign-in was due for renewal")]
    Renewal,
    #[error("the secrets could not be read")]
    Storage,
}

impl Failure {
    /// Whether only the user can put it right, so trying again would repeat a refused sign-in.
    pub(super) fn needs_user(&self) -> bool {
        matches!(
            self,
            Failure::Refused | Failure::NoSecret(_) | Failure::SecretHost(_) | Failure::Settings
        )
    }

    pub(super) fn retry_after(&self) -> Option<Duration> {
        match self {
            Failure::Status { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// The failure in a response's status; `None` when it went well.
    pub(super) fn of(response: &reqwest::Response) -> Option<Self> {
        let status = response.status();

        if status.is_success() {
            return None;
        }

        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Some(Failure::Refused);
        }

        let retry_after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.parse().ok())
            .map(|seconds| Duration::from_secs(seconds).min(MAX_RETRY_AFTER));
        Some(Failure::Status {
            status,
            retry_after,
        })
    }
}

/// The error itself is dropped, since it may print the address.
impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        match error.is_timeout() {
            true => Failure::Silent,
            false => Failure::Unreachable,
        }
    }
}

pub(super) type Messages = BoxStream<'static, Result<String, Failure>>;

/// A source's connection. One adapter lives as long as its listener's session, so it can keep a
/// token between connections.
#[async_trait]
pub(super) trait Adapter: Send {
    async fn open(&mut self, dial: &mut Dial<'_>) -> Result<Messages, Failure>;
}

pub(super) fn of(source: &Source) -> Box<dyn Adapter> {
    match source.clone() {
        Source::Tractive(source) => Box::new(TractiveAdapter::from(source)),
        Source::Http(source) => Box::new(HttpAdapter(source)),
        Source::Websocket(source) => Box::new(WebSocketAdapter(source)),
        Source::Mqtt(source) => Box::new(MqttAdapter(source)),
    }
}

/// Opens a connection to `source`, which `adapter` is for, with the user's secrets as they are
/// now, and gives those it used too, for [`scrub`].
pub(super) async fn open(
    adapter: &mut dyn Adapter,
    source: &Source,
    user: &User,
    network: &Network,
    idle: Duration,
) -> Result<(Messages, Vec<SecretString>), Failure> {
    let mut names = Vec::new();

    for name in source.secrets() {
        if !names.contains(&name) {
            names.push(name);
        }
    }

    let secrets = user.open_named(&names).await.map_err(|error| {
        log::warn!("listeners: unable to read secrets: {error:#}");
        Failure::Storage
    })?;
    let mut dial = Dial::new(network, idle, secrets);
    let messages = adapter.open(&mut dial).await?;
    Ok((messages, dial.into_used()))
}

/// What an adapter opens a connection with.
pub(super) struct Dial<'a> {
    pub(super) network: &'a Network,
    /// How long a source may say nothing.
    pub(super) idle: Duration,
    /// Those of the source, as they are now.
    pub(super) secrets: Vec<OpenedSecret>,
    /// The values given to the source, to hide should it send one back.
    used: Vec<SecretString>,
}

impl<'a> Dial<'a> {
    pub(super) fn new(network: &'a Network, idle: Duration, secrets: Vec<OpenedSecret>) -> Self {
        Self {
            network,
            idle,
            secrets,
            used: Vec::new(),
        }
    }

    /// The value of `name`, when the user allows it for each of `hosts`: every host that gets it
    /// or something made from it.
    pub(super) fn secret(
        &mut self,
        name: &SecretName,
        hosts: &[&str],
    ) -> Result<SecretString, Failure> {
        let secret = self
            .secrets
            .iter()
            .find(|secret| secret.name == *name)
            .ok_or_else(|| Failure::NoSecret(name.clone()))?;
        let allowed = hosts
            .iter()
            .all(|host| secret.hosts.iter().any(|pattern| pattern.matches(host)));

        if !allowed {
            return Err(Failure::SecretHost(name.clone()));
        }

        let value = secret.value.clone();
        self.hide(value.clone());
        Ok(value)
    }

    /// Hides `value` in what the source sends.
    pub(super) fn hide(&mut self, value: SecretString) {
        self.used.push(value);
    }

    pub(super) fn into_used(self) -> Vec<SecretString> {
        self.used
    }
}

/// `message` without any of `secrets`, plain or as JSON writes it.
pub(super) fn scrub(message: String, secrets: &[SecretString]) -> String {
    let mut message = message;

    for secret in secrets {
        let value = secret.expose_secret();
        let quoted = serde_json::Value::from(value).to_string();

        for form in [value, quoted.trim_matches('"')] {
            if !form.is_empty() && message.contains(form) {
                message = message.replace(form, "[SECRET]");
            }
        }
    }

    message
}
