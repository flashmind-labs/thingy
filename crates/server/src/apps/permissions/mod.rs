//! What Thingy may do in each connected app: reads always, writes by the app's level (ask, allow, read only).
//! A tool Thingy does not know is taken to write, unless a server the user added says its tool only reads.

mod actions;
mod guard;
mod records;
pub(crate) use actions::{actions_since, went_through};
pub(crate) use guard::{
    ApprovalPayload, Check, DENIED, SKIPPED, SUPERSEDED, allow_always_in, allow_in_chat, check,
    close_open_calls, guard, open_calls, read_tool_app, read_tools_only, waiting_approval,
};
pub(crate) use records::{append_fields, describe_call, field_label, is_id, read_back, shorten};
use records::{fields, moves_mail, parse_output, records, warning};

use crate::{
    apps::{
        CATALOG, CatalogApp, catalog_app, custom_mcp::PREFIX as ADDED_PREFIX, mcp::FASTMAIL_TOOLS,
        read,
    },
    protocol::{AppAction, AppKind, AppPermissions, Approval, ApprovalField, PermissionLevel},
    store::{AppPermissionRow, ChatAllow},
    tools::mac::{self, MacTool},
    tools::media::{self, MediaKind},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Most argument fields shown on an approval, and the longest value.
const MAX_FIELDS: usize = 8;
/// Most records an approval names, each with its own few fields.
const MAX_RECORDS: usize = 12;
const MAX_VALUE_CHARS: usize = 600;

/// Whether a tool call acts, rather than only reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Acts {
    Never,
    Always,
    /// Only when it files mail elsewhere, which can bin or archive it. Flags and labels are free.
    WhenMoving,
}

impl Acts {
    /// Whether a call with `args` acts, and so asks under ask first.
    fn on(self, args: &Value) -> bool {
        match self {
            Acts::Never => false,
            Acts::Always => true,
            Acts::WhenMoving => moves_mail(args),
        }
    }

    /// Whether some call of the tool can act, and so falls under the rules.
    fn can_act(self) -> bool {
        self != Acts::Never
    }
}

/// Composio tags of tools that create or destroy, which ask even when listed as reads.
const ACTING_HINTS: &[&str] = &["createHint", "destructiveHint"];

/// Whether a Composio tool's tags say it creates or destroys something.
pub(crate) fn hinted_to_act(tags: &[String]) -> bool {
    tags.iter().any(|tag| ACTING_HINTS.contains(&tag.as_str()))
}

/// The project agent's own tools, gated by `crate::projects::gate` rather than `guard`, hence `Acts::Never`.
/// `exec` and `process` are here so a reloaded project chat shows their card; [`lookup`] leaves them out.
pub(crate) const PROJECT_APP: CatalogApp = CatalogApp {
    slug: "project",
    name: "Project",
    description: "The project agent's tasks and machines",
    kind: AppKind::Composio {},
    tools: &[
        read("PROJECT_SETUP"),
        read("PROJECT_PLAN"),
        read("PROJECT_TASKS"),
        read("PROJECT_WORKER"),
        read("PROJECT_REPLY"),
        read("EXEC"),
        read("PROCESS"),
        read("PROJECT_SETUP_CHECKOUT"),
        read("PROJECT_TASKS_UPDATE"),
        read("PROJECT_TASKS_DROP"),
        read("PROJECT_TASKS_REOPEN"),
        read("PROCESS_STOP"),
    ],
};

/// Project actions the user can allow always; merges and plan cards always ask.
const PROJECT_ALWAYS: &[&str] = &[
    "EXEC",
    "PROCESS_STOP",
    "PROJECT_PLAN",
    "PROJECT_SETUP_CHECKOUT",
    "PROJECT_TASKS_DROP",
    "PROJECT_TASKS_REOPEN",
    "PROJECT_TASKS_UPDATE",
    "PROJECT_WORKER",
];

