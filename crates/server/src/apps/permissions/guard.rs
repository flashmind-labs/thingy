//! Wraps acting tools so a call asks first, runs or is refused by the app's level.

use super::{
    Approved, MAC_RULE, MAC_SAVE_RULE, Rules, ServerHint, ServerHints, ToolApp, ToolSlug,
    append_fields, approval_for, call_fields, call_title, describe_call,
    effects::{FolderNames, LIST_LABELS, mail_effect, needs_labels},
    group_fields, group_records, group_title, lookup, lookup_in, named_count, reads_by_hint,
    records,
    records::{chat_results, find_call, group_items, read_record},
    row, shown_arguments, shown_calls, warning, went_through,
};
use crate::{
    account::user::User,
    apps::{Acts, grants::RoutineGrants},
    invisible,
    protocol::{Approval, ApprovalDecision, HistoryEntry, PermissionLevel},
    store::{AppPermissionRow, ChatAllow},
    tools::{command_secrets::AllowFor, file, lasting},
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::{
    core::{CancellationToken, Conversation, ConversationEntry, EntryKind},
    types::{
        ToolCall,
        tool::{InterruptPayload, Tool, ToolContext, ToolResult},
    },
};
use serde_json::Value;
use std::{any::Any, collections::HashSet, sync::Arc, time::Duration};
use tokio::time::timeout;
use uuid::Uuid;

pub(super) struct Shared {
    rules: Rules,
    approved: Approved,
    /// The grants of the routine whose run this is, tried before asking.
    grants: Option<Arc<RoutineGrants>>,
    /// Asks the user while the run goes on, in place of stopping it.
    asker: Option<Arc<dyn Asker>>,
    /// Marks the cards of a run that a shared chat's text can speak through.
    marks: Option<Arc<lasting::Guard>>,
}

/// Asks the user about one call and waits for the answer while the run goes on, for an
/// agent a turn spawned: its calls are not in the chat, so they cannot stop the turn to ask.
#[async_trait]
pub(crate) trait Asker: Send + Sync {
    /// How the user answered `call_id`, a call of `tool` that `approval` shows; `Denied`
    /// when `cancel` fired first.
    async fn ask(
        &self,
        call_id: &str,
        tool: &str,
        approval: Approval,
        cancel: &CancellationToken,
    ) -> Asked;

    /// Shows `card` for `call_id` once the cards before it are answered, and returns the answer;
    /// `Denied` when `cancel` fired first.
    async fn answer(&self, call_id: &str, card: Card, cancel: &CancellationToken) -> CardAnswer;
}

/// A card that waits for the ones before it.
pub(crate) struct Card {
    /// What it shows; `None` when an answer on one before it covers the call.
    show: Box<dyn FnOnce() -> Option<Approval> + Send>,
    /// Notes the answer before the next card shows.
    answered: Box<dyn FnOnce(CardAnswer) + Send>,
}

impl Card {
    pub(crate) fn new(
        show: impl FnOnce() -> Option<Approval> + Send + 'static,
        answered: impl FnOnce(CardAnswer) + Send + 'static,
    ) -> Self {
        Self {
            show: Box::new(show),
            answered: Box::new(answered),
        }
    }

    /// Asks with `ask`, once it is this card's turn.
    pub(crate) async fn ask(self, ask: impl AsyncFnOnce(Approval) -> CardAnswer) -> CardAnswer {
        let Some(approval) = (self.show)() else {
            return CardAnswer::Covered;
        };
        let answer = ask(approval).await;
        (self.answered)(answer);
        answer
    }
}

/// A card for its call alone.
impl From<Approval> for Card {
    fn from(approval: Approval) -> Self {
        Self::new(|| Some(approval), |_| {})
    }
}

/// The user's answer on one card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardAnswer {
    /// Allowed, for as long as the button they picked says.
    Allowed {
        decision: ApprovalDecision,
        for_session: bool,
    },
    Denied,
    /// They sent a new message instead, which denies it.
    Skipped,
    /// None showed, as an answer on another card covers it.
    Covered,
}

/// How the user answered a call an [`Asker`] asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// Allowed, for as long as they said.
    Allowed(AllowFor),
    Denied,
    /// They sent a new message instead, which denies it.
    Skipped,
}

