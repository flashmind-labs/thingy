//! The user's secrets in a turn (see `crate::vault`): `run_command` on the
//! server takes `secrets` by name and runs with their placeholders and the
//! secrets proxy. The first use of a secret in a chat shows the user a card;
//! once allowed, the chat uses it without asking again.
//!
//! Every tool result of a turn hides the secrets' values, should one ever
//! come back, as `[SECRET:NAME]` ([`Vault::marks`]).

use crate::{
    account::user::User,
    app::App,
    apps::permissions::ApprovalPayload,
    protocol::{Approval, ApprovalField},
    store::{ChatAllow, OpenedSecret},
    vault::{Lease, proxy::Grant},
};
use flashmind::types::tool::ToolResult;
use secrecy::SecretString;
use std::{collections::HashSet, sync::Arc};
use uuid::Uuid;

/// The app a chat's allowed secrets are kept under in `chat_allows`.
pub(crate) const ALLOW_APP: &str = "secrets";
/// The card's app.
pub(crate) const CARD_APP: &str = "Secrets";

/// The user's secrets that open, for a turn.
#[derive(Default)]
pub(crate) struct Vault {
    secrets: Vec<OpenedSecret>,
}

impl Vault {
    /// The user's secrets; none when they cannot be read.
    pub(crate) async fn load(app: &App, user: &User) -> Self {
        match user.open_secrets(&app.credential_key).await {
            Ok(secrets) => Self { secrets },
            Err(error) => {
                log::warn!("secrets: unable to open the user's: {error:#}");
                Self::default()
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    /// Each value and the mark that hides it, such as `[SECRET:GITHUB_TOKEN]`.
    pub(crate) fn marks(&self) -> Vec<(String, &SecretString)> {
        self.secrets
            .iter()
            .map(|secret| (format!("[SECRET:{}]", secret.name), &secret.value))
            .collect()
    }

    /// The names and hosts, for the model: never the values.
    pub(crate) fn describe(&self) -> String {
        self.secrets
            .iter()
            .map(|secret| format!("{} ({})", secret.name, hosts(secret)))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn find(&self, name: &str) -> Option<&OpenedSecret> {
        self.secrets
            .iter()
            .find(|secret| secret.name.as_ref() == name)
    }
}

fn hosts(secret: &OpenedSecret) -> String {
    secret
        .hosts
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// What `run_command` needs to run with secrets in a chat.
pub(crate) struct CommandSecrets {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
    pub(crate) vault: Arc<Vault>,
    /// The names the user allowed in this chat.
    allowed: std::sync::Mutex<HashSet<String>>,
}

impl CommandSecrets {
    /// The turn's secrets, with those the user allowed in `chat` before.
    pub(crate) async fn new(app: Arc<App>, user: Arc<User>, chat: Uuid, vault: Arc<Vault>) -> Self {
        let allowed = match user.chat_allows(chat).await {
            Ok(allows) => allows
                .into_iter()
                .filter(|allow| allow.app == ALLOW_APP)
                .map(|allow| allow.tool)
                .collect(),
            Err(error) => {
                log::warn!("secrets: unable to load the chat's allows: {error:#}");
                HashSet::new()
            }
        };

        Self {
            app,
            user,
            chat,
            vault,
            allowed: std::sync::Mutex::new(allowed),
        }
    }

    pub(crate) fn describe(&self) -> String {
        self.vault.describe()
    }

    /// A lease of `names` for call `id` running `command`, or the result to
    /// give instead: a card when one is not allowed in the chat yet and the
    /// call is not the one the user just allowed, or why it cannot run.
    pub(crate) async fn lease(
        &self,
        names: &[String],
        command: &str,
        id: &str,
        approved: Option<&str>,
    ) -> Result<Lease, Box<ToolResult>> {
        let mut picked = Vec::new();

        for name in names {
            match self.vault.find(name) {
                Some(secret) => picked.push(secret),
                None => {
                    return Err(Box::new(ToolResult::failure(
                        id,
                        format!(
                            "There is no secret named {name}. The user's secrets: {}. Only \
                             the user can add one, in Thingy's Settings > Secrets.",
                            self.describe()
                        ),
                    )));
                }
            }
        }

        let asking: Vec<&OpenedSecret> = {
            let allowed = crate::lock(&self.allowed);
            picked
                .iter()
                .copied()
                .filter(|secret| !allowed.contains(secret.name.as_ref()))
                .collect()
        };

        if !asking.is_empty() {
            if approved != Some(id) {
                return Err(Box::new(ToolResult::interrupt(
                    id,
                    Arc::new(ApprovalPayload {
                        approval: card(&asking, command),
                    }),
                )));
            }

            self.allow(&asking).await;
        }

        let Some(proxy) = self.app.vault_proxy().await else {
            return Err(Box::new(ToolResult::failure(
                id,
                "Secrets are not available: Thingy's secrets proxy is not running on this \
                 server. Tell the user.",
            )));
        };

        Ok(proxy.lease(
            picked
                .into_iter()
                .map(|secret| Grant {
                    name: secret.name.clone(),
                    value: secret.value.clone(),
                    hosts: secret.hosts.clone(),
                })
                .collect(),
        ))
    }

    /// Keeps `secrets` allowed for the rest of the chat.
    async fn allow(&self, secrets: &[&OpenedSecret]) {
        for secret in secrets {
            let allow = ChatAllow {
                app: ALLOW_APP.to_owned(),
                tool: secret.name.to_string(),
            };

            if let Err(error) = self.user.allow_in_chat(self.chat, &allow).await {
                log::warn!("secrets: unable to keep an allow for the chat: {error:#}");
            }

            crate::lock(&self.allowed).insert(secret.name.to_string());
        }
    }
}

/// The card asking to use `secrets` for `command`: "use GITHUB_TOKEN for
/// api.github.com".
pub(crate) fn card(secrets: &[&OpenedSecret], command: &str) -> Approval {
    let field = |label: &str, value: String| ApprovalField {
        label: label.to_owned(),
        value,
        item: None,
        email: None,
    };
    let action = secrets
        .iter()
        .map(|secret| format!("{} for {}", secret.name, hosts(secret)))
        .collect::<Vec<_>>()
        .join("; ");

    Approval {
        app: CARD_APP.to_owned(),
        action: format!("use {action}"),
        fields: vec![field("Runs", command.to_owned())],
    }
}

#[cfg(test)]
#[path = "../tests/tools_command_secrets.rs"]
mod tests;
