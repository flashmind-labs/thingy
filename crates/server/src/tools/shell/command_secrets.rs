//! The user's secrets in a turn (see `crate::vault`): `run_command` takes
//! `secrets` by name and runs with their placeholders and the secrets proxy,
//! which a command on the Mac reaches through the desktop link. The first
//! use of a secret shows the user a card: Allow runs that command only, This
//! chat keeps it allowed in the chat, and Always keeps it allowed on its
//! hosts for good, in every chat, routine and agent. A routine shows no card, so it uses only what
//! the user allowed before; an agent waits for the answer on its card.
//!
//! Every tool result of a turn hides the secrets' values, should one ever
//! come back, as `[SECRET:NAME]` ([`Vault::marks`]).

use crate::{
    account::user::User,
    app::App,
    apps::permissions::{ApprovalPayload, Approved, Asker, CardAnswer, DENIED, SKIPPED},
    protocol::{Approval, ApprovalDecision, ApprovalField},
    store::{ChatAllow, OpenedSecret},
    vault::{Lease, proxy::Grant},
};
use flashmind::{core::CancellationToken, types::tool::ToolResult};
use secrecy::SecretString;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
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

/// How long the user's yes on a secret's card lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AllowFor {
    /// Allow: the command asked about only.
    Once,
    /// This chat: the rest of the chat.
    Chat,
    /// Always: for good, on the secret's hosts.
    Always,
}

impl AllowFor {
    /// What a yes with `decision` keeps; `for_session` is the This chat button.
    pub(crate) fn of(decision: ApprovalDecision, for_session: bool) -> Self {
        match decision {
            ApprovalDecision::Always {} => Self::Always,
            _ if for_session => Self::Chat,
            _ => Self::Once,
        }
    }
}

/// How a call may ask the user for a secret.
pub(crate) struct Asking<'a> {
    /// The call the user just allowed, after a card.
    pub(crate) approved: &'a Approved,
    /// Whether a card may show at all; without, as in a routine, the secret is refused.
    pub(crate) asks: bool,
    /// Waits for the card's answer in place of stopping the turn, for an agent's call.
    pub(crate) asker: Option<&'a dyn Asker>,
    pub(crate) cancel: &'a CancellationToken,
}

/// What the user allowed before the turn, and allows during it.
#[derive(Default)]
struct Allowed {
    /// Names allowed in this chat.
    chat: HashSet<String>,
    /// The hosts each name is allowed on for good.
    always: HashMap<String, HashSet<String>>,
}

impl Allowed {
    /// Allowed in the chat, or for good on each of its hosts.
    fn covers(&self, secret: &OpenedSecret) -> bool {
        let name = secret.name.as_ref();

        self.chat.contains(name)
            || self.always.get(name).is_some_and(|hosts| {
                secret
                    .hosts
                    .iter()
                    .all(|host| hosts.contains(&host.to_string()))
            })
    }
}

/// What `run_command` needs to run with secrets in a chat.
pub(crate) struct CommandSecrets {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
    pub(crate) vault: Arc<Vault>,
    /// How long the yes on the card this turn resumes from lasts.
    answer: AllowFor,
    allowed: std::sync::Mutex<Allowed>,
}

impl CommandSecrets {
    /// The turn's secrets, with those the user allowed in `chat` or for
    /// good before. `answer` is the card's yes the turn resumes from, if any.
    pub(crate) async fn new(
        app: Arc<App>,
        user: Arc<User>,
        chat: Uuid,
        vault: Arc<Vault>,
        answer: AllowFor,
    ) -> Self {
        let mut allowed = Allowed::default();

        match user.chat_allows(chat).await {
            Ok(allows) => {
                allowed.chat = allows
                    .into_iter()
                    .filter(|allow| allow.app == ALLOW_APP)
                    .map(|allow| allow.tool)
                    .collect();
            }
            Err(error) => log::warn!("secrets: unable to load the chat's allows: {error:#}"),
        }

        match user.secret_allows().await {
            Ok(allows) => {
                for allow in allows {
                    allowed
                        .always
                        .entry(allow.name)
                        .or_default()
                        .insert(allow.host);
                }
            }
            Err(error) => log::warn!("secrets: unable to load the saved allows: {error:#}"),
        }

        Self {
            app,
            user,
            chat,
            vault,
            answer,
            allowed: std::sync::Mutex::new(allowed),
        }
    }