/// The app of `tool` and whether it acts; Composio tags only add asking, unless `over_hints`.
pub(super) fn classify(tool: &str, hinted: &HashSet<ToolSlug>) -> Option<(ToolApp, Acts)> {
    let (app, acts) = lookup(tool)?;
    let slug = ToolSlug::new(tool);
    let over_hints = matches!(&app, ToolApp::Catalog(catalog) if catalog
        .tools
        .iter()
        .any(|picked| picked.over_hints && picked.slug == slug.as_ref()));
    if hinted.contains(&slug) && !over_hints {
        return Some((app, Acts::Always));
    }

    Some((app, acts))
}

/// The catalog app of `tool` when no call of it can act.
pub(crate) fn read_tool_app(tool: &str, hinted: &HashSet<ToolSlug>) -> Option<&'static str> {
    match classify(tool, hinted)? {
        (ToolApp::Catalog(app), Acts::Never) => Some(app.slug),
        _ => None,
    }
}

/// Only the `tools` that never act, for a turn on untrusted text.
pub(crate) fn read_tools_only(
    tools: Vec<Arc<dyn Tool>>,
    hinted: &HashSet<ToolSlug>,
) -> Vec<Arc<dyn Tool>> {
    tools
        .into_iter()
        .filter(|tool| read_tool_app(tool.name(), hinted).is_some())
        .collect()
}

/// The `tools` of servers the user added that run with no card because their server says that
/// they only read. What such a tool reaches is known only to that server, so it can be any web
/// address. Not those of a server that the user set to never ask.
pub(crate) fn read_unasked(
    tools: &[Arc<dyn Tool>],
    rules: &Rules,
    hinted: &HashSet<ToolSlug>,
    said: &ServerHints,
) -> Vec<String> {
    let unasked = tools.iter().map(|tool| tool.name()).filter(|name| {
        classify(name, hinted).is_some_and(|(app, _)| {
            reads_by_hint(&app, &ToolSlug::new(name), said)
                && rules.level(app.as_ref()) != (PermissionLevel::Allow {})
        })
    });
    unasked.map(str::to_owned).collect()
}

/// Whether a call of app tool `tool` with `args` acts, whatever the user's rules allow;
/// `None` when `tool` is not an app tool.
pub(crate) fn app_call_acts(
    tool: &str,
    args: &Value,
    hinted: &HashSet<ToolSlug>,
    said: &ServerHints,
) -> Option<bool> {
    let (app, acts) = classify(tool, hinted)?;

    if reads_by_hint(&app, &ToolSlug::new(tool), said) {
        return Some(false);
    }

    Some(acts.on(args))
}

/// Whether `tool` is strictly read-only for live dashboard queries: either a catalog app
/// tool that never acts, or a tool outside the catalog that its server or Composio explicitly
/// marked read-only. Acting, conditional (`WhenMoving`), Mac, and unknown tools return `false`.
pub(crate) fn is_strictly_read_only(
    tool: &str,
    hinted: &HashSet<ToolSlug>,
    said: &ServerHints,
) -> bool {
    match classify(tool, hinted) {
        Some((ToolApp::Catalog(_), Acts::Never)) => true,
        Some((app, _)) => reads_by_hint(&app, &ToolSlug::new(tool), said),
        None => false,
    }
}

/// Puts the app tools under the user's rules; in a routine's run, `grants` may let an asking call through.
/// An added server's tool that `said` calls read only is left as it is, like any read.
pub(crate) fn guard(
    tools: Vec<Arc<dyn Tool>>,
    rules: Rules,
    approved: Approved,
    hinted: &HashSet<ToolSlug>,
    said: &ServerHints,
    grants: Option<Arc<RoutineGrants>>,
    marks: Option<Arc<lasting::Guard>>,
) -> Vec<Arc<dyn Tool>> {
    let shared = Shared {
        rules,
        approved,
        grants,
        asker: None,
        marks,
    };
    guard_with(tools, shared, hinted, said)
}

/// [`guard`] for a spawned agent: a call that would ask waits for `asker`'s answer instead
/// of stopping the run.
pub(crate) fn guard_asking(
    tools: Vec<Arc<dyn Tool>>,
    rules: Rules,
    hinted: &HashSet<ToolSlug>,
    said: &ServerHints,
    asker: Arc<dyn Asker>,
    marks: Arc<lasting::Guard>,
) -> Vec<Arc<dyn Tool>> {
    let shared = Shared {
        rules,
        approved: Approved::default(),
        grants: None,
        asker: Some(asker),
        marks: Some(marks),
    };
    guard_with(tools, shared, hinted, said)
}

