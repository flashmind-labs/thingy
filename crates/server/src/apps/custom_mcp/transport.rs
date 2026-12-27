//! How Thingy reaches a server the user added: Streamable HTTP with one of
//! several sign-in methods, or a stdio process on the user's Mac or on the
//! server. Secrets stay in `SecretString`s; the app only ever sees the method
//! and the names (`Transport::info`).

use super::hosted::{Hosted, ROOT};
use crate::protocol::{
    McpAuth, McpAuthInfo, McpComputer, McpHosted, McpPlace, McpSecretPair, McpTransport,
    McpTransportInfo, SecretText,
};
use crate::vault::{NameError, SecretName};
use base64::Engine;
use iroh::EndpointId;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

/// Longest secret a user may give: a token, a header value, a password or
/// an environment value.
pub(crate) const MAX_SECRET: usize = 8 * 1024;
/// Longest command line of a stdio server.
pub(crate) const MAX_COMMAND: usize = 4000;
/// Most saved secrets one stdio server gets.
const MAX_SECRETS: usize = 32;

/// How Thingy reaches an added server.
#[derive(Clone, Debug)]
pub enum Transport {
    /// Streamable HTTP at the row's `url`.
    Http {
        auth: Auth,
        proxy: Option<SavedProxy>,
    },
    Stdio(Stdio),
    /// A server an agent wrote, which this Thingy server runs.
    Hosted(Hosted),
}

/// What an HTTP server is reached through.
#[derive(Clone, Debug)]
pub enum SavedProxy {
    /// A proxy the user gave, by its URL.
    Url(SecretString),
    /// The user's Rayfish networks.
    Rayfish,
    /// The user's tailnet.
    Tailscale,
}

/// How the `transport` column names Rayfish and Tailscale. A server released
/// before one reads a proxy URL it cannot use, so it fails instead of
/// connecting directly.
const STORED_RAYFISH: &str = "rayfish:";
const STORED_TAILSCALE: &str = "tailscale:";

impl SavedProxy {
    fn label(&self) -> String {
        match self {
            Self::Url(url) => proxy_label(url),
            Self::Rayfish => "Rayfish".to_owned(),
            Self::Tailscale => "Tailscale".to_owned(),
        }
    }

    fn to_stored(&self) -> String {
        match self {
            Self::Url(url) => url.expose_secret().to_owned(),
            Self::Rayfish => STORED_RAYFISH.to_owned(),
            Self::Tailscale => STORED_TAILSCALE.to_owned(),
        }
    }
}

impl From<String> for SavedProxy {
    /// Reads what `to_stored` wrote.
    fn from(stored: String) -> Self {
        match stored.as_str() {
            STORED_RAYFISH => Self::Rayfish,
            STORED_TAILSCALE => Self::Tailscale,
            _ => Self::Url(stored.into()),
        }
    }
}

/// How Thingy signs in to an HTTP server.
#[derive(Clone)]
pub enum Auth {
    /// No credentials. A server that asks for a sign-in still gets the OAuth
    /// one, as servers added before the choice did.
    None,
    /// The server's own OAuth sign-in.
    SignIn,
    Bearer(SecretString),
    /// Headers sent with every request.
    Headers(Vec<Header>),
    Basic {
        user: String,
        password: SecretString,
    },
}

#[derive(Clone)]
pub struct Header {
    pub name: HeaderName,
    pub value: SecretString,
}

/// A process spoken to over its standard input and output.
#[derive(Clone, Debug)]
pub struct Stdio {
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<EnvVar>,
    /// Saved secrets it gets, read at each start.
    pub secrets: Vec<SecretName>,
    pub place: McpPlace,
    /// The user's computer it runs on, and no other. `None` for one added before
    /// servers had their own: the Mac linked last.
    pub computer: Option<Computer>,
}

/// One of the user's computers, by the key it links with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computer {
    pub id: EndpointId,
    /// Its name when it was picked.
    pub name: String,
}

#[derive(Clone)]
pub struct EnvVar {
    pub name: String,
    pub value: SecretString,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Auth::None => "None",
            Auth::SignIn => "OAuth",
            Auth::Bearer(_) => "Bearer",
            Auth::Headers(_) => "Headers",
            Auth::Basic { .. } => "Basic",
        })
    }
}

