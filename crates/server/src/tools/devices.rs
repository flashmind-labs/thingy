//! The devices a turn's command and file tools work on, by the `device`
//! argument: left out, it is the machine Thingy's server runs on (its
//! container in remote mode; in local mode that machine is the Mac, which the
//! server reaches through the desktop link). A linked Mac goes by its name as
//! the user sees it, or by `mac`.
//!
//! Each device keeps the rules it had as its own tools: the Mac's "Run
//! commands and use files" switch, a Mac kept to reading, and a turn on
//! untrusted text, which reads but never runs or saves anything.

pub(super) mod alarm;
pub(super) mod contacts;
pub(crate) mod mac;
pub(super) mod notify_user;
pub(super) mod open_app;

use iroh::endpoint::Connection;
use std::{fmt::Write, path::PathBuf};

/// The short name of the only linked Mac.
pub(crate) const MAC_ALIAS: &str = "mac";
/// Names that mean the default device, as when `device` is left out.
const LOCAL_NAMES: &[&str] = &["local", "server", "this server", "here"];

/// Why a Mac that reads does not act.
pub(crate) const READ_ONLY: &str = "the user keeps Thingy to reading there, so it does not run \
     commands or save files on it. Tell them in one line; they can change it in Settings, Apps, \
     Mac";
/// Why a turn on untrusted text does not act.
const UNTRUSTED: &str = "this turn started from incoming text, not from the user, so it never \
     runs commands or saves files";

/// What a tool needs of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Need {
    /// Read a file.
    Read,
    /// Run a command or save a file.
    Act,
}

const CLOSED: &str = "The user's account cannot use files or commands on the server, and no Mac of \
     theirs is linked now. Files they attach to the chat work.";

/// What the turn may do on the server's own machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServerAccess {
    /// It runs commands and keeps files in its workspace: only inside its container.
    Runs,
    /// It reads its own disk, and runs no commands.
    Off,
    /// A member's turn: the disk holds everyone's data and the server's keys, so it neither
    /// reads nor acts there.
    Closed,
    /// The turn started from incoming text: it reads, and acts on nothing.
    Untrusted,
}

/// What the turn may do on the user's linked Mac. `C` is the link, a
/// connection outside tests.
#[derive(Debug, Clone)]
pub(crate) enum MacAccess<C = Connection> {
    /// No Mac is linked now, or the turn cannot reach one (a routine's turn).
    NotConnected,
    /// The user does not let Thingy run commands or use files there.
    FilesOff,
    /// It reads files, and never acts, for this reason.
    Reads { link: C, acting: &'static str },
    /// The turn started from incoming text.
    Untrusted,
    /// It runs commands and uses files.
    Full(C),
}

/// The devices of one turn.
#[derive(Debug, Clone)]
pub(crate) struct Devices<C = Connection> {
    pub(crate) server: ServerAccess,
    /// Where the server keeps files a call names without a full path.
    pub(crate) workspace: PathBuf,
    /// The Mac's name as the user sees it, when one is linked and named.
    pub(crate) mac_name: Option<String>,
    pub(crate) mac: MacAccess<C>,
}

/// The device a call works on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target<'a, C = Connection> {
    Server,
    Mac(&'a C),
}

impl<C> Devices<C> {
    /// The device `device` names, for a call that needs `need`, or why it
    /// cannot be used, naming it.
    pub(crate) fn resolve(
        &self,
        device: Option<&str>,
        need: Need,
    ) -> Result<Target<'_, C>, String> {
        let asked = device.map(str::trim).filter(|name| !name.is_empty());

        match asked {
            None => self.local(need),
            Some(name) if LOCAL_NAMES.iter().any(|local| same(local, name)) => self.local(need),
            Some(name) if self.names_mac(name) => self.mac(need),
            Some(name) => Err(format!(
                "No device named \"{name}\" is linked now. {}",
                self.summary()
            )),
        }
    }

    /// The machine the server runs on: the server in its container, else the
    /// Mac it shares, else its own disk for a read.
    fn local(&self, need: Need) -> Result<Target<'_, C>, String> {
        if self.mac_is_local() {
            return self.mac(need);
        }