    pub(crate) fn describe(&self) -> String {
        self.vault.describe()
    }

    /// A lease of `names` for call `id` running `command`, or the result to
    /// give instead: a card when one is not allowed yet and the call is not
    /// the one the user just allowed, or why it cannot run.
    pub(crate) async fn lease(
        &self,
        names: &[String],
        command: &str,
        id: &str,
        asking: Asking<'_>,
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

        let unallowed = self.unallowed(&picked);

        if !unallowed.is_empty() {
            if !asking.asks {
                return Err(Box::new(ToolResult::failure(
                    id,
                    format!(
                        "Not allowed here: {}. Only a secret the user allowed with Always works \
                         without the user watching. Run the command in the chat's own turn, \
                         where the user is asked, or tell the user.",
                        uses(&unallowed)
                    ),
                )));
            }

            if let Some(asker) = asking.asker {
                self.ask(asker, &picked, command, id, asking.cancel).await?;
            } else if asking.approved.covers(id) {
                let lasts = asking.approved.lasts(id).unwrap_or(self.answer);
                self.allow(&unallowed, lasts).await;
            } else {
                return Err(Box::new(ToolResult::interrupt(
                    id,
                    Arc::new(ApprovalPayload {
                        approval: card(&unallowed, command),
                    }),
                )));
            }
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

    /// Those of `secrets` the user has not allowed yet.
    fn unallowed<'a>(&self, secrets: &[&'a OpenedSecret]) -> Vec<&'a OpenedSecret> {
        let allowed = crate::lock(&self.allowed);
        secrets
            .iter()
            .copied()
            .filter(|secret| !allowed.covers(secret))
            .collect()
    }

    /// Waits for the user's yes on `secrets` for call `id`, or the result to give instead. An
    /// answer on another card may allow them first, and then none shows.
    async fn ask(
        &self,
        asker: &dyn Asker,
        secrets: &[&OpenedSecret],
        command: &str,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<(), Box<ToolResult>> {
        let not_done = |output: &str| Box::new(ToolResult::success(id, output));
        let Some(_asking) = asker.turn_to_ask(cancel).await else {
            return Err(not_done(DENIED));
        };
        let unallowed = self.unallowed(secrets);

        if unallowed.is_empty() {
            return Ok(());
        }

        match asker.answer(id, card(&unallowed, command), cancel).await {
            CardAnswer::Allowed {
                decision,
                for_session,
            } => {
                self.allow(&unallowed, AllowFor::of(decision, for_session))
                    .await;
                Ok(())
            }
            CardAnswer::Denied => Err(not_done(DENIED)),
            CardAnswer::Skipped => Err(not_done(SKIPPED)),
        }
    }

    /// Keeps `secrets` allowed as the card's answer says: not at all for
    /// Allow, for the chat, or for good on their hosts.
    async fn allow(&self, secrets: &[&OpenedSecret], answer: AllowFor) {
        for secret in secrets {
            let name = secret.name.to_string();

            match answer {
                AllowFor::Once => {}
                AllowFor::Chat => {
                    let allow = ChatAllow {
                        app: ALLOW_APP.to_owned(),
                        tool: name.clone(),
                    };

                    if let Err(error) = self.user.allow_in_chat(self.chat, &allow).await {
                        log::warn!("secrets: unable to keep an allow for the chat: {error:#}");
                    }

                    crate::lock(&self.allowed).chat.insert(name);
                }
                AllowFor::Always => {
                    if let Err(error) = self.user.allow_secret(&name, &secret.hosts).await {
                        log::warn!("secrets: unable to keep an allow for good: {error:#}");
                    }

                    crate::lock(&self.allowed)
                        .always
                        .entry(name)
                        .or_default()
                        .extend(secret.hosts.iter().map(ToString::to_string));
                }
            }
        }
    }
}

/// "GITHUB_TOKEN for api.github.com; NPM_TOKEN for registry.npmjs.org".
fn uses(secrets: &[&OpenedSecret]) -> String {
    secrets
        .iter()
        .map(|secret| format!("{} for {}", secret.name, hosts(secret)))
        .collect::<Vec<_>>()
        .join("; ")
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
    Approval {
        app: CARD_APP.to_owned(),
        action: format!("use {}", uses(secrets)),
        fields: vec![field("Runs", command.to_owned())],
        arguments: String::new(),
    }
}

#[cfg(test)]
#[path = "../../tests/tools_command_secrets.rs"]
mod tests;