impl fmt::Debug for EnvVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// Why a transport the user gave is refused, worded for them.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error("Give the token.")]
    NoToken,
    #[error("A token, header value, password or environment value is too long.")]
    TooLong,
    #[error("Give at least one header with a name and a value.")]
    NoHeaders,
    #[error("{0:?} is not a header name.")]
    HeaderName(String),
    #[error("The value of the header {0} has characters a header cannot carry.")]
    HeaderValue(String),
    #[error("Give the user name for basic sign-in.")]
    NoUser,
    #[error("A basic sign-in user name cannot hold a colon.")]
    UserColon,
    #[error("Give the command that starts the server.")]
    NoCommand,
    #[error("The command line is too long.")]
    CommandTooLong,
    #[error("A server gets at most 32 secrets.")]
    TooManySecrets,
    #[error("{0} is both a secret and an environment variable: keep one.")]
    SecretAndEnv(String),
    #[error(transparent)]
    Secret(#[from] NameError),
    #[error("{0:?} is not an environment variable name.")]
    EnvName(String),
    #[error("Choose where the server runs: on the Mac or on the server.")]
    NoPlace,
    #[error("Enter an HTTP, HTTPS or SOCKS5h proxy URL without a path, query or fragment.")]
    InvalidProxy,
    #[error("OAuth sign-in through an MCP proxy is unsupported.")]
    ProxyOAuth,
    #[error("OAuth sign-in cannot go through Rayfish yet.")]
    RayfishOAuth,
    #[error("OAuth sign-in cannot go through Tailscale yet.")]
    TailscaleOAuth,
}

pub(crate) fn checked_proxy(text: &SecretText) -> Result<SecretString, TransportError> {
    let value = secret(text)?.ok_or(TransportError::InvalidProxy)?;
    let url =
        reqwest::Url::parse(value.expose_secret()).map_err(|_| TransportError::InvalidProxy)?;

    if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
        return Err(TransportError::InvalidProxy);
    }

    super::direct::parse_proxy(value.expose_secret()).map_err(|_| TransportError::InvalidProxy)?;
    Ok(value)
}

pub(crate) fn proxy_label(value: &SecretString) -> String {
    use reqwest::Url;
    use url::Position;
    match Url::parse(value.expose_secret()) {
        Ok(url) => format!(
            "{}://{}",
            url.scheme(),
            &url[Position::BeforeHost..Position::AfterPort]
        ),
        Err(_) => "Invalid proxy".to_owned(),
    }
}

impl Transport {
    pub(crate) fn proxy(&self) -> Option<&SavedProxy> {
        match self {
            Self::Http { proxy, .. } => proxy.as_ref(),
            Self::Stdio(_) | Self::Hosted(_) => None,
        }
    }

    pub(crate) fn proxied(&self, name: &str) -> bool {
        self.proxy().is_some() || super::proxy_key(name).is_some()
    }

    /// The transport the app asked for, checked. `Http`'s URL is checked
    /// apart, by `check_url`, and the computer by `User::checked_transport`.
    pub(crate) fn from_request(transport: McpTransport) -> Result<(Self, String), TransportError> {
        match transport {
            McpTransport::ProxiedHttp { url, auth, proxy } => {
                if auth == McpAuth::OAuth {
                    return Err(TransportError::ProxyOAuth);
                }
                Ok((
                    Self::Http {
                        auth: Auth::try_from(auth)?,
                        proxy: Some(SavedProxy::Url(checked_proxy(&proxy)?)),
                    },
                    url,
                ))
            }
            McpTransport::RayfishHttp { url, auth } => {
                if auth == McpAuth::OAuth {
                    return Err(TransportError::RayfishOAuth);
                }
                Ok((
                    Self::Http {
                        auth: Auth::try_from(auth)?,
                        proxy: Some(SavedProxy::Rayfish),
                    },
                    url,
                ))
            }
            McpTransport::TailscaleHttp { url, auth } => {
                if auth == McpAuth::OAuth {
                    return Err(TransportError::TailscaleOAuth);
                }
                Ok((
                    Self::Http {
                        auth: Auth::try_from(auth)?,
                        proxy: Some(SavedProxy::Tailscale),
                    },
                    url,
                ))
            }
            McpTransport::Http { url, auth } => Ok((
                Transport::Http {
                    auth: Auth::try_from(auth)?,
                    proxy: None,
                },
                url,
            )),
            McpTransport::Stdio {
                command,
                args,
                env,
                place,
                computer: _,
            } => {
                let stdio = Stdio::new(command, args, env, place)?;
                let line = stdio.command_line();
                Ok((Transport::Stdio(stdio), line))
            }
            McpTransport::StdioWithSecrets {
                command,
                args,
                env,
                secrets,
                place,
                computer: _,
            } => {
                let stdio = Stdio::new(command, args, env, place)?.with_secrets(secrets)?;
                let line = stdio.command_line();
                Ok((Transport::Stdio(stdio), line))
            }
        }
    }

