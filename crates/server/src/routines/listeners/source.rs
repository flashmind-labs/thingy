//! What a listener connects to, as it is saved and as the agent's tool takes it.

use crate::vault::{HostPattern, SecretName};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::Value;
use std::fmt;
use url::{Host, Url};

const MAX_TEXT: usize = 2000;
/// The most messages sent once a WebSocket is open.
pub(super) const MAX_SENT: usize = 10;

/// The Tractive hosts: one signs in and the other streams.
pub(super) const TRACTIVE_API: &str = "graph.tractive.com";
pub(super) const TRACTIVE_CHANNEL: &str = "channel.tractive.com";

/// Where a listener's events come from. Secrets are named, never held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Tractive(TractiveSource),
    Http(HttpSource),
    Websocket(WebSocketSource),
    Mqtt(MqttSource),
}

/// A Tractive account's trackers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TractiveSource {
    pub email_secret: SecretName,
    pub password_secret: SecretName,
    /// What to tell about; positions are never passed on.
    pub signals: Vec<Signal>,
}

/// Something about a tracker that changes.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::AsRefStr, strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Signal {
    LowBattery,
    Charging,
    TrackerState,
    /// In or out of a power saving zone, such as home.
    PowerSavingZone,
}

/// A response that stays open and holds one event after another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpSource {
    pub url: Url,
    #[serde(default)]
    pub method: Method,
    pub format: Format,
    #[serde(default)]
    pub auth: Option<Auth>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Get,
    Post,
}

/// How the events are told apart in the response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// One on each line.
    JsonLines,
    ServerSentEvents,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebSocketSource {
    pub url: Url,
    #[serde(default)]
    pub auth: Option<Auth>,
    /// Sent in this order once the connection is open, such as a login and a subscription.
    #[serde(default)]
    pub send: Vec<Template>,
}

/// A message to send, with `{{NAME}}` where the value of the secret `NAME` goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Template {
    text: String,
    /// The secrets `text` names, in order.
    secrets: Vec<SecretName>,
}

#[derive(Debug, thiserror::Error)]
#[error("write a secret in a message as {{{{NAME}}}}, with its name in Settings > Secrets")]
pub struct TemplateError;

impl TryFrom<String> for Template {
    type Error = TemplateError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let secrets = text
            .split("{{")
            .skip(1)
            .map(|after| {
                let (name, _) = after.split_once("}}").ok_or(TemplateError)?;
                let secret: SecretName = name.parse().map_err(|_| TemplateError)?;
                // The name is put back as it is written, so spaces around it would not match.
                (secret.as_ref() == name)
                    .then_some(secret)
                    .ok_or(TemplateError)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { text, secrets })
    }
}

impl From<Template> for String {
    fn from(template: Template) -> Self {
        template.text
    }
}

impl AsRef<str> for Template {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl Template {
    pub(super) fn secrets(&self) -> &[SecretName] {
        &self.secrets
    }

