//! Commands that keep running with their input open, and secrets the user
//! types into one without the assistant reading them.
//!
//! The assistant starts a command session on the server or on the Mac and
//! names it by a `CommandSession` such as `mac-3`. When the command asks for
//! a password it shows a `SecretAsk` card (`DeviceQuery::Secret`); the app
//! answers with `AnswerSecret`. A secret for a server session goes in that
//! request and the server writes it to the session's input; one for a Mac
//! session never leaves the Mac, and the app only says it was sent.

use crate::SecretText;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// Where a command session runs.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    strum::Display,
    strum::EnumString,
    strum::AsRefStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum SessionHost {
    /// The user's Mac, through its desktop link.
    Mac,
    /// Thingy's own server.
    Server,
}

/// A command session, as the assistant and the apps name it: its host and
/// its number there, such as `server-4`. Sent as that text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CommandSession {
    pub host: SessionHost,
    pub number: u32,
}

impl fmt::Display for CommandSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.host, self.number)
    }
}

impl FromStr for CommandSession {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let unknown = || format!("{text} is not a command session, such as server-1 or mac-1");
        let (host, number) = text.trim().rsplit_once('-').ok_or_else(unknown)?;

        Ok(Self {
            host: host.parse().map_err(|_| unknown())?,
            number: number.parse().map_err(|_| unknown())?,
        })
    }
}

impl TryFrom<String> for CommandSession {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<CommandSession> for String {
    fn from(session: CommandSession) -> Self {
        session.to_string()
    }
}

ffi_structs! {
    /// The card asking the user for a secret: what the assistant says it is
    /// for, and exactly which command gets it, so the user can refuse one
    /// that would print it.
    pub struct SecretAsk {
        /// The assistant's words, such as "Your Telegram 2FA password".
        pub prompt: String,
        pub session: CommandSession,
        /// The session's full command line.
        pub command: String,
        /// The folder it runs in, empty when it was not given.
        pub cwd: String,
    }
}

ffi_enum! {
    /// The user's answer to a `SecretAsk`. `Typed` carries a secret for a
    /// server session, which the server writes to its input and forgets;
    /// `Sent` says the Mac wrote one of `chars` characters to a Mac session.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum SecretAnswer {
        0 Typed { secret: SecretText }
        1 Sent { chars: u32 }
        2 Cancelled {}
    }
}
