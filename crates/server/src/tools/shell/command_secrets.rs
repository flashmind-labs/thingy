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
    apps::{
        onepassword::OnePasswordItem,
        permissions::{ApprovalPayload, Approved, Asker, Card, CardAnswer, DENIED, SKIPPED},
    },
    protocol::{Approval, ApprovalDecision, ApprovalField},
    store::{ChatAllow, OpenedSecret},
    vault::{HostPattern, Lease, SecretName, proxy::Grant},
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::tool::{Tool, ToolContext, ToolResult},
};
use secrecy::SecretString;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};
use thingy_terminal::Scrubber;
use uuid::Uuid;

/// The app a chat's allowed secrets are kept under in `chat_allows`.
pub(crate) const ALLOW_APP: &str = "secrets";
/// The card's app.
pub(crate) const CARD_APP: &str = "Secrets";

/// One secret entry visible in a turn: either opened locally or lazy from 1Password.
#[derive(Clone, Copy)]
enum Entry<'a> {
    Local(&'a OpenedSecret),
    OnePassword(&'a OnePasswordItem),
}

impl<'a> Entry<'a> {
    fn name(&self) -> &'a SecretName {
        match self {
            Self::Local(s) => &s.name,
            Self::OnePassword(item) => &item.name,
        }
    }

    fn hosts(&self) -> &'a [HostPattern] {
        match self {
            Self::Local(s) => &s.hosts,
            Self::OnePassword(item) => &item.hosts,
        }
    }
}

/// The user's secrets that open, plus metadata for 1Password items (revealed only on lease).
#[derive(Default)]
pub(crate) struct Vault {
    secrets: Vec<OpenedSecret>,
    onepassword: Vec<OnePasswordItem>,
    /// 1Password values revealed during this turn, kept so tool output scrubbing still hides them.
    revealed: std::sync::Mutex<Vec<(String, SecretString)>>,
}

impl Vault {
    /// The user's local secrets and 1Password item metadata (no 1Password values revealed).
    pub(crate) async fn load(app: &App, user: &User) -> Self {
        let secrets = match user.open_secrets(&app.credential_key).await {
            Ok(secrets) => secrets,
            Err(error) => {
                log::warn!("secrets: unable to open the user's: {error:#}");
                Vec::new()
            }
        };
        let local_names: HashSet<&str> = secrets.iter().map(|s| s.name.as_ref()).collect();
        let onepassword = user
            .onepassword_items()
            .await
            .into_iter()
            .filter(|item| !local_names.contains(item.name.as_ref()))
            .collect();

        Self {
            secrets,
            onepassword,
            revealed: std::sync::Mutex::default(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.secrets.is_empty() && self.onepassword.is_empty()
    }

    /// Each value and the mark that hides it, such as `[SECRET:GITHUB_TOKEN]`.
    pub(crate) fn marks(&self) -> Vec<(String, SecretString)> {
        let mut out: Vec<(String, SecretString)> = self
            .secrets
            .iter()
            .map(|secret| (format!("[SECRET:{}]", secret.name), secret.value.clone()))
            .collect();
        out.extend(crate::lock(&self.revealed).iter().cloned());
        out
    }

    fn record_revealed(&self, name: &SecretName, value: &SecretString) {
        let mark = format!("[SECRET:{name}]");
        let mut revealed = crate::lock(&self.revealed);

        if !revealed.iter().any(|(m, _)| m == &mark) {
            revealed.push((mark, value.clone()));
        }
    }

    /// Hides the secrets' values in every string of `args`.
    pub(crate) fn hide_in(&self, args: &mut Value) {
        let scrub = self.scrubber();

        if !scrub.is_empty() {
            hide_in(args, &scrub);
        }
    }

    /// `text` with the secrets' values hidden.
    pub(crate) fn hide(&self, text: &str) -> String {
        self.scrubber().scrub(text).into_owned()
    }

    fn scrubber(&self) -> Scrubber {
        let marks = self.marks();
        Scrubber::named(marks.iter().map(|(mark, value)| (mark.as_str(), value)))
    }

    /// The names and hosts, for the model: never the values.
    pub(crate) fn describe(&self) -> String {
        self.secrets
            .iter()
            .map(|secret| format!("{} ({})", secret.name, hosts_of(&secret.hosts)))
            .chain(
                self.onepassword
                    .iter()
                    .map(|item| format!("{} ({})", item.name, hosts_of(&item.hosts))),
            )
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn find_all(&self, names: &[String]) -> Vec<Entry<'_>> {
        names.iter().filter_map(|name| self.find(name)).collect()
    }

    fn find(&self, name: &str) -> Option<Entry<'_>> {
        if let Some(local) = self
            .secrets
            .iter()
            .find(|secret| secret.name.as_ref() == name)
        {
            return Some(Entry::Local(local));
        }

        self.onepassword
            .iter()
            .find(|item| item.name.as_ref() == name)
            .map(Entry::OnePassword)
    }
}

/// Tells which secrets the user saved, also where no command can run.
pub(crate) struct ListSecretsTool {
    pub(crate) vault: Arc<Vault>,
}

#[async_trait]
impl Tool for ListSecretsTool {
    fn name(&self) -> &str {
        "secret_list"
    }