/// A tool's name as rules keep it: upper case, since Composio's wrappers lowercase slugs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ToolSlug(String);

impl ToolSlug {
    pub(crate) fn new(tool: &str) -> Self {
        Self(tool.to_ascii_uppercase())
    }
}

impl AsRef<str> for ToolSlug {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// What an added server says one of its own tools does. A tool it says nothing of is a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServerHint {
    /// It only reads, so it runs without asking.
    ReadOnly,
    /// It can destroy, so its card says so.
    Destructive,
}

/// What added servers say of their tools, by the agent's name for each.
pub(crate) type ServerHints = HashMap<ToolSlug, ServerHint>;

/// Whether `tool` of `app` only reads by its server's word. Only an added server's word counts.
fn reads_by_hint(app: &ToolApp, tool: &ToolSlug, said: &ServerHints) -> bool {
    matches!(app, ToolApp::Added { .. }) && said.get(tool) == Some(&ServerHint::ReadOnly)
}

/// The app a tool belongs to: a catalog app, or an added server by row name.
#[derive(Clone)]
pub(crate) enum ToolApp {
    Catalog(&'static CatalogApp),
    Added {
        slug: String,
        /// Whether the server says the tool can destroy.
        destructive: bool,
    },
    /// Thingy's media tools that spend the user's own API keys.
    Media,
    /// The user's Mac, through its desktop app.
    Mac,
}

/// The rules' name for media made with the user's keys.
const MEDIA_APP: &str = "media";
/// The rules' name for the user's Mac.
const MAC_APP: &str = "mac";
/// The one action the rules keep for the Mac: an allow covers all its actions.
pub(crate) const MAC_RULE: &str = "MAC";

impl AsRef<str> for ToolApp {
    fn as_ref(&self) -> &str {
        match self {
            ToolApp::Catalog(app) => app.slug,
            ToolApp::Added { slug, .. } => slug,
            ToolApp::Media => MEDIA_APP,
            ToolApp::Mac => MAC_APP,
        }
    }
}

impl ToolApp {
    /// The app's name on an approval: "My notes" for `mcp_my-notes`.
    pub(crate) fn name(&self) -> String {
        match self {
            ToolApp::Catalog(app) => app.name.to_owned(),
            ToolApp::Added { slug, .. } => {
                capitalize(&slug.trim_start_matches(ADDED_PREFIX).replace('-', " "))
            }
            ToolApp::Media => "Media generation".to_owned(),
            ToolApp::Mac => mac::APP_NAME.to_owned(),
        }
    }
}

/// The app a tool belongs to and whether it acts. An added server's tool acts unless the
/// server says it only reads ([`ServerHints`]), and so does a tool of a catalog app that the
/// catalog does not list.
pub(crate) fn lookup(tool: &str) -> Option<(ToolApp, Acts)> {
    let tool = ToolSlug::new(tool);
    let tool = tool.as_ref();

    if tool.parse::<MediaKind>().is_ok() {
        return Some((ToolApp::Media, Acts::Always));
    }

    if let Ok(kind) = tool.parse::<MacTool>() {
        let acts = if kind.asks() {
            Acts::Always
        } else {
            Acts::Never
        };
        return Some((ToolApp::Mac, acts));
    }

    for app in CATALOG {
        if let Some(picked) = app.tools.iter().find(|picked| picked.slug == tool) {
            return Some((ToolApp::Catalog(app), picked.acts));
        }
    }

    let added = ADDED_PREFIX.to_ascii_uppercase();

    if let Some(rest) = tool.strip_prefix(&added) {
        let (server, name) = rest.split_once('_')?;

        if server.is_empty() || name.is_empty() {
            return None;
        }

        let slug = format!("{ADDED_PREFIX}{}", server.to_ascii_lowercase());
        let app = ToolApp::Added {
            slug,
            destructive: false,
        };
        return Some((app, Acts::Always));
    }

    if let Some(acts) = fastmail_acts(tool) {
        return Some((ToolApp::Catalog(catalog_app("fastmail")?), acts));
    }

    if let Some(app) = app_of_unlisted(tool) {
        return Some((ToolApp::Catalog(app), Acts::Always));
    }

    if PROJECT_ONLY.contains(&tool) {
        return None;
    }

    project_tool(tool)
}

/// Whether the Fastmail tool `slug` (`FASTMAIL_READ_EMAIL`) acts, when it is one the agent gets.
fn fastmail_acts(slug: &str) -> Option<Acts> {
    let name = slug.strip_prefix("FASTMAIL_")?.to_lowercase();
    FASTMAIL_TOOLS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, acts)| acts)
}

