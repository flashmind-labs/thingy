use crate::{
    account::user::User,
    memory::{
        memories::{
            Hit, hit,
            keeper::{keeper_kinds, parse_at},
        },
        provider::{MemoryBackendError, MemoryCapabilities, UnsupportedMemoryOperation},
    },
    protocol::MemorySource,
    store::{
        Fact, MEMORY_CATEGORIES, MemoryKind, MemoryRef, NodeRow, Origin, Scope, Validity,
        kept_before,
    },
};
use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use flashmind::types::{
    ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

/// Stores and updates in one chat, which becomes the origin of what they write.
struct MemoryWriter {
    session_id: String,
}

impl MemoryWriter {
    fn origin(&self) -> Origin {
        Origin {
            reference: self.session_id.clone(),
            quote: None,
        }
    }
}

pub(crate) const NAME: &str = "memory";

/// What a `memory` call does, by its `action`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::IntoStaticStr,
    strum::AsRefStr,
    strum::Display,
)]
#[strum(serialize_all = "snake_case")]
pub(crate) enum Action {
    Recall,
    Store,
    Update,
    Forget,
    History,
    Reflect,
}

impl Action {
    fn allowed(has_writer: bool, caps: MemoryCapabilities) -> Vec<Action> {
        let mut actions = vec![Action::Recall];
        if has_writer {
            actions.push(Action::Store);
            if caps.in_place_update {
                actions.push(Action::Update);
            }
            actions.push(Action::Forget);
        }
        if caps.version_history {
            actions.push(Action::History);
        }
        if caps.reflect {
            actions.push(Action::Reflect);
        }
        actions
    }
}

type RecalledHit = (String, [u8; 32]);

/// Memories returned by this turn's explicit recall calls, including parallel calls.
#[derive(Clone, Default)]
pub(crate) struct Recalled(Arc<Mutex<Vec<RecalledHit>>>);

impl Recalled {
    pub(crate) fn take(&self) -> Vec<RecalledHit> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn record(&self, hits: &[Hit]) {
        const MAX_HITS: usize = 100;
        let mut saved = self.0.lock().unwrap_or_else(|e| e.into_inner());

        for hit in hits {
            if saved.len() == MAX_HITS {
                break;
            }
            if !saved.iter().any(|(id, _)| id == &hit.id) {
                saved.push((
                    hit.id.clone(),
                    Sha256::digest(hit.content.as_bytes()).into(),
                ));
            }
        }
    }
}

/// `memory`: the user's memories tool; without a writer it only reads.
struct MemoryTool {
    user: Arc<User>,
    writer: Option<MemoryWriter>,
    /// Reads see only memories last changed before this time.
    before: Option<DateTime<Utc>>,
    recalled: Option<Recalled>,
}

pub(crate) fn register(
    registry: &mut ToolRegistry,
    user: &Arc<User>,
    session_id: &str,
    before: Option<DateTime<Utc>>,
    recalled: Option<Recalled>,
) {
    registry.register(Arc::new(MemoryTool {
        user: user.clone(),
        writer: Some(MemoryWriter {
            session_id: session_id.to_owned(),
        }),
        before,
        recalled,
    }));
}

/// `memory` that only recalls and reads history.
pub(crate) fn recall_tool(user: &Arc<User>) -> Arc<dyn Tool> {
    Arc::new(MemoryTool {
        user: user.clone(),
        writer: None,
        before: None,
        recalled: None,
    })
}

impl MemoryTool {
    /// The actions offered. A read limited to an earlier time has no reflect, which reads all.
    fn actions(&self, caps: MemoryCapabilities) -> Vec<Action> {
        let mut actions = Action::allowed(self.writer.is_some(), caps);
        if self.before.is_some() {
            actions.retain(|action| *action != Action::Reflect);
        }
        actions
    }

    /// The writer for an action that changes memories, refused without one.
    fn writer(&self, action: Action) -> Result<&MemoryWriter> {
        self.writer
            .as_ref()
            .ok_or_else(|| anyhow!("memory {} is not available here", action.as_ref()))
    }
}

