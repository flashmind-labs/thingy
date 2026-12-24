//! Event triage: a small sub-agent reads each batch and decides once. Only an inform marked now
//! wakes the main agent; later ones wait. Every decision is logged for `recent_events`.
//! When triage fails, events that look urgent by kind wake the agent raw; the rest are dropped.

use super::{
    EventApp, gate,
    limit::{self, LimitedRun},
    pipeline::{self, Settings},
    routine,
};
use crate::agent::metering::{as_agent, for_job};
use crate::protocol::{AgentAction, AgentName};
use crate::{
    account::user::User,
    agent::subagents::{Decision, Failure, Kind, Spec},
    app::{App, TurnKind},
    apps::markdown,
    apps::permissions,
    config::RoleModel,
    routines::wake::{self, Event, Rule},
    store::{CreateRun, EventRow, EventState, NewTriage, TriageRow, UpdateRow},
    tools::recall_tool,
};
use anyhow::Result;
use chrono::{Duration as Days, Utc};
use flashmind::types::{AliasedModel, Model, Provider, ReasoningLevel, tool::Tool};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fmt::Write, sync::Arc, time::Duration};
use strum::{EnumString, IntoStaticStr};
use uuid::Uuid;

/// The triage agent and its limits.
pub(crate) const KIND: Kind = Kind {
    name: "event_triage",
    instructions: include_str!("../../../prompts/events/triage.md"),
    max_tokens: Some(60_000),
};

/// Informs older than this are no longer brought up.
const FOLD_WITHIN: Days = Days::days(2);
/// Most earlier informs folded into one wake.
const MAX_FOLDED: i64 = 10;
/// Most informs the apps list at once.
const MAX_UPDATES: i64 = 20;
/// Held events the triage agent is shown.
const MAX_HELD_SHOWN: i64 = 10;

/// What the triage agent decided about a batch, as the log keeps it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, EnumString, IntoStaticStr, strum::AsRefStr, strum::Display,
)]
#[strum(serialize_all = "snake_case")]
pub enum Verdict {
    Inform,
    Ignore,
    /// The run ended without a decision.
    Failed,
}

/// When the main agent should hear about an inform.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    EnumString,
    IntoStaticStr,
    Deserialize,
    strum::AsRefStr,
    strum::Display,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum Urgency {
    Now,
    Later,
}

/// The config's `[events]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsConfig {
    /// The triage agent's model; a cheap one fits.
    #[serde(default = "default_triage_model")]
    pub triage_model: RoleModel,
}

impl Default for EventsConfig {
    fn default() -> Self {
        Self {
            triage_model: default_triage_model(),
        }
    }
}

pub(crate) fn default_triage_model() -> RoleModel {
    RoleModel {
        model: Model {
            provider: Provider::OpenRouter,
            model: AliasedModel {
                name: "anthropic/claude-haiku-5.5".to_owned(),
                real_name: None,
            },
        },
        thinking: ReasoningLevel::Low,
    }
}

/// The triage agent's decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Triage {
    Inform {
        summary: String,
        why: String,
        urgency: Urgency,
        /// The event ids it covers.
        refs: Vec<i64>,
    },
    Ignore {
        reason: String,
    },
}

#[derive(Deserialize)]
struct InformArgs {
    summary: String,
    why: String,
    urgency: Urgency,
    #[serde(default)]
    refs: Vec<Value>,
}

#[derive(Deserialize)]
struct IgnoreArgs {
    reason: String,
}

/// An event id as models write it: `7`, `"7"` or `"#7"`.
fn event_ref(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64(),
        Value::String(text) => text
            .trim()
            .trim_start_matches(['[', '#'])
            .trim_end_matches(']')
            .parse()
            .ok(),
        _ => None,
    }
}

fn nonempty(text: String, what: &str) -> Result<String, String> {
    let text = text.trim().to_owned();

    if text.is_empty() {
        return Err(format!("{what} is empty"));
    }

    Ok(text)
}