/// The catalog app whose name starts `slug`, for a tool the catalog does not list.
fn app_of_unlisted(slug: &str) -> Option<&'static CatalogApp> {
    CATALOG.iter().find(|app| {
        slug.strip_prefix(&app.slug.to_ascii_uppercase())
            .is_some_and(|rest| rest.len() > 1 && rest.starts_with('_'))
    })
}

/// Whether Thingy knows `tool` of `app`, rather than taking it to write.
fn is_listed(app: &CatalogApp, tool: &ToolSlug) -> bool {
    app.tools.iter().any(|picked| picked.slug == tool.as_ref())
        || fastmail_acts(tool.as_ref()).is_some()
        || app.slug == PROJECT_APP.slug
}

/// Tools every chat has that only a project chat gates as Project's.
const PROJECT_ONLY: [&str; 2] = ["EXEC", "PROCESS"];

/// [`lookup`] in a chat that may be a project's.
pub(crate) fn lookup_in(tool: &str, is_project: bool) -> Option<(ToolApp, Acts)> {
    if is_project && let Some(found) = project_tool(ToolSlug::new(tool).as_ref()) {
        return Some(found);
    }

    lookup(tool)
}

fn project_tool(slug: &str) -> Option<(ToolApp, Acts)> {
    let picked = PROJECT_APP
        .tools
        .iter()
        .find(|picked| picked.slug == slug)?;
    Some((ToolApp::Catalog(&PROJECT_APP), picked.acts))
}

/// The catalog app of `tool` and whether a call with `args` acts, for calls outside a session.
pub(crate) fn call_acts(tool: &str, args: &Value) -> Option<(&'static CatalogApp, bool)> {
    match lookup(tool)? {
        (ToolApp::Catalog(app), acts) => Some((app, acts.on(args))),
        (ToolApp::Added { .. } | ToolApp::Media | ToolApp::Mac, _) => None,
    }
}

/// The card that asks to allow `tool` with `args`.
pub(crate) fn approval_for(app: &ToolApp, tool: &str, args: &Value) -> Approval {
    Approval {
        app: app.name(),
        action: action_name(app, ToolSlug::new(tool).as_ref()),
        fields: call_fields(app, tool, args),
    }
}

/// What a card shows of a call: a warning when it sends, deletes or is unknown, then its arguments.
/// Media calls always show service and model.
fn call_fields(app: &ToolApp, tool: &str, args: &Value) -> Vec<ApprovalField> {
    if let (ToolApp::Media, Some(kind)) = (app, tool.parse::<MediaKind>().ok()) {
        return media::approval_fields(kind, args);
    }

    if let ToolApp::Mac = app {
        return mac::approval_fields("", tool, args);
    }

    let mut shown: Vec<ApprovalField> = warning(app, &ToolSlug::new(tool), args)
        .into_iter()
        .collect();
    shown.extend(fields(args));
    shown
}

/// The tools of `app` that can act; every project tool counts.
fn action_tools(app: &CatalogApp) -> Vec<String> {
    if app.slug == PROJECT_APP.slug {
        return PROJECT_ALWAYS.iter().map(|&slug| slug.to_owned()).collect();
    }

    if app.slug == "fastmail" {
        return FASTMAIL_TOOLS
            .iter()
            .filter(|(_, acts)| acts.can_act())
            .map(|(name, _)| format!("FASTMAIL_{}", name.to_uppercase()))
            .collect();
    }

    app.tools
        .iter()
        .filter(|picked| picked.acts.can_act())
        .map(|picked| picked.slug.to_owned())
        .collect()
}

