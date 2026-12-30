//! What Thingy may do in each connected app: reads always, writes by the app's level (ask, allow, read only).
//! A tool Thingy does not know is taken to write, unless a server the user added says its tool only reads.

mod actions;
mod effects;
mod guard;
mod records;
pub(crate) mod safety;
pub(crate) use actions::{action_of, actions_since, describe_action, went_through};
use effects::{FolderNames, group_effect, mail_effect, unsaid};
pub(crate) use guard::{
    ASKS_FIRST, ApprovalPayload, Asked, Asker, Card, CardAnswer, DENIED, SKIPPED, SUPERSEDED,
    allow_always_in, allow_in_chat, app_call_acts, approval_group, card_id, close_open_calls,
    describe_parked, describe_scripted, guard, guard_asking, is_strictly_read_only, not_done,
    open_calls, read_tool_app, read_tools_only, read_unasked, remembers, waiting_approval,
};
use records::{
    DELETES, SENDS, fields, group_fields, group_records, moves_mail, parse_output, records, warning,
};
pub(crate) use records::{
    append_fields, describe_call, field_label, is_id, named_count, read_back, read_record,
    refresh_saved, shorten, shown_arguments, shown_calls, shown_text, shown_url,
};

use crate::{
    apps::{
        CATALOG, CatalogApp, catalog_app, custom_mcp::PREFIX as ADDED_PREFIX, mcp::FASTMAIL_TOOLS,
        read,
    },
    protocol::{
        AppAction, AppKind, AppPermissions, AppTool, AppTools, Approval, ApprovalField,
        PermissionLevel, ToolKind,
    },
    store::{AppPermissionRow, ChatAllow},
    tools::{
        command_secrets::{AllowFor, Vault},
        mac::{self, MacTool},
        mcp_servers,
    },
};
use flashmind::types::ToolCall;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock, RwLock},
};

/// Dynamic Composio tool slug -> toolkit slug mapping populated as toolkits load.
static DYNAMIC_TOOLS: OnceLock<RwLock<HashMap<ToolSlug, String>>> = OnceLock::new();

fn dynamic_tools() -> &'static RwLock<HashMap<ToolSlug, String>> {
    DYNAMIC_TOOLS.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Records the tool slugs belonging to a dynamically connected Composio toolkit.
pub(crate) fn register_dynamic_tools<'a>(
    toolkit: &str,
    tool_slugs: impl IntoIterator<Item = &'a str>,
) {
    let mut map = dynamic_tools()
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    let slug = toolkit.to_ascii_lowercase();

    for tool in tool_slugs {
        map.insert(ToolSlug::new(tool), slug.clone());
    }
}

fn dynamic_owner(tool: &str) -> Option<String> {
    dynamic_tools()
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&ToolSlug::new(tool))
        .cloned()
}