/// `inform_thingy` and `ignore`.
pub(crate) fn decisions() -> Vec<Decision<Triage>> {
    vec![
        Decision {
            name: "inform_thingy",
            description: "Pass the events that matter on to Thingy, with a summary written to \
                the user. Ends your run.",
            parameters: || {
                json!({
                    "type": "object",
                    "properties": {
                        "summary": {"type": "string", "description": "What happened and what is asked of them, written to the user as \"you\", in two to four plain sentences."},
                        "why": {"type": "string", "description": "Why the user would want to know, in one line."},
                        "urgency": {"type": "string", "enum": ["now", "later"], "description": "now when it needs the user soon; later to bring it up next time."},
                        "refs": {"type": "array", "items": {"type": "integer"}, "description": "The [#id]s of the events the summary covers."}
                    },
                    "required": ["summary", "why", "urgency", "refs"],
                    "additionalProperties": false
                })
            },
            parse: |args| {
                let args: InformArgs =
                    serde_json::from_value(args.clone()).map_err(|error| error.to_string())?;
                Ok(Triage::Inform {
                    summary: nonempty(args.summary, "summary")?,
                    why: nonempty(args.why, "why")?,
                    urgency: args.urgency,
                    refs: args.refs.iter().filter_map(event_ref).collect(),
                })
            },
        },
        Decision {
            name: "ignore",
            description: "Nothing in these events deserves the user's attention. Ends your run.",
            parameters: || {
                json!({
                    "type": "object",
                    "properties": {"reason": {"type": "string", "description": "Why, in one line."}},
                    "required": ["reason"],
                    "additionalProperties": false
                })
            },
            parse: |args| {
                let args: IgnoreArgs =
                    serde_json::from_value(args.clone()).map_err(|error| error.to_string())?;
                Ok(Triage::Ignore {
                    reason: nonempty(args.reason, "reason")?,
                })
            },
        },
    ]
}

/// What a decision leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// Wake the main agent with the summary now.
    Wake,
    /// Keep it for the next wake or conversation.
    Defer,
    /// Only log it.
    Drop,
}

/// Where a decision goes, given whether the user has a wake left this hour.
pub(crate) fn route(triage: &Triage, wake_left: bool) -> Route {
    match triage {
        Triage::Inform {
            urgency: Urgency::Now,
            ..
        } if wake_left => Route::Wake,
        Triage::Inform { .. } => Route::Defer,
        Triage::Ignore { .. } => Route::Drop,
    }
}

/// The events of a failed triage that still wake the main agent.
pub(crate) fn urgent_looking(rows: &[EventRow]) -> Vec<EventRow> {
    rows.iter()
        .filter(|row| row.kind.looks_urgent())
        .cloned()
        .collect()
}

/// Triages `rows`, already moved to triaging, and acts on the decision as a sub-agent task.
/// The agent sees only what no routine took and one small model call found worth it.
pub(crate) async fn run(app: Arc<App>, user: Arc<User>, rows: Vec<EventRow>, settings: Settings) {
    let rows = routine::start(&app, &user, rows).await;
    let rows = match rows.is_empty() {
        true => rows,
        false => gate::worth_triage(&user, rows).await,
    };

    // No agent ran, so it does not count against the hourly limit.
    if rows.is_empty() {
        limit::give_back(&app, user.id(), LimitedRun::Triage).await;
        return;
    }

    let spec = spec(&app, &user, &rows, &settings.triage).await;
    let deciding = for_job(
        TurnKind::EventTriage.into(),
        app.subagents.run(user.id(), spec),
    );
    let decided = as_agent(AgentName::EventTriage, deciding).await;

    if let Err(error) = settle(&app, &user, &rows, decided, &settings).await {
        log::warn!("events: unable to settle a triage: {error:#}; user={user}");
        // Those it did not settle go to the next triage.
        let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();

        match user
            .move_events(&ids, EventState::Triaging, EventState::Pending, None)
            .await
        {
            Ok(0) => {}
            Ok(_) => app.events.mark_pending_now(user.id()),
            Err(error) => {
                log::warn!("events: unable to requeue a failed triage: {error:#}; user={user}")
            }
        }
    }
}