    /// The transport saved in the row's `transport` column, or for a row
    /// from before it, HTTP with its `token` or else OAuth when it signed in.
    pub(crate) fn stored(
        stored: Option<Value>,
        token: Option<SecretString>,
        sign_in: bool,
    ) -> Self {
        let parsed = stored.and_then(|value| {
            let read = serde_json::from_value::<Stored>(value).map_err(anyhow::Error::from);

            match read.and_then(Transport::try_from) {
                Ok(transport) => Some(transport),
                Err(error) => {
                    log::warn!("mcp: unreadable stored transport, reading it as HTTP: {error}");
                    None
                }
            }
        });

        parsed.unwrap_or_else(|| Transport::Http {
            proxy: None,
            auth: match (token, sign_in) {
                (Some(token), _) => Auth::Bearer(token),
                (None, true) => Auth::SignIn,
                (None, false) => Auth::None,
            },
        })
    }

    /// The transport as the `transport` column keeps it, secrets included.
    pub(crate) fn to_stored(&self) -> Value {
        serde_json::to_value(Stored::from(self)).unwrap_or(Value::Null)
    }

    /// The bearer token, also kept in the `token` column for servers
    /// released before `transport`.
    pub(crate) fn bearer(&self) -> Option<&SecretString> {
        match self {
            Transport::Http {
                auth: Auth::Bearer(token),
                ..
            } => Some(token),
            _ => None,
        }
    }

    pub(crate) fn auth(&self) -> Option<&Auth> {
        match self {
            Transport::Http { auth, .. } => Some(auth),
            Transport::Stdio(_) | Transport::Hosted(_) => None,
        }
    }

    /// Whether the flashmind registry connects it: plain HTTP, OAuth or a
    /// bearer token. Every other transport connects directly.
    pub(crate) fn via_registry(&self) -> bool {
        matches!(
            self,
            Transport::Http {
                proxy: None,
                auth: Auth::None | Auth::SignIn | Auth::Bearer(_)
            }
        )
    }

    pub(crate) fn info(&self) -> McpTransportInfo {
        match self {
            Transport::Http { auth, proxy } => McpTransportInfo::Http {
                auth: auth.info(),
                proxy: proxy.as_ref().map(SavedProxy::label),
                rayfish: matches!(proxy, Some(SavedProxy::Rayfish)),
                tailscale: matches!(proxy, Some(SavedProxy::Tailscale)),
            },
            Transport::Stdio(stdio) => McpTransportInfo::Stdio {
                command: stdio.command.clone(),
                args: stdio.args.clone(),
                env: stdio.env.iter().map(|var| var.name.clone()).collect(),
                place: stdio.place,
                secrets: stdio.secrets.iter().map(ToString::to_string).collect(),
                hosted: None,
                computer: stdio.computer.as_ref().map(|computer| McpComputer {
                    id: computer.id.to_string(),
                    name: computer.name.clone(),
                }),
            },
            // Released apps know it as a command on the server.
            Transport::Hosted(hosted) => McpTransportInfo::Stdio {
                command: "uv".to_owned(),
                args: vec![
                    "run".to_owned(),
                    "--script".to_owned(),
                    hosted.user.entry(ROOT.as_ref()).display().to_string(),
                ],
                env: hosted.secrets.iter().map(ToString::to_string).collect(),
                place: McpPlace::Server,
                secrets: Vec::new(),
                hosted: Some(McpHosted {
                    folder: hosted.user.home(ROOT.as_ref()).display().to_string(),
                    user: hosted.user.to_string(),
                }),
                computer: None,
            },
        }
    }
}

impl Auth {
    fn info(&self) -> McpAuthInfo {
        match self {
            Auth::None => McpAuthInfo::None,
            Auth::SignIn => McpAuthInfo::OAuth,
            Auth::Bearer(_) => McpAuthInfo::Bearer,
            Auth::Headers(headers) => McpAuthInfo::Headers {
                names: headers.iter().map(|h| h.name.to_string()).collect(),
            },
            Auth::Basic { user, .. } => McpAuthInfo::Basic { user: user.clone() },
        }
    }