const HINDSIGHT_DESCRIPTION: &str = "The user's memories stored in Hindsight. `recall` searches them by \
    meaning, best first; an empty query lists the most recent, and from and/or to (local YYYY-MM-DD or \
    YYYY-MM-DD HH) keep only what happened or was planned for then. `reflect` reasons over all of them and \
    answers `query` in prose: use it for questions that need several memories together, such as patterns, \
    advice or a summary; it is slower than `recall`. `store` saves one short self-contained sentence for \
    one independently useful fact (never store secrets). `update` replaces a memory by id with the full \
    new sentence and keeps the earlier version; the memory then has a new id. `forget` deletes one by id, \
    and `history` lists its earlier versions. Structured `refs` are not supported.";

const HINDSIGHT_READ_DESCRIPTION: &str = "The user's memories stored in Hindsight, read only. `recall` searches \
    them by meaning, best first; `reflect` reasons over them and answers `query` in prose; `history` lists \
    a memory's earlier versions by id.";

const SCOPE_HELP: &str = "What the fact is about: `user` (the default) for the user and their life, \
    `machine:<name>` for one of their machines by its name in the machines list, `project:<name>` for a \
    project such as a repository, `account:<app>` for one of their accounts, such as `account:github`.";

/// A machine's name as one word, such as `build-box`: apostrophes dropped,
/// other symbols and spaces as single dashes.
fn command_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}'))
        .flat_map(char::to_lowercase)
        .collect();

    kept.split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Scopes as the model writes them (`machine:build-box`); the store keys machines by id.
pub(super) struct ScopeNames(Vec<NodeRow>);

impl ScopeNames {
    pub(super) async fn load(user: &User) -> Result<Self> {
        Ok(Self(user.nodes().await?))
    }

    fn parse(&self, text: &str) -> Result<Scope> {
        let text = text.trim();

        if text.is_empty() || text == "user" {
            return Ok(Scope::User);
        }

        let Some((kind, name)) = text.split_once(':') else {
            bail!("unknown scope {text:?}. {SCOPE_HELP}");
        };

        match kind {
            "machine" => {
                let wanted = command_name(name);
                let found = self
                    .0
                    .iter()
                    .find(|node| command_name(&node.name) == wanted);
                let Some(node) = found else {
                    bail!("the user has no machine called {name:?}; the machines list shows them");
                };
                Ok(Scope::Machine(
                    node.endpoint.parse().context("a stored machine key")?,
                ))
            }
            "project" => Scope::project(name),
            "account" => Scope::account(name),
            _ => bail!("unknown scope {text:?}. {SCOPE_HELP}"),
        }
    }

    /// How the model reads `scope`, `None` for the user.
    pub(super) fn name(&self, scope: &Scope) -> Option<String> {
        Some(match scope {
            Scope::User => return None,
            Scope::Machine(key) => {
                let key = key.to_string();

                match self.0.iter().find(|node| node.endpoint == key) {
                    Some(node) => format!("machine:{}", node.name),
                    None => "machine:(unlinked)".to_owned(),
                }
            }
            Scope::Project(name) => format!("project:{name}"),
            Scope::Account(app) => format!("account:{app}"),
        })
    }

    /// The `scope` argument, when the call gave one.
    pub(super) fn arg(&self, args: &Value) -> Result<Option<Scope>> {
        opt_arg(args, "scope")
            .map(|text| self.parse(text))
            .transpose()
    }
}

pub(super) fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    opt_arg(args, name).ok_or_else(|| anyhow!("missing string argument: {name}"))
}

pub(super) fn opt_arg<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

fn date(args: &Value, name: &str) -> Result<Option<NaiveDate>> {
    opt_arg(args, name)
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d"))
        .transpose()
        .map_err(|_| anyhow!("{name} must be YYYY-MM-DD"))
}