/// "send email" for `GMAIL_SEND_EMAIL`.
pub(crate) fn action_name(app: &ToolApp, tool: &str) -> String {
    if let (ToolApp::Media, Some(kind)) = (app, tool.parse::<MediaKind>().ok()) {
        return kind.action().to_owned();
    }

    if let ToolApp::Mac = app {
        return mac::ACTION.to_owned();
    }

    let prefix = format!("{}_", app.as_ref().to_uppercase());
    tool.strip_prefix(&prefix)
        .unwrap_or(tool)
        .to_lowercase()
        .replace('_', " ")
}

pub(crate) fn capitalize(text: &str) -> String {
    let mut chars = text.chars();

    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// One app's level and the actions that run without asking.
#[derive(Debug, Clone)]
pub(crate) struct Rule {
    level: PermissionLevel,
    allowed: HashSet<String>,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            level: PermissionLevel::Ask {},
            allowed: HashSet::new(),
        }
    }
}

/// Every app's rule, by slug. An app with none asks first.
#[derive(Debug, Clone, Default)]
pub(crate) struct Rules(HashMap<String, Rule>);

impl From<Vec<AppPermissionRow>> for Rules {
    fn from(rows: Vec<AppPermissionRow>) -> Self {
        Self(
            rows.into_iter()
                .map(|row| {
                    let rule = Rule {
                        level: row.level,
                        allowed: row.allowed.into_iter().collect(),
                    };
                    (row.app, rule)
                })
                .collect(),
        )
    }
}

impl Rules {
    pub(crate) fn level(&self, app: &str) -> PermissionLevel {
        self.0
            .get(app)
            .map_or(Rule::default().level, |rule| rule.level)
    }

    /// Whether `tool` of `app` runs without asking under ask first.
    pub(crate) fn allows(&self, app: &str, tool: &str) -> bool {
        self.0
            .get(app)
            .is_some_and(|rule| rule.allowed.contains(tool))
    }

    /// Whether `app` may only read.
    pub(crate) fn read_only(&self, app: &str) -> bool {
        self.level(app) == PermissionLevel::ReadOnly {}
    }

    /// Adds what the user allowed for the rest of one chat; read only still refuses.
    pub(crate) fn allow_in_chat(&mut self, allows: Vec<ChatAllow>) {
        for ChatAllow { app, tool } in allows {
            self.0.entry(app).or_default().allowed.insert(tool);
        }
    }
}

/// What the phone shows for `app`.
pub(crate) fn app_permissions(app: &'static CatalogApp, rules: &Rules) -> AppPermissions {
    let actions = action_tools(app)
        .into_iter()
        .map(|tool| AppAction {
            label: capitalize(&action_name(&ToolApp::Catalog(app), &tool)),
            allowed: rules.allows(app.slug, &tool),
            tool,
        })
        .collect();
    AppPermissions {
        level: rules.level(app.slug),
        actions,
    }
}

/// The row to save for `app`, keeping only actions it has.
pub(crate) fn row(
    app: &CatalogApp,
    level: PermissionLevel,
    allowed: Vec<String>,
) -> AppPermissionRow {
    let known = action_tools(app);
    let mut allowed: Vec<String> = allowed
        .into_iter()
        .filter(|tool| known.contains(tool))
        .collect();
    allowed.sort();
    allowed.dedup();
    AppPermissionRow {
        app: app.slug.to_owned(),
        level,
        allowed,
    }
}

/// The tool call the user just allowed once, which runs without asking.
pub(crate) struct Approved(pub(crate) Option<String>);

#[cfg(test)]
#[path = "../../tests/apps_permissions.rs"]
mod tests;
