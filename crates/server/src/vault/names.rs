//! A secret's name, the hosts it may go to and the placeholder a command
//! gets instead of its value.

use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use thiserror::Error;

/// The longest name taken.
const MAX_NAME: usize = 64;
/// The prefix of every placeholder.
const PLACEHOLDER_PREFIX: &str = "thingy-secret-";
/// Names a command's environment already sets, or that would change how it
/// runs or reaches the proxy.
const RESERVED: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "TERM",
    "SHELL",
    "PWD",
    "NO_COLOR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "NODE_EXTRA_CA_CERTS",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "GIT_SSL_CAINFO",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
];

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum NameError {
    #[error(
        "A secret's name is capital letters, digits and _, starting with a letter or _, such as GITHUB_TOKEN."
    )]
    Name,
    #[error("{0} is set by Thingy for every command; pick another name.")]
    Reserved(String),
    #[error("{0:?} is not a host name: give one such as api.github.com or *.github.com.")]
    Host(String),
}

/// A secret's name, which is also its environment variable, such as
/// `GITHUB_TOKEN`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SecretName(String);

impl TryFrom<String> for SecretName {
    type Error = NameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        name.parse()
    }
}

impl From<SecretName> for String {
    fn from(name: SecretName) -> Self {
        name.0
    }
}

impl FromStr for SecretName {
    type Err = NameError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        let name = name.trim();
        let mut chars = name.chars();
        let first = chars
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_');
        let rest = chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');

        if !first || !rest || name.len() > MAX_NAME {
            return Err(NameError::Name);
        }

        if RESERVED.contains(&name) || name.starts_with("THINGY_") {
            return Err(NameError::Reserved(name.to_owned()));
        }

        Ok(Self(name.to_owned()))
    }
}

impl AsRef<str> for SecretName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SecretName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A host a secret may go to: a name such as `api.github.com`, or
/// `*.github.com` for every name under `github.com` (not `github.com`
/// itself). Lowercase, without a port; never an IP address.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HostPattern(String);

impl HostPattern {
    /// Whether `host` (a name as a request gives it, any case, with or
    /// without a trailing dot) is this host or under this pattern.
    pub fn matches(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();

        match self.0.strip_prefix("*.") {
            Some(parent) => host
                .strip_suffix(parent)
                .and_then(|sub| sub.strip_suffix('.'))
                .is_some_and(|sub| !sub.is_empty()),
            None => host == self.0,
        }
    }
}

impl FromStr for HostPattern {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let host = text.trim().trim_end_matches('.').to_ascii_lowercase();
        let bad = || NameError::Host(text.trim().to_owned());
        let name = host.strip_prefix("*.").unwrap_or(&host);
        let labels: Vec<&str> = name.split('.').collect();
        let label_ok = |label: &&str| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };

        // Two labels at least, so a wildcard never covers a whole suffix such as *.com.
        if labels.len() < 2 || !labels.iter().all(label_ok) || name.len() > 253 {
            return Err(bad());
        }

        // A name whose last label is all digits reads as an IP address.
        if labels
            .last()
            .is_some_and(|tld| tld.chars().all(|c| c.is_ascii_digit()))
        {
            return Err(bad());
        }

        Ok(Self(host))
    }
}

impl AsRef<str> for HostPattern {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HostPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a command gets instead of a secret's value: the name and random
/// characters, such as `thingy-secret-GITHUB_TOKEN-x8...`. It is a value
/// only the proxy knows, for as long as the command runs.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Placeholder(String);

impl Placeholder {
    pub fn new(name: &SecretName) -> Self {
        let random = uuid::Uuid::new_v4().simple();
        Self(format!("{PLACEHOLDER_PREFIX}{name}-{random}"))
    }

    /// Whether `text` holds anything shaped like a placeholder.
    pub fn any_in(text: &[u8]) -> bool {
        memchr::memmem::find(text, PLACEHOLDER_PREFIX.as_bytes()).is_some()
    }
}

impl AsRef<str> for Placeholder {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Placeholder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Placeholder(..)")
    }
}

#[cfg(test)]
#[path = "../tests/vault_names.rs"]
mod tests;