/// The fact to store or update, from the shared argument names, its `at` in `zone`.
fn fact(args: &Value, origin: Origin, zone: Tz) -> Result<Fact<'_>> {
    let valid = Validity {
        from: date(args, "valid_from")?,
        until: date(args, "valid_until")?,
    };
    let refs = match args.get("refs") {
        Some(value) if !value.is_null() => MemoryRef::parse_list(value)?,
        _ => Vec::new(),
    };
    let given = |name| opt_arg(args, name).map(str::trim).filter(|t| !t.is_empty());
    let kind = given("kind")
        .map(|kind| {
            kind.parse::<MemoryKind>()
                .ok()
                .filter(|kind| *kind != MemoryKind::Summary)
                .ok_or_else(|| anyhow!("kind must be one of {}", keeper_kinds().join(", ")))
        })
        .transpose()?;
    let kind = match kind {
        Some(kind) => Some(kind.on(&valid)),
        // Without days either, an update keeps the kind it has.
        None => valid.until.map(|_| MemoryKind::Plan),
    };
    Ok(Fact {
        content: arg(args, "content")?,
        category: None,
        source: MemorySource::User {},
        valid: (valid != Validity::default()).then_some(valid),
        origin: Some(origin),
        scope: None,
        at: given("at").map(|at| parse_at(at, zone)).transpose()?,
        kind,
        refs,
    })
}

/// The arguments of `store` and `update` that say what to keep, filtered by backend capabilities.
fn fact_properties(caps: MemoryCapabilities) -> Value {
    let mut props = json!({
        "content":{"type":"string","description":"One short self-contained sentence expressing one independently useful fact."}
    });
    if let Some(map) = props.as_object_mut() {
        if caps.temporal_validity {
            map.insert(
                "kind".to_owned(),
                json!({"type":"string","enum":keeper_kinds(),"description":"store and update: event for something that happened in the user's life, action for something Thingy did, plan for something ahead or with days, fact by default."}),
            );
            map.insert(
                "at".to_owned(),
                json!({"type":"string","description":"store and update: when it happened, in the user's local time, YYYY-MM-DD or YYYY-MM-DD HH. Always give it for an event; leave it out for now."}),
            );
            map.insert(
                "valid_from".to_owned(),
                json!({"type":"string","description":"YYYY-MM-DD the fact starts holding, for temporary facts like a trip."}),
            );
            map.insert(
                "valid_until".to_owned(),
                json!({"type":"string","description":"YYYY-MM-DD of the last day the fact holds. Leave out for lasting facts."}),
            );
        }
        if caps.structured_refs {
            map.insert("refs".to_owned(), MemoryRef::schema());
        }
    }
    props
}

fn tool_outcome(ctx: &ToolContext<'_>, result: Result<ToolResult>) -> Result<ToolResult> {
    match result {
        Ok(res) => Ok(res),
        Err(error)
            if error.downcast_ref::<UnsupportedMemoryOperation>().is_some()
                || error.downcast_ref::<MemoryBackendError>().is_some() =>
        {
            Ok(ToolResult::failure(ctx.tool_call_id, error.to_string()))
        }
        Err(error) => Err(error),
    }
}

pub(super) fn reply(ctx: &ToolContext<'_>, output: impl Into<String>) -> Result<ToolResult> {
    Ok(ToolResult::success(ctx.tool_call_id, output.into()))
}