    fn description(&self) -> &str {
        "List the secrets the user saved, each by name with the hosts it may go to. Values \
         are never shown. Only the user can add one, in Thingy's Settings > Secrets."
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object", "properties": {}, "additionalProperties": false })
    }

    fn concurrent(&self) -> bool {
        true
    }

    fn humanize(&self, _: &Value) -> String {
        "Checking saved secrets".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let listed = match self.vault.is_empty() {
            true => "The user has no saved secrets. Only they can add one, in Thingy's \
                     Settings > Secrets."
                .to_owned(),
            false => self.vault.describe(),
        };

        Ok(ToolResult::success(ctx.tool_call_id, listed))
    }
}

fn hide_in(value: &mut Value, scrub: &Scrubber) {
    match value {
        Value::String(text) => {
            if let Cow::Owned(hidden) = scrub.scrub(text) {
                *text = hidden;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| hide_in(item, scrub)),
        Value::Object(fields) => fields.values_mut().for_each(|field| hide_in(field, scrub)),
        _ => {}
    }
}

fn hosts_of(hosts: &[HostPattern]) -> String {
    hosts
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
    /// The calls the user just allowed, after a card.
    pub(crate) approved: &'a Approved,
    /// The call's arguments, which a yes is for.
    pub(crate) args: &'a Value,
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
    fn covers(&self, secret: &Entry<'_>) -> bool {
        let name = secret.name().as_ref();

        self.chat.contains(name)
            || self.always.get(name).is_some_and(|hosts| {
                secret
                    .hosts()
                    .iter()
                    .all(|host| hosts.contains(&host.to_string()))
            })
    }

    /// Covers `secrets` from now on for as long as the card's answer says.
    fn add(&mut self, secrets: &[Entry<'_>], answer: AllowFor) {
        for secret in secrets {
            let name = secret.name().to_string();

            match answer {
                AllowFor::Once => {}
                AllowFor::Chat => {
                    self.chat.insert(name);
                }
                AllowFor::Always => self
                    .always
                    .entry(name)
                    .or_default()
                    .extend(secret.hosts().iter().map(ToString::to_string)),
            }
        }
    }
}

/// What `run_command` needs to run with secrets in a chat.
pub(crate) struct CommandSecrets {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
    pub(crate) vault: Arc<Vault>,
    /// Shared with a card that waits.
    allowed: Arc<std::sync::Mutex<Allowed>>,
}

impl CommandSecrets {
    /// The turn's secrets, with those the user allowed in `chat` or for
    /// good before.
    pub(crate) async fn new(app: Arc<App>, user: Arc<User>, chat: Uuid, vault: Arc<Vault>) -> Self {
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
            allowed: Arc::new(std::sync::Mutex::new(allowed)),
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

        let unallowed = unallowed(&self.allowed, &picked);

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

            // First, as a yes to the whole command is one to its secrets too.
            if let Some(lasts) = asking.approved.take(super::NAME, id, asking.args) {
                self.allow(&unallowed, lasts).await;
            } else if let Some(asker) = asking.asker {
                self.ask(asker, &picked, command, id, asking.cancel).await?;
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

        let mut grants = Vec::with_capacity(picked.len());

        for entry in picked {
            match entry {
                Entry::Local(secret) => {
                    grants.push(Grant {
                        name: secret.name.clone(),
                        value: secret.value.clone(),
                        hosts: secret.hosts.clone(),
                    });
                }
                Entry::OnePassword(item) => {
                    let value = self
                        .user
                        .reveal_onepassword_secret(&item.item_id, &item.vault_id)
                        .await
                        .map_err(|error| {
                            Box::new(ToolResult::failure(
                                id,
                                format!("Could not read {} from 1Password: {error}", item.name),
                            ))
                        })?;
                    self.vault.record_revealed(&item.name, &value);
                    grants.push(Grant {
                        name: item.name.clone(),
                        value,
                        hosts: item.hosts.clone(),
                    });
                }
            }
        }

        Ok(proxy.lease(grants))
    }

    /// Waits for the user's yes on `secrets` for call `id`, or the result to give instead. An
    /// answer on another card may allow them first, and then none shows.
    async fn ask(
        &self,
        asker: &dyn Asker,
        secrets: &[Entry<'_>],
        command: &str,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<(), Box<ToolResult>> {
        let not_done = |output: &str| Box::new(ToolResult::success(id, output));
        let names: Vec<String> = secrets.iter().map(|s| s.name().to_string()).collect();
        let command = command.to_owned();
        // The secrets the card shows, once it does.
        let shown = Arc::new(OnceLock::<Vec<String>>::new());
        let show = {
            let (vault, allowed, shown) = (self.vault.clone(), self.allowed.clone(), shown.clone());

            move || {
                let secrets = vault.find_all(&names);
                let unallowed = unallowed(&allowed, &secrets);

                if unallowed.is_empty() {
                    return None;
                }

                let _ = shown.set(unallowed.iter().map(|s| s.name().to_string()).collect());
                Some(card(&unallowed, &command))
            }
        };
        let answered = {
            let (vault, allowed, shown) = (self.vault.clone(), self.allowed.clone(), shown.clone());

            move |answer| {
                if let CardAnswer::Allowed {
                    decision,
                    for_session,
                } = answer
                    && let Some(names) = shown.get()
                {
                    let lasts = AllowFor::of(decision, for_session);
                    crate::lock(&allowed).add(&vault.find_all(names), lasts);
                }
            }
        };

        match asker.answer(id, Card::new(show, answered), cancel).await {
            CardAnswer::Covered => Ok(()),
            CardAnswer::Allowed {
                decision,
                for_session,
            } => {
                if let Some(names) = shown.get() {
                    let lasts = AllowFor::of(decision, for_session);
                    self.save(&self.vault.find_all(names), lasts).await;
                }

                Ok(())
            }
            CardAnswer::Denied => Err(not_done(DENIED)),
            CardAnswer::Skipped => Err(not_done(SKIPPED)),
        }
    }

    /// Keeps `secrets` allowed as the card's answer says: not at all for
    /// Allow, for the chat, or for good on their hosts.
    async fn allow(&self, secrets: &[Entry<'_>], answer: AllowFor) {
        self.save(secrets, answer).await;
        crate::lock(&self.allowed).add(secrets, answer);
    }

    async fn save(&self, secrets: &[Entry<'_>], answer: AllowFor) {
        for secret in secrets {
            let name = secret.name().to_string();

            match answer {
                AllowFor::Once => {}
                AllowFor::Chat => {
                    let allow = ChatAllow {
                        app: ALLOW_APP.to_owned(),
                        tool: name,
                    };

                    if let Err(error) = self.user.allow_in_chat(self.chat, &allow).await {
                        log::warn!("secrets: unable to keep an allow for the chat: {error:#}");
                    }
                }
                AllowFor::Always => {
                    if let Err(error) = self.user.allow_secret(&name, secret.hosts()).await {
                        log::warn!("secrets: unable to keep an allow for good: {error:#}");
                    }
                }
            }
        }
    }
}

/// Those of `secrets` that `allowed` does not cover yet.
fn unallowed<'a>(allowed: &std::sync::Mutex<Allowed>, secrets: &[Entry<'a>]) -> Vec<Entry<'a>> {
    let allowed = crate::lock(allowed);
    secrets
        .iter()
        .filter(|secret| !allowed.covers(secret))
        .copied()
        .collect()
}

/// "GITHUB_TOKEN for api.github.com; NPM_TOKEN for registry.npmjs.org".
fn uses(secrets: &[Entry<'_>]) -> String {
    secrets
        .iter()
        .map(|secret| format!("{} for {}", secret.name(), hosts_of(secret.hosts())))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The card asking to use `secrets` for `command`: "use GITHUB_TOKEN for
/// api.github.com".
fn card(secrets: &[Entry<'_>], command: &str) -> Approval {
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