fn guard_with(
    tools: Vec<Arc<dyn Tool>>,
    shared: Shared,
    hinted: &HashSet<ToolSlug>,
    said: &ServerHints,
) -> Vec<Arc<dyn Tool>> {
    let shared = Arc::new(shared);
    tools
        .into_iter()
        .filter_map(|tool| {
            let Some((mut app, acts)) =
                classify(tool.name(), hinted).filter(|(_, acts)| acts.can_act())
            else {
                return Some(tool);
            };
            let slug = ToolSlug::new(tool.name());

            if reads_by_hint(&app, &slug, said) {
                return Some(tool);
            }

            if let ToolApp::Added { destructive, .. } = &mut app {
                *destructive = said.get(&slug) == Some(&ServerHint::Destructive);
            }

            let level = shared.rules.level(app.as_ref());

            if level == (PermissionLevel::ReadOnly {}) {
                return None;
            }

            // The model only drafts in a send tool when it knows the user sees the call first.
            let description = if acts == Acts::Always
                && level == (PermissionLevel::Ask {})
                && !shared.rules.allows(app.as_ref(), slug.as_ref())
            {
                format!("{} {ASKS_FIRST}", tool.description())
            } else {
                tool.description().to_owned()
            };
            Some(Arc::new(Guarded {
                slug,
                description,
                tool,
                app,
                acts,
                shared: shared.clone(),
            }) as Arc<dyn Tool>)
        })
        .collect()
}

/// What the user's rules say about one call that acts.
#[derive(Debug)]
pub(crate) enum Check {
    Run,
    /// Not done, with the result the model reads.
    Refuse(String),
    /// Asks the user first, with this card.
    Ask(Approval),
}

/// What the rules say about `tool`, of `app`, acting with `args`.
pub(crate) fn check(rules: &Rules, app: &ToolApp, tool: &str, args: &Value) -> Check {
    match rules.level(app.as_ref()) {
        PermissionLevel::Allow {} => Check::Run,
        PermissionLevel::ReadOnly {} => Check::Refuse(format!(
            "{READ_ONLY} {} to read only. Tell them, and that they \
             can change it under Apps in Thingy's menu.",
            app.name()
        )),
        PermissionLevel::Ask {} if rules.allows(app.as_ref(), ToolSlug::new(tool).as_ref()) => {
            Check::Run
        }
        PermissionLevel::Ask {} => Check::Ask(approval_for(app, tool, args)),
    }
}

/// Added to the description of a tool that waits for the user's OK.
pub(crate) const ASKS_FIRST: &str = "Thingy shows the user this call, with its full arguments, \
     and it runs only once they allow it.";

pub(super) struct Guarded {
    tool: Arc<dyn Tool>,
    slug: ToolSlug,
    description: String,
    app: ToolApp,
    acts: Acts,
    shared: Arc<Shared>,
}

/// What a guarded call stops the run with; the session parks on it until the user answers.
#[derive(Debug)]
pub(crate) struct ApprovalPayload {
    pub(crate) approval: Approval,
}

impl InterruptPayload for ApprovalPayload {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn display_output(&self) -> String {
        "Waiting for the user's OK.".to_owned()
    }
}

/// The result recorded for a call the user denied.
pub(crate) const DENIED: &str = "Not done: the user denied it. Stop and say so briefly or \
     ask how to follow up. Do not try again unless they ask.";

/// The result recorded for a call left unanswered when the user wrote again.
pub(crate) const SKIPPED: &str = "Not done: the user sent a new message instead of answering.";

/// The result for a call left unanswered when a routine's turn took its card away.
pub(crate) const SUPERSEDED: &str = "Not done: a routine ran in this chat before the user \
     answered, and the question was dropped. Do not retry unless they ask.";

/// How the result of a call refused under read only starts.
pub(super) const READ_ONLY: &str = crate::protocol::node::tools::REFUSED;

/// Whether `output` says the user or their rules kept a call from running.
pub(crate) fn not_done(output: &str) -> bool {
    output == DENIED || output == SKIPPED || output.starts_with(READ_ONLY)
}