#[async_trait]
impl Tool for MemoryTool {
    fn name(&self) -> &str {
        NAME
    }
    fn description(&self) -> &str {
        let caps = self.user.cached_memory_capabilities();
        if caps.reflect {
            return match self.writer.is_some() {
                true => HINDSIGHT_DESCRIPTION,
                false => HINDSIGHT_READ_DESCRIPTION,
            };
        }

        match (
            self.writer.is_some(),
            caps.in_place_update && caps.version_history,
        ) {
            (true, true) => {
                "The user's memories, including what Thingy did for them and when. `recall` searches them by \
                 meaning, best first; an empty query lists the most recent. With from and/or to it keeps \
                 only what happened or was planned for then, in the user's local time, so \"what did I do Tuesday at 3pm\" is \
                 from and to on that hour. Each result has an id, its kind (fact, preference, person, plan, \
                 event, action, decision), at (local date and hour it happened or was said), a source (user, \
                 or learned from a chat, email or slack), its last change date, days for temporary facts and plans (`over` once they have passed), a quote when known, the chat it came from \
                 (chat_read with chat and at shows what was said), email id when known, related refs (chats, emails with provider, MCP server records, apps, files, URLs), and a scope \
                 when it is about a machine, project or account. `store` remembers one short \
                 self-contained sentence for one independently useful fact, naming its subject; distinct \
                 facts belong in separate memories. Pass `refs` when it points to a specific email, MCP record, file, URL or chat. Identical text in the same scope is reused; \
                 give valid_from/valid_until for facts that hold for a while, like \
                 a trip, and kind `event` with `at` for something that happened, like \"met Ana yesterday\". Never store secrets. `update` replaces a memory's text by id with the full new \
                 sentence (days, kind, time and scope stay unless given) and keeps the earlier version, `forget` deletes one by id, and `history` \
                 lists its earlier versions, newest first, for when something changed."
            }
            (true, false) => {
                "The user's memories stored in Honcho. `recall` searches conclusions by meaning, best first; \
                 an empty query lists the most recent, optionally restricted by `scope` (`user`, `machine:<name>`, \
                 `project:<name>`, `account:<app>`). `store` saves one short self-contained sentence as a new \
                 conclusion in that scope (never store secrets), and `forget` deletes one by id. In-place `update`, \
                 version `history`, category filters, temporal date ranges, and structured `refs` are not supported \
                 on this backend: to replace a fact, `forget` the old id and `store` the new sentence."
            }
            (false, true) => {
                "The user's memories, read only. `recall` searches them by meaning, best first; an empty \
                 query lists the most recent; from and/or to (local YYYY-MM-DD or YYYY-MM-DD HH) keep only \
                 what happened or was planned for then. Each result has an id, its kind, at (local date and hour), a source, its last change date, days \
                 for temporary facts and plans (`over` once they have passed), the chat or email id it came from when known, related refs (chats, emails with provider, MCP server records, apps, files, URLs), and a scope when it is about a machine, project or account. \
                 `history` lists a memory's earlier versions by id, newest first."
            }
            (false, false) => {
                "The user's memories stored in Honcho, read only. `recall` searches conclusions by meaning, \
                 best first; an empty query lists the most recent, optionally restricted by `scope`."
            }
        }
    }
    fn parameters(&self) -> Value {
        let caps = self.user.cached_memory_capabilities();
        let allowed = self.actions(caps);
        let actions: Vec<&str> = allowed.iter().map(|a| a.as_ref()).collect();
        let mut properties = json!({
            "action": {"type": "string", "enum": actions},
            "query": {"type": "string", "maxLength": 1000, "description": "recall: what to look for. reflect: the question to answer, required."},
            "id": {"type": "string", "description": "The id recall gave."},
            "scope": {"type": "string", "description": format!("{SCOPE_HELP} For recall, only memories in that scope; leave out to search them all.")}
        });

        if let Some(map) = properties.as_object_mut() {
            if caps.categories {
                map.insert(
                    "category".to_owned(),
                    json!({"type": "string", "enum": MEMORY_CATEGORIES, "description": "recall: puts this category first."}),
                );
            }
            if caps.temporal_validity {
                map.insert(
                    "from".to_owned(),
                    json!({"type": "string", "description": "recall: only memories from this local date or date and hour on, YYYY-MM-DD or YYYY-MM-DD HH."}),
                );
                map.insert(
                    "to".to_owned(),
                    json!({"type": "string", "description": "recall: only memories up to and including this local date or date and hour."}),
                );
            }
            if self.writer.is_some()
                && let Some(fact) = fact_properties(caps).as_object()
            {
                map.extend(fact.clone());
            }
        }

        json!({"type": "object", "properties": properties, "required": ["action"], "additionalProperties": false})
    }
    fn humanize(&self, args: &Value) -> String {
        match action(args) {
            Ok(Action::Recall) => "Recalling memories",
            Ok(Action::Store) => "Remembering",
            Ok(Action::Update) => "Updating a memory",
            Ok(Action::Forget) => "Forgetting a memory",
            Ok(Action::History) => "Checking a memory's history",
            Ok(Action::Reflect) => "Reflecting on memories",
            Err(_) => "Checking memories",
        }
        .to_owned()
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let caps = match self.user.memory_capabilities().await {
            Ok(caps) => caps,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };
        let allowed = self.actions(caps);
        let action = match action(&ctx.args) {
            Ok(action) if allowed.contains(&action) => action,
            Ok(action)
                if self.writer.is_none()
                    && matches!(action, Action::Store | Action::Update | Action::Forget) =>
            {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("memory {} is not available here.", action.as_ref()),
                ));
            }
            Ok(action) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!(
                        "memory {} is not supported by the active memory backend.",
                        action.as_ref()
                    ),
                ));
            }
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };

        let result = match action {
            Action::Recall => self.recall(&ctx, caps).await,
            Action::Store => self.store(&ctx, self.writer(action)?, caps).await,
            Action::Update => self.update(&ctx, self.writer(action)?).await,
            Action::Forget => {
                self.writer(action)?;
                let id = arg(&ctx.args, "id")?;
                let forgotten = self.user.forget(id).await?;
                let text = if forgotten {
                    format!("Forgot memory {id}.")
                } else {
                    format!("No memory found with id {id}.")
                };
                reply(&ctx, text)
            }
            Action::History => self.history(&ctx).await,
            Action::Reflect => {
                let answer = self.user.reflect(arg(&ctx.args, "query")?).await?;
                reply(&ctx, answer)
            }
        };
        tool_outcome(&ctx, result)
    }
}