/// How long events sit in triage before the sweep assumes the run died.
pub(crate) const STALE_TRIAGE: Duration = Duration::from_secs(6 * 60);

/// Logs the decision and wakes, defers or drops as it says.
pub(crate) async fn settle(
    app: &Arc<App>,
    user: &Arc<User>,
    rows: &[EventRow],
    decided: Result<Triage, Failure>,
    settings: &Settings,
) -> Result<()> {
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let triage = match decided {
        Ok(triage) => triage,
        Err(failure) => return fall_back(app, user, rows, &failure, settings).await,
    };
    let (new, wanted_wake) = match &triage {
        Triage::Inform {
            summary,
            why,
            urgency,
            refs,
        } => {
            let refs: Vec<i64> = refs.iter().copied().filter(|id| ids.contains(id)).collect();
            let entry = NewTriage {
                verdict: Verdict::Inform,
                urgency: Some(*urgency),
                summary: Some(summary),
                reason: why,
                refs: &refs,
            };
            let id = user.log_triage(&entry, &ids).await?;
            user.note(
                AgentName::EventTriage,
                AgentAction::EventInformed,
                None,
                Some(summary),
            )
            .await;
            (id, *urgency == Urgency::Now)
        }
        Triage::Ignore { reason } => {
            let entry = NewTriage {
                verdict: Verdict::Ignore,
                urgency: None,
                summary: None,
                reason,
                refs: &[],
            };
            let id = user.log_triage(&entry, &ids).await?;
            user.note(
                AgentName::EventTriage,
                AgentAction::EventIgnored,
                None,
                Some(reason),
            )
            .await;
            (id, false)
        }
    };
    let wake_left = wanted_wake && limit::take(app, user.id(), LimitedRun::Wake).await;
    let routed = route(&triage, wake_left);
    log::info!(
        "events: triaged; user={user} triage_id={new} events={} route={routed:?}",
        ids.len()
    );

    if routed == Route::Wake {
        match wake_informed(app, user, rows).await {
            Ok(Woke::Started) => {}
            Ok(Woke::Busy(chat)) => {
                // Off the triage's path: the chat may be busy for a while.
                tokio::spawn(wake_once_free(
                    app.clone(),
                    user.clone(),
                    rows.to_vec(),
                    chat,
                ));
            }
            Ok(Woke::Nothing) => limit::give_back(app, user.id(), LimitedRun::Wake).await,
            Err(error) => {
                limit::give_back(app, user.id(), LimitedRun::Wake).await;
                return Err(error);
            }
        }
    }

    Ok(())
}

/// Logs a failed triage and passes its urgent-looking events on the old way.
async fn fall_back(
    app: &Arc<App>,
    user: &Arc<User>,
    rows: &[EventRow],
    failure: &Failure,
    settings: &Settings,
) -> Result<()> {
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let urgent = urgent_looking(rows);
    let reason = format!("triage {failure}");
    let refs: Vec<i64> = urgent.iter().map(|row| row.id).collect();
    let entry = NewTriage {
        verdict: Verdict::Failed,
        urgency: None,
        summary: None,
        reason: &reason,
        refs: &refs,
    };
    user.log_triage(&entry, &ids).await?;
    user.note(
        AgentName::EventTriage,
        AgentAction::TriageFailed,
        None,
        Some(&reason),
    )
    .await;
    log::warn!(
        "events: {reason}; user={user} events={} urgent_looking={}",
        ids.len(),
        urgent.len()
    );

    if urgent.is_empty() {
        return Ok(());
    }

    if !limit::take(app, user.id(), LimitedRun::Wake).await {
        log::warn!("events: no wake left for a failed triage; dropped; user={user}");
        return Ok(());
    }

    pipeline::wake_rows(
        app,
        user,
        &urgent,
        EventState::Triaged,
        Rule::Accounts,
        settings,
    )
    .await
    .map(drop)
}