/// The last model turn's calls without a result: the one asking and those after it.
pub(crate) fn open_calls(conversation: &Conversation) -> Vec<ToolCall> {
    let entries = conversation.entries();
    let Some(at) = entries.iter().rposition(|entry| {
        matches!(&entry.kind, EntryKind::Assistant { tool_calls: Some(calls), .. } if !calls.is_empty())
    }) else {
        return Vec::new();
    };
    let EntryKind::Assistant {
        tool_calls: Some(calls),
        ..
    } = &entries[at].kind
    else {
        return Vec::new();
    };
    let answered: HashSet<&str> = entries[at + 1..]
        .iter()
        .filter_map(|entry| match &entry.kind {
            EntryKind::Tool { call_id, .. } => Some(call_id.as_str()),
            _ => None,
        })
        .collect();
    calls
        .iter()
        .filter(|call| !answered.contains(call.id.as_str()))
        .cloned()
        .collect()
}

/// The ID of the card of the open call `call` in `asking`, which the answer names. A model can
/// give a call an ID that an earlier one of the chat had: its card then has one of its own, so
/// an answer never counts for another card. `before` is what else the chat has.
pub(crate) fn card_id(asking: &Conversation, before: Option<&Conversation>, call: &str) -> String {
    let is_result = |entry: &ConversationEntry| matches!(&entry.kind, EntryKind::Tool { call_id, .. } if call_id == call);
    let mut entries = asking.entries().iter();
    let mut earlier = before.into_iter().flat_map(Conversation::entries);

    if !entries.any(is_result) && !earlier.any(is_result) {
        return call.to_owned();
    }

    let asked = asking.entries().iter().rev().find(|entry| {
        matches!(&entry.kind, EntryKind::Assistant { tool_calls: Some(calls), .. } if !calls.is_empty())
    });
    let at = asked.map_or(0, |entry| entry.timestamp.timestamp_millis());
    format!("{call}~{at}")
}

/// Records `output` as the result of every open call.
pub(crate) fn close_open_calls(conversation: &mut Conversation, output: &str) {
    for call in open_calls(conversation) {
        conversation.add(ConversationEntry::tool(&call.id, output));
    }
}

/// The open calls one answer to `answered` covers, in order: it and the other open calls of the
/// same app tool, which its card lists. The Mac's tools and tools outside the rules are
/// answered alone.
pub(crate) fn approval_group<'a>(open: &'a [ToolCall], answered: &str) -> Vec<&'a ToolCall> {
    let Some(call) = open.iter().find(|call| call.id == answered) else {
        return Vec::new();
    };
    let grouped = matches!(
        lookup(&call.name),
        Some((ToolApp::Catalog(_) | ToolApp::Added { .. }, _))
    );

    if !grouped {
        return vec![call];
    }

    let slug = ToolSlug::new(&call.name);
    open.iter()
        .filter(|other| ToolSlug::new(&other.name) == slug)
        .collect()
}

/// The card for the first open call, the one an answer resumes.
pub(crate) fn waiting_approval(
    conversation: &Conversation,
    is_project: bool,
) -> Option<HistoryEntry> {
    let open = open_calls(conversation);
    let call = open.first()?.clone();
    let (app, _) = lookup_in(&call.name, is_project)?;
    let group = approval_group(&open, &call.id);
    let names = FolderNames::from_results(&chat_results(conversation));
    let action = if group.len() > 1 {
        group_title(&app, &group, &names)
    } else {
        call_title(&app, &call.name, &call.arguments, &names)
    };
    let fields = match app {
        ToolApp::Mac => {
            let goal = crate::app::desktop::goal("", conversation);
            crate::tools::mac::approval_fields(&goal, &call.name, &call.arguments)
        }
        _ if group.len() > 1 => {
            group_fields(&app, &group, group_records(&group, conversation), &names)
        }
        _ => {
            let mut fields = call_fields(&app, &call.name, &call.arguments, &names);
            append_fields(&mut fields, records(&call, conversation));
            fields
        }
    };
    let arguments = match group.is_empty() {
        true => shown_arguments(&call.arguments),
        false => shown_calls(group.iter().map(|call| &call.arguments)),
    };
    Some(HistoryEntry::Approval {
        approval: Approval {
            app: app.name(),
            action,
            fields,
            arguments,
        },
        query_id: call.id,
    })
}