/// A `from` or `to` bound in the user's `zone`; a `to` date or hour counts whole.
pub(super) fn bound(
    args: &Value,
    name: &str,
    zone: Tz,
    end: bool,
) -> Result<Option<DateTime<Utc>>> {
    let Some(text) = opt_arg(args, name).map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let day_only = NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok();
    let at =
        parse_at(text, zone).map_err(|_| anyhow!("{name} must be YYYY-MM-DD or YYYY-MM-DD HH"))?;
    let at = match (end, day_only) {
        (false, _) => at,
        (true, true) => parse_at(
            &(NaiveDate::parse_from_str(text, "%Y-%m-%d")? + Duration::days(1)).to_string(),
            zone,
        )?,
        (true, false) => at + Duration::hours(1),
    };
    Ok(Some(at))
}

/// What a call with `args` changes, as a card says it; `None` for one that only reads.
pub(super) fn change(args: &Value) -> Option<&'static str> {
    match action(args).ok()? {
        Action::Store => Some("save a memory"),
        Action::Update => Some("change a memory"),
        Action::Forget => Some("delete a memory"),
        Action::Recall | Action::History | Action::Reflect => None,
    }
}

fn action(args: &Value) -> Result<Action> {
    let name = arg(args, "action")?;
    name.parse().map_err(|_| {
        anyhow!("unknown action {name:?}; use recall, store, update, forget, history or reflect")
    })
}