/// What [`wake_informed`] did.
enum Woke {
    Started,
    Nothing,
    /// The chat that covers the mail thread has a run going.
    Busy(Uuid),
}

/// Waits for `chat` to be free, then wakes the main agent on what is still undelivered.
async fn wake_once_free(app: Arc<App>, user: Arc<User>, rows: Vec<EventRow>, mut chat: Uuid) {
    log::info!("events: a wake waits for its chat; user={user}");

    let woke = loop {
        if let Err(error) = app.wait_for_run(&user, chat).await {
            break Err(error);
        }

        match wake_informed(&app, &user, &rows).await {
            Ok(Woke::Busy(busy)) => chat = busy,
            woke => break woke,
        }
    };

    match woke {
        Ok(Woke::Started) => return,
        Ok(_) => {}
        Err(error) => log::warn!("events: unable to wake a busy chat: {error:#}; user={user}"),
    }

    limit::give_back(&app, user.id(), LimitedRun::Wake).await;
}

/// Wakes the main agent with every undelivered inform, newest first: in the chat that covers
/// the newest one's mail thread, else in a new one.
async fn wake_informed(app: &Arc<App>, user: &Arc<User>, rows: &[EventRow]) -> Result<Woke> {
    let informs = user
        .undelivered_informs(Utc::now() - FOLD_WITHIN, MAX_FOLDED)
        .await?;
    let Some(newest) = informs
        .iter()
        .rev()
        .find(|row| row.urgency == Some(Urgency::Now))
    else {
        return Ok(Woke::Nothing);
    };
    let earlier: Vec<&TriageRow> = informs.iter().filter(|row| row.id != newest.id).collect();
    let read_only = match user.app_rules().await {
        Ok(rules) => pipeline::apps_of(rows)
            .into_iter()
            .filter(|app| rules.read_only(app.as_ref()))
            .collect(),
        Err(error) => {
            log::warn!("events: unable to read app permissions: {error:#}; user={user}");
            Vec::new()
        }
    };
    let event = Event {
        label: pipeline::clipped(newest.summary.as_deref().unwrap_or("Account update")),
        description: describe_inform(newest, &earlier, rows, &read_only),
        data: Value::Null,
    };
    // Read by its refs: the inform can be from an earlier batch than `rows`.
    let threads = user
        .update_detail(newest.id)
        .await?
        .map(|detail| detail.mail_threads())
        .unwrap_or_default();
    let chat = match threads.first() {
        Some(thread) => user.mail_thread_chat(thread).await?,
        None => None,
    };
    let run = match (
        wake::wake_triaged(app, user, event, threads, chat).await?,
        chat,
    ) {
        (CreateRun::Created(run), _) => run,
        (CreateRun::Conflict, Some(chat)) => return Ok(Woke::Busy(chat)),
        _ => return Ok(Woke::Nothing),
    };
    let ids: Vec<i64> = informs.iter().map(|row| row.id).collect();
    user.mark_delivered(&ids, Some(&run.id)).await?;
    log::info!(
        "events: woke the agent on a triage; user={user} run_id={} informs={}",
        run.id,
        ids.len()
    );
    Ok(Woke::Started)
}

/// A triage wake's message: summary, reason, covered events with ids, and earlier informs.
pub(crate) fn describe_inform(
    inform: &TriageRow,
    earlier: &[&TriageRow],
    rows: &[EventRow],
    read_only: &[EventApp],
) -> String {
    let mut text = format!(
        "From your event triage agent, written to the user:\n{}\nWhy now: {}",
        inform.summary.as_deref().unwrap_or_default(),
        inform.reason
    );
    let covered: Vec<&EventRow> = rows
        .iter()
        .filter(|row| inform.refs.contains(&row.id))
        .collect();
    if !covered.is_empty() {
        text.push_str("\n\nThe events it covers:");

        for row in covered {
            pipeline::write_event(&mut text, row);
        }
    }

    if !earlier.is_empty() {
        text.push_str("\n\nEarlier, less urgent:");

        for row in earlier {
            let _ = write!(text, "\n- {}", row.summary.as_deref().unwrap_or_default());
        }
    }

    if !read_only.is_empty() {
        let names: Vec<&str> = read_only.iter().map(|app| app.name()).collect();
        let _ = write!(
            text,
            "\n\nThe user set {} to read only: offer nothing that would act there.",
            names.join(", ")
        );
    }

    text
}