/// Fills in the card of the parked call `call_id`: what its records are or, when the reply
/// made several calls of its tool, each of them as an item, so one answer covers them all.
/// A call that labels or moves mail gets its plain title, naming the user's own labels and
/// folders from the chat or, for Gmail, a read of its labels.
pub(crate) async fn describe_parked(
    user: &User,
    approval: &mut Approval,
    call_id: &str,
    conversation: &Conversation,
) {
    let open = open_calls(conversation);
    let mut group = approval_group(&open, call_id);

    // Such a card is for its one call, also of an app's tool.
    if lasting::is_card(approval) {
        group.retain(|call| call.id == call_id);
    }

    if group.is_empty() {
        group = find_call(call_id, conversation).into_iter().collect();
    }

    // A card that shows its one call its own way keeps that.
    if group.len() > 1 || (!group.is_empty() && approval.arguments.is_empty()) {
        approval.arguments = shown_calls(group.iter().map(|call| &call.arguments));
    }

    let known = chat_results(conversation);
    let names = folder_names(user, &group, &known).await;

    if group.len() > 1
        && let Some((app, _)) = lookup(&group[0].name)
    {
        let named = group_items(user, &group, &known).await;
        approval.action = group_title(&app, &group, &names);
        approval.fields = group_fields(&app, &group, named, &names);
        return;
    }

    if let [call] = group.as_slice()
        && mail_effect(&call.name, &call.arguments, &names).is_some()
        && let Some((app, _)) = lookup(&call.name)
    {
        let title = call_title(&app, &call.name, &call.arguments, &names);

        match lasting::ending(approval) {
            // It has each argument already.
            Some(ending) => approval.action = format!("{}{ending}", invisible::shown(&title)),
            None => {
                approval.action = title;
                approval.fields = call_fields(&app, &call.name, &call.arguments, &names);
            }
        }
    }

    let mut records = describe_call(user, call_id, conversation).await;

    if lasting::is_card(approval) {
        for field in &mut records {
            field.value = invisible::shown(&field.value);
        }
    }

    append_fields(&mut approval.fields, records);
}

/// The names of labels and folders `known` results give, and Gmail's labels when a call of
/// `group` names one of the user's that they do not.
async fn folder_names(user: &User, group: &[&ToolCall], known: &[Value]) -> FolderNames {
    let mut names = FolderNames::from_results(known);

    if !group
        .iter()
        .any(|call| needs_labels(&call.name, &call.arguments, &names))
    {
        return names;
    }

    match read_record(user, LIST_LABELS, None, Default::default()).await {
        Ok(found) => names.extend(&[found]),
        Err(error) => log::debug!("approval: unable to read {LIST_LABELS}: {error:#}"),
    }

    names
}

/// [`allow_always`] in a chat that may be a project's.
pub(crate) async fn allow_always_in(user: &User, tool: &str, is_project: bool) -> Result<()> {
    let Some((app, slug)) = rule_of(tool, is_project) else {
        return Ok(());
    };
    if crate::protocol::desktop::is_local_mcp(app.as_ref()) {
        return user
            .desktops
            .allow_local_mcp_tool(user.id(), app.as_ref(), &slug.0)
            .await;
    }
    let rules = user.app_rules().await?;
    let mut rule = rules.0.get(app.as_ref()).cloned().unwrap_or_default();
    rule.allowed.insert(slug.0);
    let row = match app {
        ToolApp::Catalog(app) => row(app, rule.level, rule.allowed.into_iter().collect()),
        other => {
            let mut allowed: Vec<String> = rule.allowed.into_iter().collect();
            allowed.sort();
            AppPermissionRow {
                app: other.as_ref().to_owned(),
                level: rule.level,
                allowed,
            }
        }
    };
    user.save_app_permissions(&row).await
}

/// Stops asking for `tool` in `chat` only ("Allow in this chat").
pub(crate) async fn allow_in_chat(
    user: &User,
    chat: Uuid,
    tool: &str,
    is_project: bool,
) -> Result<()> {
    let Some((app, slug)) = rule_of(tool, is_project) else {
        return Ok(());
    };
    let allow = ChatAllow {
        app: app.as_ref().to_owned(),
        tool: slug.0,
    };
    user.allow_in_chat(chat, &allow).await
}