    /// The headers every request carries for this method; empty for none
    /// and OAuth, whose tokens the registry adds.
    pub(crate) fn headers(&self) -> Result<HeaderMap, TransportError> {
        let mut map = HeaderMap::new();

        match self {
            Auth::None | Auth::SignIn => {}
            Auth::Bearer(token) => {
                map.insert(
                    AUTHORIZATION,
                    secret_value(
                        &format!("Bearer {}", token.expose_secret()),
                        "Authorization",
                    )?,
                );
            }
            Auth::Headers(headers) => {
                for header in headers {
                    let name = header.name.as_str();
                    map.append(
                        header.name.clone(),
                        secret_value(header.value.expose_secret(), name)?,
                    );
                }
            }
            Auth::Basic { user, password } => {
                let pair = format!("{user}:{}", password.expose_secret());
                let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
                map.insert(
                    AUTHORIZATION,
                    secret_value(&format!("Basic {encoded}"), "Authorization")?,
                );
            }
        }

        Ok(map)
    }
}

/// A header value marked sensitive, so it never shows in a debug print.
fn secret_value(value: &str, name: &str) -> Result<HeaderValue, TransportError> {
    let mut value =
        HeaderValue::from_str(value).map_err(|_| TransportError::HeaderValue(name.to_owned()))?;
    value.set_sensitive(true);
    Ok(value)
}

impl TryFrom<McpAuth> for Auth {
    type Error = TransportError;

    fn try_from(auth: McpAuth) -> Result<Self, Self::Error> {
        Ok(match auth {
            McpAuth::None => Auth::None,
            McpAuth::OAuth => Auth::SignIn,
            McpAuth::Bearer { token } => {
                let token = secret(&token)?.ok_or(TransportError::NoToken)?;
                Auth::Bearer(token)
            }
            McpAuth::Headers { headers } => {
                let headers = headers
                    .into_iter()
                    .filter(|pair| !pair.name.trim().is_empty())
                    .map(Header::try_from)
                    .collect::<Result<Vec<_>, _>>()?;

                if headers.is_empty() {
                    return Err(TransportError::NoHeaders);
                }

                Auth::Headers(headers)
            }
            McpAuth::Basic { user, password } => {
                let user = user.trim().to_owned();

                if user.is_empty() {
                    return Err(TransportError::NoUser);
                }

                if user.contains(':') {
                    return Err(TransportError::UserColon);
                }

                let password = secret(&password)?.unwrap_or_else(|| SecretString::from(""));
                Auth::Basic { user, password }
            }
        })
    }
}

impl TryFrom<McpSecretPair> for Header {
    type Error = TransportError;

    fn try_from(pair: McpSecretPair) -> Result<Self, Self::Error> {
        let given = pair.name.trim();
        let name = HeaderName::from_bytes(given.as_bytes())
            .map_err(|_| TransportError::HeaderName(given.to_owned()))?;
        let value = secret(&pair.value)?.ok_or(TransportError::NoHeaders)?;
        secret_value(value.expose_secret(), given)?;
        Ok(Header { name, value })
    }
}

impl TryFrom<McpSecretPair> for EnvVar {
    type Error = TransportError;

    fn try_from(pair: McpSecretPair) -> Result<Self, Self::Error> {
        let name = pair.name.trim();
        let valid = name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');

        if !valid {
            return Err(TransportError::EnvName(name.to_owned()));
        }

        if pair.value.expose().len() > MAX_SECRET {
            return Err(TransportError::TooLong);
        }

        Ok(EnvVar {
            name: name.to_owned(),
            value: SecretString::from(pair.value.expose()),
        })
    }
}

/// A trimmed secret, `None` when empty.
fn secret(text: &SecretText) -> Result<Option<SecretString>, TransportError> {
    let text = text.expose().trim();

    if text.len() > MAX_SECRET {
        return Err(TransportError::TooLong);
    }

    Ok((!text.is_empty()).then(|| SecretString::from(text)))
}