/// Most argument fields shown on an approval, and the longest value.
const MAX_FIELDS: usize = 8;
/// Most records an approval names, each with its own few fields.
const MAX_RECORDS: usize = 100;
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
    pub(crate) fn on(self, args: &Value) -> bool {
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

/// Whether `tool` of `app` only reads by its server's word. The word counts for an added
/// server and for a tool the catalog does not list; a listed tool keeps its class.
fn reads_by_hint(app: &ToolApp, tool: &ToolSlug, said: &ServerHints) -> bool {
    let counts = match app {
        ToolApp::Added { .. } => true,
        ToolApp::Catalog(app) => !is_listed(app, tool),
        ToolApp::Mac => false,
    };
    counts && said.get(tool) == Some(&ServerHint::ReadOnly)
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
    /// The user's Mac, through its desktop app.
    Mac,
}

/// The rules' name for the user's Mac, and the slug Settings asks for it by.
pub(crate) const MAC_APP: &str = "mac";
/// The one action the rules keep for the Mac: an allow covers all its actions.
pub(crate) const MAC_RULE: &str = "MAC";
/// The rules' action for saving a file on the Mac (`send_file` with `to`), which asks even
/// while the Mac's level allows; this or [`MAC_RULE`] lets it run without asking.
pub(crate) const MAC_SAVE_RULE: &str = "MAC_SAVE_FILE";
/// What Settings calls [`MAC_SAVE_RULE`].
const MAC_SAVE_LABEL: &str = "Save files";

impl AsRef<str> for ToolApp {
    fn as_ref(&self) -> &str {
        match self {
            ToolApp::Catalog(app) => app.slug,
            ToolApp::Added { slug, .. } => slug,
            ToolApp::Mac => MAC_APP,
        }
    }
}

impl ToolApp {
    /// The app's name on an approval: "My notes" for `mcp_my-notes`.
    pub(crate) fn name(&self) -> String {
        match self {
            ToolApp::Catalog(app) => app.name.to_owned(),
            ToolApp::Added { slug, .. } => capitalize(
                &slug
                    .strip_prefix(crate::protocol::desktop::LOCAL_MCP_PREFIX)
                    .or_else(|| slug.strip_prefix(ADDED_PREFIX))
                    .unwrap_or(slug)
                    .replace(['-', '_'], " "),
            ),
            ToolApp::Mac => mac::APP_NAME.to_owned(),
        }
    }
}

/// The app a tool belongs to and whether it acts. An added server's tool acts unless the
/// server says it only reads ([`ServerHints`]), and so does a tool of a catalog app that the
/// catalog does not list.
pub(crate) fn lookup(tool: &str) -> Option<(ToolApp, Acts)> {
    if mcp_servers::NAMES.contains(&tool) {
        return None;
    }

    let tool = ToolSlug::new(tool);
    let tool = tool.as_ref();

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

    if let Some(found) = project_tool(tool) {
        return Some(found);
    }

    dynamic_owner(tool).map(|slug| {
        (
            ToolApp::Added {
                slug,
                destructive: false,
            },
            Acts::Always,
        )
    })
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

/// The card that asks to allow `tool` with `args`.
pub(crate) fn approval_for(app: &ToolApp, tool: &str, args: &Value) -> Approval {
    let names = FolderNames::default();
    Approval {
        app: app.name(),
        action: call_title(app, tool, args, &names),
        fields: call_fields(app, tool, args, &names),
        arguments: shown_arguments(args),
    }
}

/// A card's title for one call: what it does to mail when it labels or moves some, such as
/// "Archive 2 emails", else the tool's name.
fn call_title(app: &ToolApp, tool: &str, args: &Value, names: &FolderNames) -> String {
    mail_effect(tool, args, names).map_or_else(
        || action_name(app, ToolSlug::new(tool).as_ref()),
        |effect| effect.title(),
    )
}

/// [`call_title`] for the several calls of one tool that one card lists.
fn group_title(app: &ToolApp, group: &[&ToolCall], names: &FolderNames) -> String {
    match group_effect(group, names) {
        Some(effect) => effect.title(),
        None => group.first().map_or_else(String::new, |call| {
            action_name(app, ToolSlug::new(&call.name).as_ref())
        }),
    }
}

/// What a card shows of a call: a warning when it sends, deletes or is unknown, then the
/// arguments its title does not say.
fn call_fields(app: &ToolApp, tool: &str, args: &Value, names: &FolderNames) -> Vec<ApprovalField> {
    if let ToolApp::Mac = app {
        return mac::approval_fields("", tool, args);
    }

    let mut shown: Vec<ApprovalField> = warning(app, &ToolSlug::new(tool), args)
        .into_iter()
        .collect();
    shown.extend(fields(&unsaid(tool, args, names)));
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
    /// The app's level; the Mac allows until the user picks, every other app asks.
    pub(crate) fn level(&self, app: &str) -> PermissionLevel {
        self.0.get(app).map_or(
            if app == MAC_APP {
                PermissionLevel::Allow {}
            } else {
                Rule::default().level
            },
            |rule| rule.level,
        )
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
pub(crate) fn app_permissions(
    app: &'static CatalogApp,
    offered: &[ServerTool],
    rules: &Rules,
) -> AppPermissions {
    let unlisted = unlisted_tools(app, offered)
        .filter(|tool| tool.hint != Some(ServerHint::ReadOnly))
        .map(|tool| tool.slug.as_ref().to_owned());
    let actions = action_tools(app)
        .into_iter()
        .chain(unlisted)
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

/// What the phone shows for a dynamically added app or server.
pub(crate) fn added_permissions(slug: &str, tools: &[ServerTool], rules: &Rules) -> AppPermissions {
    let owner = ToolApp::Added {
        slug: slug.to_owned(),
        destructive: false,
    };
    let actions = tools
        .iter()
        .filter(|tool| tool.hint != Some(ServerHint::ReadOnly))
        .map(|tool| AppAction {
            label: capitalize(&action_name(&owner, tool.slug.as_ref())),
            allowed: rules.allows(slug, tool.slug.as_ref()),
            tool: tool.slug.as_ref().to_owned(),
        })
        .collect();
    AppPermissions {
        level: rules.level(slug),
        actions,
    }
}

/// The tools `app` offers that the catalog does not list.
fn unlisted_tools<'a>(
    app: &'static CatalogApp,
    offered: &'a [ServerTool],
) -> impl Iterator<Item = &'a ServerTool> {
    offered.iter().filter(|tool| !is_listed(app, &tool.slug))
}

/// Whether `tool` is one of `app`'s that the catalog does not list, by its name.
fn is_unlisted_of(app: &CatalogApp, tool: &str) -> bool {
    app_of_unlisted(tool).is_some_and(|owner| owner.slug == app.slug)
        && !is_listed(app, &ToolSlug::new(tool))
}

/// The row to save for `app`, keeping only actions it has. A tool the catalog does not list
/// is kept by its name, so a save does not depend on Composio answering.
pub(crate) fn row(
    app: &CatalogApp,
    level: PermissionLevel,
    allowed: Vec<String>,
) -> AppPermissionRow {
    let known = action_tools(app);
    let mut allowed: Vec<String> = allowed
        .into_iter()
        .filter(|tool| known.contains(tool) || is_unlisted_of(app, tool))
        .collect();
    allowed.sort();
    allowed.dedup();
    AppPermissionRow {
        app: app.slug.to_owned(),
        level,
        allowed,
    }
}

/// What Settings shows of `tool` of `app`: reads run freely, sends and deletes always ask.
fn catalog_kind(slug: &str, acts: Acts) -> ToolKind {
    match acts {
        Acts::Never => ToolKind::Reads {},
        _ if SENDS.contains(&slug) || DELETES.contains(&slug) => ToolKind::Destroys {},
        _ => ToolKind::Acts {},
    }
}

/// Every tool of `app` the agent gets, by the rules' name, and whether it acts.
fn catalog_tools(app: &CatalogApp) -> Vec<(String, Acts)> {
    if app.slug == "fastmail" {
        return FASTMAIL_TOOLS
            .iter()
            .map(|&(name, acts)| (format!("FASTMAIL_{}", name.to_uppercase()), acts))
            .collect();
    }

    app.tools
        .iter()
        .map(|picked| (picked.slug.to_owned(), picked.acts))
        .collect()
}

/// One tool on the Settings page, allowed when it reads or the user picked it to run.
fn app_tool(rules: &Rules, app: &ToolApp, tool: String, name: String, kind: ToolKind) -> AppTool {
    let allowed = kind == (ToolKind::Reads {}) || rules.allows(app.as_ref(), &tool);
    AppTool {
        label: capitalize(&action_name(app, &tool)),
        name,
        tool,
        kind,
        allowed,
    }
}

/// Every tool of the catalog app `app`, grouped by what it does: the catalog's, then the
/// others of `offered` by what Composio says of them.
pub(crate) fn app_tools(
    app: &'static CatalogApp,
    offered: &[ServerTool],
    rules: &Rules,
) -> AppTools {
    let owner = ToolApp::Catalog(app);
    let unlisted = unlisted_tools(app, offered).map(|tool| {
        let slug = tool.slug.as_ref().to_owned();
        app_tool(rules, &owner, slug.clone(), slug, tool.kind())
    });
    let tools = catalog_tools(app)
        .into_iter()
        .map(|(tool, acts)| {
            let kind = catalog_kind(&tool, acts);
            app_tool(rules, &owner, tool.clone(), tool, kind)
        })
        .chain(unlisted)
        .collect();
    AppTools {
        level: rules.level(app.slug),
        tools,
    }
}

/// Number of tools a catalog app offers (its catalog tools plus any extra offered tools).
pub(crate) fn app_tool_count(app: &'static CatalogApp, offered: &[ServerTool]) -> u32 {
    let count = catalog_tools(app).len() + unlisted_tools(app, offered).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// One tool of an added server: its own name, the agent's, and what the server says of it.
pub(crate) struct ServerTool {
    pub(crate) name: String,
    pub(crate) slug: ToolSlug,
    pub(crate) hint: Option<ServerHint>,
}

impl ServerTool {
    fn kind(&self) -> ToolKind {
        match self.hint {
            Some(ServerHint::ReadOnly) => ToolKind::Reads {},
            Some(ServerHint::Destructive) => ToolKind::Destroys {},
            None => ToolKind::Acts {},
        }
    }
}

/// Every tool of the added server `slug`, grouped by what its server says it does.
pub(crate) fn added_tools(slug: &str, tools: &[ServerTool], rules: &Rules) -> AppTools {
    let owner = ToolApp::Added {
        slug: slug.to_owned(),
        destructive: false,
    };
    let tools = tools
        .iter()
        .map(|tool| {
            app_tool(
                rules,
                &owner,
                tool.slug.as_ref().to_owned(),
                tool.name.clone(),
                tool.kind(),
            )
        })
        .collect();
    AppTools {
        level: rules.level(slug),
        tools,
    }
}

/// The rules' name for one Mac tool, such as `MAC_CLICK`.
fn mac_slug(tool: MacTool) -> String {
    Into::<&'static str>::into(tool).to_ascii_uppercase()
}

/// The Mac's tools: looking and Chrome run freely, the rest act and run without asking until
/// the user says.
pub(crate) fn mac_tools(rules: &Rules) -> AppTools {
    let tools = MacTool::ALL
        .into_iter()
        .map(|tool| {
            let slug = mac_slug(tool);
            let kind = match tool.asks() {
                true => ToolKind::Mac {},
                false => ToolKind::Reads {},
            };
            let label = tool.label().to_owned();
            AppTool {
                allowed: !tool.asks()
                    || rules.allows(MAC_APP, MAC_RULE)
                    || rules.allows(MAC_APP, &slug),
                name: slug.clone(),
                tool: slug,
                label,
                kind,
            }
        })
        .chain([AppTool {
            allowed: mac_saves_free(rules),
            name: MAC_SAVE_RULE.to_owned(),
            tool: MAC_SAVE_RULE.to_owned(),
            label: MAC_SAVE_LABEL.to_owned(),
            kind: ToolKind::Mac {},
        }])
        .collect();
    AppTools {
        level: rules.level(MAC_APP),
        tools,
    }
}

/// Whether a save on the Mac runs without asking: the user allowed saves, in this chat or
/// always, or every Mac action. The Mac's level alone never lets one through.
pub(crate) fn mac_saves_free(rules: &Rules) -> bool {
    !rules.read_only(MAC_APP)
        && (rules.allows(MAC_APP, MAC_SAVE_RULE) || rules.allows(MAC_APP, MAC_RULE))
}

/// Whether the Mac tool `tool` runs without asking: under allow, or picked, or allowed as a whole.
fn mac_runs(rules: &Rules, tool: MacTool) -> bool {
    match rules.level(MAC_APP) {
        PermissionLevel::Allow {} => true,
        PermissionLevel::ReadOnly {} => false,
        PermissionLevel::Ask {} => {
            rules.allows(MAC_APP, MAC_RULE) || rules.allows(MAC_APP, &mac_slug(tool))
        }
    }
}

/// The Mac tools that act without asking, or `None` when the user keeps Thingy off the Mac.
pub(crate) fn mac_free(rules: &Rules) -> Option<HashSet<MacTool>> {
    if rules.read_only(MAC_APP) {
        return None;
    }

    Some(
        MacTool::ALL
            .into_iter()
            .filter(|tool| tool.asks() && mac_runs(rules, *tool))
            .collect(),
    )
}

/// The row to save for `app`, an added server or the Mac, keeping only tools that act.
pub(crate) fn tools_row(
    app: &str,
    level: PermissionLevel,
    allowed: Vec<String>,
    known: &[String],
) -> AppPermissionRow {
    let mut allowed: Vec<String> = allowed
        .into_iter()
        .filter(|tool| known.contains(tool))
        .collect();
    allowed.sort();
    allowed.dedup();
    AppPermissionRow {
        app: app.to_owned(),
        level,
        allowed,
    }
}

/// The Mac tools a row may allow: each that acts, saves, and the one action covering them all.
pub(crate) fn mac_actions() -> Vec<String> {
    MacTool::ALL
        .into_iter()
        .filter(|tool| tool.asks())
        .map(mac_slug)
        .chain([MAC_SAVE_RULE.to_owned(), MAC_RULE.to_owned()])
        .collect()
}

/// The tools of an added server a row may allow: those its server does not call read only.
pub(crate) fn added_actions(tools: &[ServerTool]) -> Vec<String> {
    tools
        .iter()
        .filter(|tool| tool.hint != Some(ServerHint::ReadOnly))
        .map(|tool| tool.slug.as_ref().to_owned())
        .collect()
}

/// The calls the user allowed. A yes is for one call, by its ID, its tool and its exact arguments,
/// as a model can give several calls one ID. The call uses it up. The tools of a turn share them.
#[derive(Clone, Default)]
pub(crate) struct Approved {
    yeses: Arc<Mutex<Vec<Arc<Yes>>>>,
    /// Hides the user's secrets in the arguments, as the tools get them.
    vault: Arc<Vault>,
}

/// One allowed call.
struct Yes {
    call: ToolCall,
    lasts: AllowFor,
    /// The device that its card named, if it did.
    device: Option<String>,
    /// `tools::lasting` took the user's yes, and the call runs.
    runs: bool,
}

/// A yes that ends when this is dropped, if its call did not use it up.
pub(crate) struct Allowed {
    approved: Approved,
    yes: Arc<Yes>,
}

impl Allowed {
    /// The device that the call's card named, if it did.
    pub(crate) fn device(&self) -> Option<&str> {
        self.yes.device.as_deref()
    }
}

impl Drop for Allowed {
    fn drop(&mut self) {
        crate::lock(&self.approved.yeses).retain(|yes| !Arc::ptr_eq(yes, &self.yes));
    }
}

impl Approved {
    pub(crate) fn new(vault: Arc<Vault>) -> Self {
        Self {
            yeses: Arc::default(),
            vault,
        }
    }

    /// With a yes to the call `id` of `tool` with `args`.
    #[cfg(test)]
    pub(crate) fn of(tool: &str, id: &str, args: Value) -> Self {
        let approved = Self::default();
        let call = ToolCall {
            id: id.to_owned(),
            name: tool.to_owned(),
            arguments: args,
        };
        approved.add(call, AllowFor::Once, None);
        approved
    }

    /// Adds a yes that the answer a turn resumes from gave to `call`, on a card that named
    /// `device`.
    pub(crate) fn add(&self, call: ToolCall, lasts: AllowFor, device: Option<String>) {
        self.keep(Yes {
            call,
            lasts,
            device,
            runs: false,
        });
    }

    /// Allows `call` for as long as the result is kept.
    pub(crate) fn allow(&self, call: &ToolCall, lasts: AllowFor) -> Allowed {
        self.put(Yes {
            call: call.clone(),
            lasts,
            device: None,
            runs: false,
        })
    }

    /// Whether the user allowed the call `id` of `tool` with `args`, which nothing used yet.
    pub(crate) fn holds(&self, tool: &str, id: &str, args: &Value) -> bool {
        let yeses = crate::lock(&self.yeses);
        yeses
            .iter()
            .any(|yes| !yes.runs && yes.covers(tool, id, args))
    }

    /// Uses up the yes to the call `id` of `tool` with `args`, if there is one, and says how long
    /// it lasts.
    pub(crate) fn take(&self, tool: &str, id: &str, args: &Value) -> Option<AllowFor> {
        let yes = self.take_if(|yes| yes.covers(tool, id, args))?;
        Some(yes.lasts)
    }

    /// As [`Self::take`], for a guard around the tool. The tool itself then takes the call as
    /// allowed once, for as long as the result is kept.
    pub(crate) fn pass_on(&self, tool: &str, id: &str, args: &Value) -> Option<Allowed> {
        let yes = self.take_if(|yes| !yes.runs && yes.covers(tool, id, args))?;
        Some(self.put(Yes {
            call: yes.call.clone(),
            lasts: AllowFor::Once,
            device: yes.device.clone(),
            runs: true,
        }))
    }

    /// Has `tool` take its call `id` with `args`, which its guard just asked about, as allowed.
    pub(crate) fn runs(&self, tool: &str, id: &str, args: &Value) -> Allowed {
        let call = ToolCall {
            id: id.to_owned(),
            name: tool.to_owned(),
            arguments: args.clone(),
        };
        self.put(Yes {
            call,
            lasts: AllowFor::Once,
            device: None,
            runs: true,
        })
    }

    fn put(&self, yes: Yes) -> Allowed {
        Allowed {
            approved: self.clone(),
            yes: self.keep(yes),
        }
    }

    fn keep(&self, mut yes: Yes) -> Arc<Yes> {
        self.vault.hide_in(&mut yes.call.arguments);
        let yes = Arc::new(yes);
        crate::lock(&self.yeses).push(yes.clone());
        yes
    }

    fn take_if(&self, picks: impl Fn(&Yes) -> bool) -> Option<Arc<Yes>> {
        let mut yeses = crate::lock(&self.yeses);
        let at = yeses.iter().position(|yes| picks(yes))?;
        Some(yeses.remove(at))
    }
}

impl Yes {
    fn covers(&self, tool: &str, id: &str, args: &Value) -> bool {
        self.call.id == id && self.call.name == tool && self.call.arguments == *args
    }
}

#[cfg(test)]
#[path = "../../tests/apps_permissions.rs"]
mod tests;