/// The app and action the rules keep for an answer about `tool`: the tool itself, for the
/// Mac's screen the one action covering all, and for a save on the Mac its own action.
pub(super) fn rule_of(tool: &str, is_project: bool) -> Option<(ToolApp, ToolSlug)> {
    if tool == file::NAME {
        return Some((ToolApp::Mac, ToolSlug::new(MAC_SAVE_RULE)));
    }

    let (app, _) = lookup_in(tool, is_project)?;
    let slug = match app {
        ToolApp::Mac => ToolSlug::new(MAC_RULE),
        _ => ToolSlug::new(tool),
    };
    Some((app, slug))
}

impl Guarded {
    /// Runs the tool, under its own time limit when the call has none.
    async fn run(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let (Some(_), Some(secs)) = (&self.shared.asker, self.tool.timeout_secs()) else {
            return self.tool.execute(ctx).await;
        };
        let call = ctx.tool_call_id;

        match timeout(Duration::from_secs(secs), self.tool.execute(ctx)).await {
            Ok(result) => result,
            Err(_) => Ok(ToolResult::failure(
                call,
                format!("Tool '{}' timed out after {secs}s", self.name()),
            )),
        }
    }
}

/// [`describe_parked`] for a call a script made, which no conversation holds.
pub(crate) async fn describe_scripted(user: &User, approval: &mut Approval, call: &ToolCall) {
    let mut alone = Conversation::new();
    alone.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![call.clone()],
        None,
    ));
    describe_parked(user, approval, &call.id, &alone).await;
}

/// Whether a yes for the chat or for good to a call of `tool` covers its later calls in the turn.
/// Not on the Mac's screen, where a risky step asks every time, nor for tools outside the rules.
pub(crate) fn remembers(tool: &str) -> bool {
    tool == file::NAME || matches!(lookup(tool), Some((app, _)) if !matches!(app, ToolApp::Mac))
}

#[async_trait]
impl Tool for Guarded {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        // A flag or label change on mail is not a call that asks.
        if !self.acts.on(&ctx.args) {
            return self.run(ctx).await;
        }

        match check(&self.shared.rules, &self.app, self.slug.as_ref(), &ctx.args) {
            Check::Run => self.run(ctx).await,
            Check::Refuse(reason) => Ok(ToolResult::success(ctx.tool_call_id, reason)),
            Check::Ask(_)
                if (self.shared.approved)
                    .take(self.name(), ctx.tool_call_id, &ctx.args)
                    .is_some() =>
            {
                self.tool.execute(ctx).await
            }
            Check::Ask(approval) => {
                if let Some(grants) = &self.shared.grants
                    && let Some(grant) = grants
                        .claim(self.slug.as_ref(), &ctx.args, ctx.tool_call_id)
                        .await
                {
                    let args = ctx.args.clone();
                    let result = self.tool.execute(ctx).await?;

                    if result.is_success() && went_through(&result.output()) {
                        grants.report(&grant, self.slug.as_ref(), &args);
                    }

                    return Ok(result);
                }

                let approval = match &self.shared.marks {
                    Some(marks) => {
                        let warning = warning(&self.app, &self.slug, &ctx.args);
                        marks.app_card(approval, warning, self.tool.as_ref(), &ctx.args)
                    }
                    None => approval,
                };

                if let Some(asker) = &self.shared.asker {
                    let cancel = ctx.cancel_token().clone();
                    let call = ctx.tool_call_id;
                    let output = match asker.ask(call, self.slug.as_ref(), approval, &cancel).await
                    {
                        Asked::Allowed(_) => return self.run(ctx).await,
                        Asked::Denied => DENIED,
                        Asked::Skipped => SKIPPED,
                    };

                    return Ok(ToolResult::success(call, output));
                }

                Ok(ToolResult::interrupt(
                    ctx.tool_call_id,
                    Arc::new(ApprovalPayload { approval }),
                ))
            }
        }
    }

    /// None when a card may wait inside the call: [`Guarded::run`] then times the tool alone.
    fn timeout_secs(&self) -> Option<u64> {
        match self.shared.asker {
            Some(_) => None,
            None => self.tool.timeout_secs(),
        }
    }

    fn max_output_bytes(&self) -> usize {
        self.tool.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.tool.max_output_lines()
    }

    /// "20 items" for a batch, which the chat shows after the tool's name.
    fn humanize(&self, args: &Value) -> String {
        match named_count(args) {
            Some(count) if count > 1 => format!("{count} items"),
            _ => self.tool.humanize(args),
        }
    }

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }
}