impl Stdio {
    fn new(
        command: String,
        args: Vec<String>,
        env: Vec<McpSecretPair>,
        place: McpPlace,
    ) -> Result<Self, TransportError> {
        let command = command.trim().to_owned();

        if command.is_empty() {
            return Err(TransportError::NoCommand);
        }

        if place == McpPlace::Unknown {
            return Err(TransportError::NoPlace);
        }

        let env = env
            .into_iter()
            .filter(|pair| !pair.name.trim().is_empty())
            .map(EnvVar::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        let stdio = Stdio {
            command,
            args,
            env,
            secrets: Vec::new(),
            place,
            computer: None,
        };

        if stdio.command_line().len() > MAX_COMMAND {
            return Err(TransportError::CommandTooLong);
        }

        Ok(stdio)
    }

    fn with_secrets(mut self, names: Vec<String>) -> Result<Self, TransportError> {
        if names.len() > MAX_SECRETS {
            return Err(TransportError::TooManySecrets);
        }

        for name in names {
            let secret: SecretName = name.parse()?;

            if self.env.iter().any(|var| var.name == secret.as_ref()) {
                return Err(TransportError::SecretAndEnv(name));
            }

            if !self.secrets.contains(&secret) {
                self.secrets.push(secret);
            }
        }

        Ok(self)
    }

    /// The command and its arguments as one line, quoting what needs it.
    pub(crate) fn command_line(&self) -> String {
        std::iter::once(&self.command)
            .chain(&self.args)
            .map(|word| quote(word))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// `word` as a shell reads it back: bare when plain, else in single quotes.
fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@%+=,~".contains(c));

    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The `transport` column's JSON. Secrets are plain here, as `token` is.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Stored {
    Http {
        auth: StoredAuth,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proxy: Option<String>,
    },
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        secrets: Vec<String>,
        place: McpPlace,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        computer: Option<Computer>,
    },
    Hosted {
        user: String,
        /// Names of saved secrets, never their values.
        secrets: Vec<String>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum StoredAuth {
    None,
    #[serde(rename = "oauth")]
    OAuth,
    Bearer {
        token: String,
    },
    Headers {
        headers: Vec<(String, String)>,
    },
    Basic {
        user: String,
        password: String,
    },
}

impl From<&Transport> for Stored {
    fn from(transport: &Transport) -> Self {
        let pairs = |pairs: Vec<(String, &SecretString)>| {
            pairs
                .into_iter()
                .map(|(name, value)| (name, value.expose_secret().to_owned()))
                .collect()
        };

        match transport {
            Transport::Http { auth, proxy } => Stored::Http {
                proxy: proxy.as_ref().map(SavedProxy::to_stored),
                auth: match auth {
                    Auth::None => StoredAuth::None,
                    Auth::SignIn => StoredAuth::OAuth,
                    Auth::Bearer(token) => StoredAuth::Bearer {
                        token: token.expose_secret().to_owned(),
                    },
                    Auth::Headers(headers) => StoredAuth::Headers {
                        headers: pairs(
                            headers
                                .iter()
                                .map(|h| (h.name.to_string(), &h.value))
                                .collect(),
                        ),
                    },
                    Auth::Basic { user, password } => StoredAuth::Basic {
                        user: user.clone(),
                        password: password.expose_secret().to_owned(),
                    },
                },
            },
            Transport::Stdio(stdio) => Stored::Stdio {
                command: stdio.command.clone(),
                args: stdio.args.clone(),
                env: pairs(
                    stdio
                        .env
                        .iter()
                        .map(|var| (var.name.clone(), &var.value))
                        .collect(),
                ),
                secrets: stdio.secrets.iter().map(ToString::to_string).collect(),
                place: stdio.place,
                computer: stdio.computer.clone(),
            },
            Transport::Hosted(hosted) => Stored::Hosted {
                user: hosted.user.to_string(),
                secrets: hosted.secrets.iter().map(ToString::to_string).collect(),
            },
        }
    }
}

impl TryFrom<Stored> for Transport {
    type Error = anyhow::Error;

    fn try_from(stored: Stored) -> Result<Self, Self::Error> {
        Ok(match stored {
            Stored::Hosted { user, secrets } => Transport::Hosted(Hosted {
                user: user.parse()?,
                secrets: secrets
                    .iter()
                    .map(|name| name.parse())
                    .collect::<Result<_, _>>()?,
            }),
            Stored::Http { auth, proxy } => Transport::Http {
                proxy: proxy.map(SavedProxy::from),
                auth: match auth {
                    StoredAuth::None => Auth::None,
                    StoredAuth::OAuth => Auth::SignIn,
                    StoredAuth::Bearer { token } => Auth::Bearer(token.into()),
                    StoredAuth::Headers { headers } => Auth::Headers(
                        headers
                            .into_iter()
                            .filter_map(|(name, value)| {
                                Some(Header {
                                    name: HeaderName::from_bytes(name.as_bytes()).ok()?,
                                    value: value.into(),
                                })
                            })
                            .collect(),
                    ),
                    StoredAuth::Basic { user, password } => Auth::Basic {
                        user,
                        password: password.into(),
                    },
                },
            },
            Stored::Stdio {
                command,
                args,
                env,
                secrets,
                place,
                computer,
            } => Transport::Stdio(Stdio {
                command,
                args,
                secrets: secrets
                    .iter()
                    .filter_map(|name| name.parse().ok())
                    .collect(),
                env: env
                    .into_iter()
                    .map(|(name, value)| EnvVar {
                        name,
                        value: value.into(),
                    })
                    .collect(),
                place,
                computer,
            }),
        })
    }
}