/// Informs the user has not seen, newest first, for the Updates list.
pub async fn waiting_updates(user: &User) -> Result<Vec<UpdateRow>> {
    user.waiting_updates(Utc::now() - FOLD_WITHIN, MAX_UPDATES)
        .await
}

/// The triage run for `rows`: their apps' read tools, read-only `memory`, and user context.
async fn spec(app: &App, user: &Arc<User>, rows: &[EventRow], model: &RoleModel) -> Spec<Triage> {
    let model = &RoleModel {
        model: app
            .job_pick(TurnKind::EventTriage)
            .unwrap_or_else(|| model.model.clone()),
        thinking: app
            .thinking_pick(TurnKind::EventTriage)
            .unwrap_or(model.thinking),
    };

    Spec {
        kind: &KIND,
        model: model.clone(),
        routing: app.models.routing(&model.model).cloned(),
        tools: tools(user, rows).await,
        decisions: decisions(),
        task: pipeline::describe(rows, Rule::Accounts, &[]),
        context: Some(context(user).await),
        watch: None,
        // Only read tools: nothing it can call acts.
        gate: None,
    }
}

/// The read tools of the apps `rows` came from, and a read-only `memory`.
async fn tools(user: &Arc<User>, rows: &[EventRow]) -> Vec<Arc<dyn Tool>> {
    let apps: Vec<&str> = pipeline::apps_of(rows)
        .into_iter()
        .map(<&'static str>::from)
        .collect();
    let (composio, mcp) = tokio::join!(user.app_tools(), user.mcp_tools());
    let reads: Vec<Arc<dyn Tool>> = composio
        .tools
        .into_iter()
        .chain(mcp.tools)
        .filter(|tool| {
            permissions::read_tool_app(tool.name(), &composio.hinted)
                .is_some_and(|app| apps.contains(&app))
        })
        .collect();
    let mut tools = markdown::wrap(reads);
    tools.push(recall_tool(user));
    tools
}

/// Today's date, the user's topics, held events and memory profile.
async fn context(user: &User) -> String {
    let mut ctx = format!("Today is {}.\n", Utc::now().format("%A %Y-%m-%d %H:%M UTC"));

    match user.event_topics().await {
        Ok(topics) => {
            ctx.push_str("\nEvent topics the user chose (only topics that are on reach you):\n");

            for (topic, on) in topics.iter() {
                let state = if on { "on" } else { "off" };
                let _ = writeln!(ctx, "- {}: {state} ({})", topic.as_ref(), topic.describe());
            }
        }
        Err(error) => log::warn!("events: unable to read topics: {error:#}; user={user}"),
    }

    match user
        .events_in(EventState::Held, Duration::ZERO, MAX_HELD_SHOWN)
        .await
    {
        Ok(held) if !held.is_empty() => {
            ctx.push_str("\nEvents Thingy is holding for a later digest:\n");

            for row in held {
                let _ = writeln!(ctx, "- {}: {}", row.app.name(), row.summary);
            }
        }
        Ok(_) => {}
        Err(error) => log::warn!("events: unable to read held events: {error:#}; user={user}"),
    }

    match user.memory_profile().await {
        Ok(Some(profile)) => {
            let _ = write!(ctx, "\n{profile}");
        }
        Ok(None) => {}
        Err(error) => {
            log::warn!("events: unable to build the memory profile: {error}; user={user}")
        }
    }

    ctx
}

#[cfg(test)]
#[path = "../../tests/routines_events_triage.rs"]
mod tests;