    /// The message with the value `open` gives for each secret, escaped where the message is JSON.
    pub(super) fn fill<E>(
        &self,
        mut open: impl FnMut(&SecretName) -> Result<SecretString, E>,
    ) -> Result<SecretString, E> {
        let json = serde_json::from_str::<IgnoredAny>(&self.text).is_ok();
        let mut rest = self.text.as_str();
        let mut filled = String::new();

        // One pass from the left, so a value that looks like a placeholder stays as it is.
        for name in &self.secrets {
            let Some((before, after)) = rest.split_once(&format!("{{{{{name}}}}}")) else {
                break;
            };
            let secret = open(name)?;
            filled.push_str(before);

            match json {
                true => {
                    let quoted = Value::from(secret.expose_secret()).to_string();
                    filled.push_str(&quoted[1..quoted.len() - 1]);
                }
                false => filled.push_str(secret.expose_secret()),
            }

            rest = after;
        }

        filled.push_str(rest);
        Ok(filled.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MqttSource {
    pub host: String,
    #[serde(default = "mqtts_port")]
    pub port: u16,
    pub topic: String,
    #[serde(default)]
    pub login: Option<MqttLogin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MqttLogin {
    pub username: String,
    pub password_secret: SecretName,
}

fn mqtts_port() -> u16 {
    8883
}

/// Where a request carries its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Auth {
    Bearer {
        secret: SecretName,
    },
    Basic {
        username: String,
        secret: SecretName,
    },
    Header {
        name: String,
        secret: SecretName,
    },
    Query {
        name: String,
        secret: SecretName,
    },
}

impl Auth {
    fn secret(&self) -> &SecretName {
        match self {
            Auth::Bearer { secret }
            | Auth::Basic { secret, .. }
            | Auth::Header { secret, .. }
            | Auth::Query { secret, .. } => secret,
        }
    }
}

/// Why a source is refused, worded for the agent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    #[error("The address must start with {0}://. Listeners only connect over TLS.")]
    Scheme(&'static str),
    #[error("The host must be a public host name, not an IP address or a local name.")]
    Host,
    #[error("The address must not hold a user name, a password or a fragment.")]
    Credentials,
    #[error("Pick at least one signal.")]
    NoSignals,
    #[error("At most {MAX_SENT} messages can be sent once it is connected.")]
    TooManyMessages,
    #[error("The MQTT topic is not a valid topic filter.")]
    Topic,
    #[error("{0} is too long.")]
    TooLong(&'static str),
}

impl Source {
    /// Checks what serde cannot, on saving and again before each connection.
    pub(super) fn check(&self) -> Result<(), SourceError> {
        match self {
            Source::Tractive(source) => match source.signals.is_empty() {
                true => Err(SourceError::NoSignals),
                false => Ok(()),
            },
            Source::Http(source) => check_url(&source.url, "https"),
            Source::Websocket(source) => {
                if source.send.len() > MAX_SENT {
                    return Err(SourceError::TooManyMessages);
                }

                for message in &source.send {
                    short("A message to send", message.as_ref())?;
                }

                check_url(&source.url, "wss")
            }
            Source::Mqtt(source) => {
                short("topic", &source.topic)?;

                if !rumqttc::valid_filter(&source.topic) {
                    return Err(SourceError::Topic);
                }

                check_host(&source.host)
            }
        }
    }

    /// The hosts it connects to, each of which gets a secret or a token made from one.
    pub(super) fn hosts(&self) -> Vec<&str> {
        match self {
            Source::Tractive(_) => vec![TRACTIVE_API, TRACTIVE_CHANNEL],
            Source::Http(HttpSource { url, .. })
            | Source::Websocket(WebSocketSource { url, .. }) => {
                url.host_str().into_iter().collect()
            }
            Source::Mqtt(source) => vec![&source.host],
        }
    }

    /// What it connects to in full, as it is reached: the path and the query can tell the host
    /// something too. For a card that has to show all of it.
    pub(crate) fn addresses(&self) -> Vec<String> {
        match self {
            Source::Http(HttpSource { url, .. })
            | Source::Websocket(WebSocketSource { url, .. }) => vec![url.to_string()],
            Source::Mqtt(source) => vec![format!("mqtts://{}:{}", source.host, source.port)],
            Source::Tractive(_) => self
                .hosts()
                .iter()
                .map(|host| format!("https://{host}/"))
                .collect(),
        }
    }

    /// The secrets it signs in with.
    pub(super) fn secrets(&self) -> Vec<&SecretName> {
        match self {
            Source::Tractive(source) => vec![&source.email_secret, &source.password_secret],
            Source::Http(source) => source.auth.iter().map(Auth::secret).collect(),
            Source::Websocket(source) => {
                let sent = source.send.iter().flat_map(Template::secrets);
                source.auth.iter().map(Auth::secret).chain(sent).collect()
            }
            Source::Mqtt(source) => source
                .login
                .iter()
                .map(|login| &login.password_secret)
                .collect(),
        }
    }
}

/// The kind and hosts, for the user and the agent; no path or query, which may hold a key.
impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Source::Tractive(_) => "Tractive",
            Source::Http(_) => "HTTP stream",
            Source::Websocket(_) => "WebSocket",
            Source::Mqtt(_) => "MQTT",
        };
        write!(f, "{kind} at {}", self.hosts().join(" and "))
    }
}

fn check_url(url: &Url, scheme: &'static str) -> Result<(), SourceError> {
    if url.scheme() != scheme {
        return Err(SourceError::Scheme(scheme));
    }

    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(SourceError::Credentials);
    }

    short("The address", url.as_str())?;

    match url.host() {
        Some(Host::Domain(name)) => check_host(name),
        _ => Err(SourceError::Host),
    }
}

/// A name a secret could be allowed for, so never an IP address or `localhost`.
fn check_host(host: &str) -> Result<(), SourceError> {
    match host.parse::<HostPattern>() {
        Ok(pattern) if pattern.as_ref() == host && !host.starts_with('*') => Ok(()),
        _ => Err(SourceError::Host),
    }
}

fn short(what: &'static str, text: &str) -> Result<(), SourceError> {
    match text.len() > MAX_TEXT {
        true => Err(SourceError::TooLong(what)),
        false => Ok(()),
    }
}