impl MemoryTool {
    async fn store(
        &self,
        ctx: &ToolContext<'_>,
        writer: &MemoryWriter,
        caps: MemoryCapabilities,
    ) -> Result<ToolResult> {
        if !caps.temporal_validity
            && (opt_arg(&ctx.args, "valid_from").is_some_and(|v| !v.trim().is_empty())
                || opt_arg(&ctx.args, "valid_until").is_some_and(|v| !v.trim().is_empty()))
        {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "valid_from and valid_until are not supported by the active memory backend.",
            ));
        }

        if !caps.structured_refs && ctx.args.get("refs").is_some_and(|v| !v.is_null()) {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "refs are not supported by the active memory backend.",
            ));
        }

        let names = ScopeNames::load(&self.user).await?;
        let zone = self.user.zone().await;
        let mut fact = match fact(&ctx.args, writer.origin(), zone) {
            Ok(fact) => fact,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };
        fact.scope = match names.arg(&ctx.args) {
            Ok(scope) => scope,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };
        let content = fact.content;
        let remembered = self.user.remember(fact).await?;
        let verb = if remembered.replaced {
            "Updated"
        } else {
            "Stored"
        };
        // The content lets the chat show what was remembered.
        reply(ctx, format!("{verb} memory {}: {content}", remembered.id))
    }

    async fn recall(&self, ctx: &ToolContext<'_>, caps: MemoryCapabilities) -> Result<ToolResult> {
        let query = opt_arg(&ctx.args, "query").unwrap_or_default();
        // An empty query is a request to see what Thingy knows.
        let limit = if query.trim().is_empty() { 100 } else { 30 };
        let category = opt_arg(&ctx.args, "category").filter(|c| !c.trim().is_empty());
        if !caps.categories && category.is_some() {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "category filtering is not supported by the active memory backend.",
            ));
        }

        let names = ScopeNames::load(&self.user).await?;
        let scope = match names.arg(&ctx.args) {
            Ok(scope) => scope,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };
        let scope = scope.as_ref();
        let zone = self.user.zone().await;
        let from = bound(&ctx.args, "from", zone, false)?;
        let to = bound(&ctx.args, "to", zone, true)?;

        if from.is_some() || to.is_some() {
            if !caps.temporal_validity {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    "temporal range recall (from/to) is not supported by the active memory backend.",
                ));
            }

            let mut hits = self.recall_between(query, scope, from, to).await?;
            hits.retain(|h| kept_before(h.changed, self.before));
            return self.recalled_hits(ctx, &hits, &names, zone);
        }

        let mut hits = self
            .user
            .search_all_memories(query, category, scope, limit)
            .await?;
        // The model may guess the wrong category, so other categories follow.
        if category.is_some() && hits.len() < limit {
            for hit in self
                .user
                .search_all_memories(query, None, scope, limit)
                .await?
            {
                if hits.len() == limit {
                    break;
                }

                if !hits.iter().any(|h| h.id == hit.id) {
                    hits.push(hit);
                }
            }
        }

        hits.retain(|h| kept_before(h.changed, self.before));

        self.recalled_hits(ctx, &hits, &names, zone)
    }

    fn recalled_hits(
        &self,
        ctx: &ToolContext<'_>,
        hits: &[Hit],
        names: &ScopeNames,
        zone: Tz,
    ) -> Result<ToolResult> {
        if let Some(recalled) = &self.recalled {
            recalled.record(hits);
        }

        reply(ctx, format_hits(hits, names, zone))
    }

    /// Memories from `from..to`, those matching `query` first, then the newest.
    async fn recall_between(
        &self,
        query: &str,
        scope: Option<&Scope>,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Result<Vec<Hit>> {
        const LIMIT: usize = 100;
        let from = from.unwrap_or(DateTime::UNIX_EPOCH);
        let to = to.unwrap_or_else(|| Utc::now() + Duration::days(366 * 100));
        let mut hits: Vec<Hit> = self
            .user
            .memories_between(from, to, LIMIT * 4)
            .await?
            .into_iter()
            .filter(|h| scope.is_none_or(|scope| h.scope == *scope))
            .collect();

        if !query.trim().is_empty() {
            let matching = self
                .user
                .search_all_memories(query, None, scope, LIMIT)
                .await?;
            let rank = |h: &Hit| {
                matching
                    .iter()
                    .position(|m| m.id == h.id)
                    .unwrap_or(usize::MAX)
            };
            // Stable, so memories the query misses keep newest first.
            hits.sort_by_key(rank);
        }

        hits.truncate(LIMIT);
        Ok(hits)
    }

    async fn update(&self, ctx: &ToolContext<'_>, writer: &MemoryWriter) -> Result<ToolResult> {
        let names = ScopeNames::load(&self.user).await?;
        let zone = self.user.zone().await;
        let mut fact = match fact(&ctx.args, writer.origin(), zone) {
            Ok(fact) => fact,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };
        fact.scope = match names.arg(&ctx.args) {
            Ok(scope) => scope,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };
        let content = fact.content;
        let id = arg(&ctx.args, "id")?;
        let updated = self.user.replace_memory_because(id, fact, None).await?;
        let text = match updated {
            Some(current) => format!("Updated memory {current}: {content}"),
            None => format!("No memory found with id {id}."),
        };
        reply(ctx, text)
    }

    async fn history(&self, ctx: &ToolContext<'_>) -> Result<ToolResult> {
        let history = self.user.memory_history(arg(&ctx.args, "id")?).await?;
        let zone = self.user.zone().await;
        let lines: Vec<String> = history
            .into_iter()
            .filter(|old| kept_before(old.row.changed_at(), self.before))
            .map(|old| {
                hit(old.row).history_markdown(zone, &old.superseded_at, old.forgotten.as_deref())
            })
            .collect();
        let text = if lines.is_empty() {
            "No earlier versions.".to_owned()
        } else {
            lines.join("\n")
        };
        reply(ctx, text)
    }
}

fn format_hits(hits: &[Hit], names: &ScopeNames, zone: Tz) -> String {
    if hits.is_empty() {
        return "No matching memories.".to_owned();
    }

    hits.iter()
        .map(|hit| hit.to_markdown(names.name(&hit.scope).as_deref(), zone))
        .collect::<Vec<_>>()
        .join("\n")
}