        match (self.server, need) {
            (ServerAccess::Closed, _) => Err(CLOSED.to_owned()),
            (ServerAccess::Runs, _) | (_, Need::Read) => Ok(Target::Server),
            (ServerAccess::Untrusted, Need::Act) => Err(format!("Not done: {UNTRUSTED}.")),
            (ServerAccess::Off, Need::Act) => Err(
                "Thingy's server here runs no commands and keeps no files, and no Mac is linked \
                 now."
                    .to_owned(),
            ),
        }
    }

    /// Whether the default device is the Mac: in local mode, where the server
    /// runs outside a container, on the Mac that links to it, and for a member, who has no
    /// other device.
    fn mac_is_local(&self) -> bool {
        matches!(self.server, ServerAccess::Off | ServerAccess::Closed)
            && !matches!(self.mac, MacAccess::NotConnected)
    }

    fn mac(&self, need: Need) -> Result<Target<'_, C>, String> {
        let name = self.mac_label();

        match (&self.mac, need) {
            (MacAccess::Full(link), _) | (MacAccess::Reads { link, .. }, Need::Read) => {
                Ok(Target::Mac(link))
            }
            (MacAccess::Reads { acting, .. }, Need::Act) => {
                Err(format!("Not done on {name}: {acting}."))
            }
            (MacAccess::NotConnected, _) => Err(format!(
                "{name} is not connected now: Thingy on it is closed or not linked, or this turn \
                 cannot reach it. If you have the wait_for_user tool, call it with what is left and \
                 ask the user for nothing; else tell them to open Thingy there and ask again."
            )),
            (MacAccess::FilesOff, _) => Err(format!(
                "The user does not let Thingy run commands or use files on {name}. Tell them in \
                 one line that it needs Run commands and use files, in Thingy's Settings."
            )),
            (MacAccess::Untrusted, _) => Err(format!(
                "Not done on {name}: this turn started from incoming text, not from the user, so \
                 it never uses the Mac."
            )),
        }
    }

    /// Whether `name` is the Mac's: `mac`, its name, or the same with "my".
    fn names_mac(&self, name: &str) -> bool {
        let name = name.strip_prefix("my ").unwrap_or(name);

        same(name, MAC_ALIAS)
            || same(name, "the mac")
            || self.mac_name.as_deref().is_some_and(|mac| same(mac, name))
    }

    /// The Mac as the model and the user read it.
    pub(crate) fn mac_label(&self) -> String {
        match &self.mac_name {
            Some(name) => name.clone(),
            None => "the Mac".to_owned(),
        }
    }

    /// The devices now, for a tool's description and a refusal.
    pub(crate) fn summary(&self) -> String {
        let mac = match &self.mac {
            MacAccess::NotConnected => None,
            MacAccess::Full(_) => Some(String::new()),
            MacAccess::Reads { .. } => Some(", reads files only".to_owned()),
            MacAccess::FilesOff => Some(", commands and files are off".to_owned()),
            MacAccess::Untrusted => Some(", not in this turn".to_owned()),
        };
        let mac = mac.map(|state| {
            format!(
                "\"{}\" (the user's Mac, also \"{MAC_ALIAS}\"{state})",
                self.mac_label()
            )
        });

        match (mac, self.mac_is_local()) {
            (Some(mac), true) if self.server == ServerAccess::Closed => {
                format!("Devices now: {mac}, the default.")
            }
            (None, _) if self.server == ServerAccess::Closed => {
                "Devices now: none, as no Mac is linked.".to_owned()
            }
            (Some(mac), true) => format!("Devices now: {mac}, the default, where the server runs."),
            (Some(mac), false) => format!(
                "Devices now: the server, the default when device is left out (Linux, in a \
                 container); {mac}."
            ),
            (None, _) => "Devices now: the server, the default (Linux, in a container); no Mac \
                 is linked."
                .to_owned(),
        }
    }

    /// The devices now and how a tool works on each, for its description: `server` and `mac`
    /// appear only when that device is there, and naming the Mac only when it is not the
    /// default. `verb` is what the tool does there, such as "run".
    pub(crate) fn describe(&self, verb: &str, server: &str, mac: &str) -> String {
        let mut text = self.summary();
        let mac_linked = !matches!(self.mac, MacAccess::NotConnected);

        if mac_linked && !self.mac_is_local() {
            let _ = write!(
                text,
                " Leave device out for the default; name the Mac to {verb} there."
            );
        }

        if !matches!(self.server, ServerAccess::Off | ServerAccess::Closed) {
            let _ = write!(text, " {server}");
        }

        if mac_linked {
            let _ = write!(text, " {mac}");
        }

        text
    }

    /// Where the call ran, for its running line.
    pub(crate) fn place(&self, device: Option<&str>) -> String {
        match self.resolve(device, Need::Read) {
            Ok(Target::Server) => "on the server".to_owned(),
            Ok(Target::Mac(_)) => format!("on {}", self.mac_label()),
            Err(_) => match device {
                Some(device) => format!("on {}", device.trim()),
                None => "on the server".to_owned(),
            },
        }
    }
}

/// Whether two device names are the same, whatever their case and quotes.
fn same(a: &str, b: &str) -> bool {
    let plain = |name: &str| {
        name.trim()
            .replace(['\u{2019}', '\u{2018}'], "'")
            .to_lowercase()
    };
    plain(a) == plain(b)
}
