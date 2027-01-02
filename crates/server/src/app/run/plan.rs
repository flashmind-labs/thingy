//! Live mode's fast path: a spoken request from the Mac goes to the planner
//! (`agent::planner`), which drives the Mac line by line. A request that is
//! not about the screen, or a job too big for it, goes on to the full
//! assistant turn in `turn`.

use super::{
    super::{
        App, Message, TurnKind,
        desktop::{self, MacSession},
        learning::{Capture, drop_follow_ups},
    },
    STOPPED, languages_line,
};
use crate::{
    account::user::User,
    agent::live::LiveRun,
    agent::planner::{self, Ask, Brain, End, Show, Started, Step, fast::PickModel},
    agent::shared_chat::user_wrote,
    agent::steps::{self, TurnsByTime},
    protocol::{DeviceKind, Run, RunEvent, desktop::KeyPress},
    store::{FinishedTurn, Others, PicturesOf, RunStatus, SessionRef, TurnRecord},
};
use anyhow::Result;
use chrono::Utc;
use flashmind::{
    core::{Conversation, ConversationEntry, EntryKind},
    types::{ProviderPreferences, ToolCall},
};
use iroh::endpoint::Connection;
use std::{collections::HashSet, sync::Arc, time::SystemTime};
use uuid::Uuid;

/// Chat lines the planner reads before the request.
const EARLIER_LINES: usize = 8;
/// How much of each it reads.
const EARLIER_CHARS: usize = 300;

impl App {
    /// Runs a turn: through the planner when it takes it, else the full assistant.
    pub(in crate::app) async fn respond(
        self: &Arc<Self>,
        user: &Arc<User>,
        run: &Run,
        mut message: Message,
        live: &LiveRun,
    ) -> Result<()> {
        // Before any of the reply goes out.
        let repeats_shared = user
            .can_repeat(run, message.session_id, Others::Shared)
            .await?;

        if repeats_shared {
            self.store.note_read_shared(run).await?;
            live.tell_read_shared();
        }

        // The planner runs commands and acts on the Mac with no card, so where a shared chat can
        // speak the assistant takes the turn itself.
        let asks = repeats_shared || user.shared_from(message.session_id).await?.is_some();

        if let Some(connection) = self.planner_mac(user, &message).filter(|_| !asks) {
            match self
                .plan_turn(user, run, &message, live, connection)
                .await?
            {
                Planned::Saved => return Ok(()),
                Planned::Handed(note) => message.handed = note,
            }
        }

        self.execute(user, run, &message, live).await
    }

    /// Picks ahead the step `text` is on the user's Mac, while they pause
    /// before it is sent, for the planner turn that follows.
    pub fn expect_turn(&self, user: &User, text: String) {
        let screens = self.screens_of(user.id());

        if let (Some(model), Some(screens)) = (self.pick_model(user), screens)
            && self.voice.config().planner
        {
            planner::fast::expect(
                self.provider.clone(),
                model,
                user.id().to_owned(),
                text,
                &screens,
            );
        }
    }

    /// The fast model the planner asks first for a one-step request.
    fn pick_model(&self, user: &User) -> Option<PickModel> {
        let config = self.voice.config();
        let picks = config.fast_pick && self.provider_supports(user.id(), &config.pick_model);

        picks.then(|| PickModel {
            model: config.pick_model.clone(),
            routing: Some(ProviderPreferences {
                order: config.pick_providers.clone(),
                allow_fallbacks: Some(true),
                ..ProviderPreferences::default()
            }),
        })
    }

    /// The Mac a turn's planner drives, when it takes this message: said
    /// aloud on a linked Mac, with nothing attached, and not an answer.
    fn planner_mac(&self, user: &User, message: &Message) -> Option<Connection> {
        let takes = self.voice.config().planner
            && message.is_voice_turn()
            && message.voice.is_none()
            && message.origin == (DeviceKind::Desktop {})
            && message.images.is_empty()
            && message.files.is_empty();
        takes.then(|| self.screen_of(user.id())).flatten()
    }

    async fn plan_turn(
        self: &Arc<Self>,
        user: &Arc<User>,
        run: &Run,
        message: &Message,
        live: &LiveRun,
        connection: Connection,
    ) -> Result<Planned> {
        let chat = Uuid::parse_str(&run.session_id)?;
        let mut conversation = user
            .context(chat)
            .await?
            .map_or_else(Conversation::new, |context| context.conversation);
        // As in a full turn: the last reply's suggestions are not kept.
        drop_follow_ups(&mut conversation);
        let mut earlier = earlier(&conversation);
        let stopped = stopped_note(&conversation, Utc::now());
        earlier.extend(stopped.clone());
        let (languages, apps) = tokio::join!(user.spoken_languages(), user.connected_app_names());
        let languages = match languages {
            Ok(languages) => languages.map(|languages| languages_line(&languages)),
            Err(error) => {
                log::warn!("unable to read the user's languages: {error}; user={user}");
                None
            }
        };
        let model = self.model_for(user.id(), TurnKind::Voice);
        let brain = Brain {
            provider: self.provider.as_ref(),
            model: model.clone(),
            reasoning: self.voice.config().planner_thinking,
            user: user.id().to_owned(),
            routing: self.models.routing(&model).cloned(),
            pick: self.pick_model(user),
            sees_images: self.provider.capabilities(&model).await.images,
            runs_on_server: user.runs_on_server(),
        };
        let sees_images = brain.sees_images;
        let describer = self.describer(user, &model, sees_images);
        // Using the Mac asks no one: the user is right there, talking to it.
        let session = MacSession::new(connection, desktop::goal(&message.message, &conversation))
            .with_screens(self.screens_of(user.id()))
            .with_commands(self.runs_commands_of(user.id()));
        session.allow();
        let ask = Ask {
            message: &message.message,
            earlier: &earlier,
            languages: languages.as_deref(),
            screen: message.screen.as_ref(),
            closed_before: closed_a_tab(&conversation),
            apps: &apps,
        };
        let turn_started = Utc::now();
        let outcome = planner::plan(
            &brain,
            &session,
            describer.as_ref(),
            &LiveShow(live),
            &ask,
            &live.cancel,
        )
        .await;
        session.end().await;
        log::info!(
            "planner turn: {:?}, {} steps in {} ms, {} connected apps{}; run_id={}",
            outcome.end,
            outcome.steps.len(),
            (Utc::now() - turn_started).num_milliseconds(),
            apps.len(),
            outcome
                .routed
                .as_deref()
                .map(|why| format!(", routed to the apps: {why}"))
                .unwrap_or_default(),
            run.id
        );

        let nothing_done = outcome.steps.is_empty() && outcome.said.trim().is_empty();
        let (status, closing) = match &outcome.end {
            End::Task(goal) => {
                let notes = [
                    stopped,
                    task_note(&message.message, goal, outcome.routed.as_deref(), &apps),
                    handed_note(&outcome.steps),
                    steered_note(&outcome.steered),
                ];
                return Ok(Planned::Handed(join_notes(notes)));
            }
            // The model or the screen failed before anything happened: the full turn tries.
            End::Failed(_) | End::ModelFailed(_) if nothing_done => {
                return Ok(Planned::Handed(stopped));
            }
            End::Done => (RunStatus::Completed, None),
            End::MacStopped => (
                RunStatus::Completed,
                Some("You pressed Stop on the Mac, so Thingy stopped.".to_owned()),
            ),
            End::Cancelled => (self.stopped(), Some(STOPPED.to_owned())),
            // Only a broken link or model ends a turn early; it says which.
            End::Failed(_) => (
                RunStatus::Failed,
                Some("Thingy lost the link to your Mac, so it stopped here.".to_owned()),
            ),
            End::ModelFailed(_) => (
                RunStatus::Failed,
                Some("The model stopped answering, so Thingy stopped here.".to_owned()),
            ),
        };

        if let Some(closing) = &closing {
            let delta = if outcome.said.is_empty() {
                closing.clone()
            } else {
                format!(" {closing}")
            };
            live.push(RunEvent::TextDelta { delta });
        }

        conversation.add(ConversationEntry::user(message.message.clone()));
        // What the user said into the turn follows the request it changed.
        for said in &outcome.steered {
            conversation.add(ConversationEntry::user(said.clone()));
        }
        let failed = add_steps(&mut conversation, &outcome.steps);
        let reply = match closing {
            Some(closing) if outcome.said.trim().is_empty() => closing,
            Some(closing) => format!("{}\n\n{closing}", outcome.said.trim()),
            None if outcome.said.trim().is_empty() => "Done.".to_owned(),
            None => outcome.said.trim().to_owned(),
        };
        conversation.add(ConversationEntry::assistant(reply));

        let descriptions = live.tool_descriptions();
        // The memory keeper reads the steps and the closing line like a full turn's.
        let capture = (status == RunStatus::Completed).then(|| Capture {
            chat,
            conversation: conversation.clone(),
            started: turn_started,
            descriptions: descriptions.clone(),
            live: Vec::new(),
            repeats_shared: live.told_read_shared(),
        });
        let calls = steps::CallNotes {
            failed,
            descriptions,
            scripted: Default::default(),
            models: live.models_used(),
        };
        let mut turns = TurnsByTime::new();

        if let Some(asked) = conversation
            .entries()
            .iter()
            .find(|entry| entry.timestamp >= turn_started && entry.is_user())
        {
            turns.insert(
                asked.timestamp.timestamp_millis(),
                TurnRecord {
                    model: model.to_string(),
                    ..TurnRecord::default()
                },
            );
        }

        let saved = steps::steps(conversation.entries(), Some(turn_started), &calls, &turns);
        let turn = FinishedTurn {
            memories: &[],
            context: &conversation,
            prompt_tokens: None,
            steps: &saved.steps,
            bump: true,
            carried: TurnRecord::default(),
            thoughts: &saved.thoughts,
        };
        let finished = user.finish(run, Some(turn), status).await?;

        let session = SessionRef {
            user: user.id().to_owned(),
            id: chat,
        };

        if let Err(error) = self
            .store
            .init_memory_watermark(&session, turn_started)
            .await
        {
            log::warn!(
                "unable to set the memory watermark: {error:#}; run_id={}",
                run.id
            );
        }

        if let Some(capture) = capture {
            self.capture_memories(user, capture);
        }

        if let Some(opened) = finished.as_ref().and_then(|saved| saved.opened) {
            let of = PicturesOf {
                chat,
                message: opened,
            };

            match user.mark_spoken(of).await {
                Ok(()) => user.changed(&run.session_id),
                Err(error) => log::warn!(
                    "unable to mark the turn spoken: {error:#}; run_id={}",
                    run.id
                ),
            }
        }

        live.push(RunEvent::RunFinished {
            status: status.as_ref().to_owned(),
            updated_at: finished.map(|saved| SystemTime::from(saved.updated_at)),
        });
        Ok(Planned::Saved)
    }
}

/// What became of a message the planner took.
enum Planned {
    /// Its turn is saved and finished.
    Saved,
    /// It goes on to the full assistant, with what was already done on the Mac.
    Handed(Option<String>),
}

/// Shows the planner's work on the run's feed, as an assistant turn would.
struct LiveShow<'a>(&'a LiveRun);

impl Show for LiveShow<'_> {
    fn said(&self, words: &str) {
        self.0.push(RunEvent::TextDelta {
            delta: words.to_owned(),
        });
    }

    fn started(&self, step: &Started) {
        self.0.tool_started(
            Into::<&'static str>::into(step.tool).to_owned(),
            step.id.clone(),
            format!("On the Mac: {}", step.description),
            &step.args,
        );
    }

    fn ended(&self, step: &Step) {
        self.0.push(RunEvent::ToolResult {
            name: Into::<&'static str>::into(step.tool).to_owned(),
            call_id: step.id.clone(),
            output: step.output.clone(),
            success: step.success,
        });
    }

    fn steered(&self) -> bool {
        self.0.has_texts()
    }

    fn take_steers(&self) -> Vec<String> {
        // One with pictures or files waits for the full turn, or goes back to
        // the app as this one ends.
        self.0
            .take_texts()
            .into_iter()
            .map(|steer| {
                let text = steer.message.text.clone();
                steer.taken();
                text
            })
            .collect()
    }
}

/// Adds the steps as the Mac tools' calls and results, so the chat shows
/// them and later turns read them. Returns the calls that failed.
fn add_steps(conversation: &mut Conversation, steps: &[Step]) -> HashSet<String> {
    if steps.is_empty() {
        return HashSet::new();
    }

    let calls = steps
        .iter()
        .map(|step| ToolCall {
            id: step.id.clone(),
            name: Into::<&'static str>::into(step.tool).to_owned(),
            arguments: step.args.clone(),
        })
        .collect();
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "", calls, None,
    ));

    for step in steps {
        conversation.add(ConversationEntry::tool(&step.id, &step.output));
    }

    steps
        .iter()
        .filter(|step| !step.success)
        .map(|step| step.id.clone())
        .collect()
}

/// How the note on what the planner already did starts.
pub(super) const ALREADY_DID: &str =
    "Live mode already did this on the user's Mac for this request: ";

/// What the full assistant is told the planner already did.
fn handed_note(steps: &[Step]) -> Option<String> {
    if steps.is_empty() {
        return None;
    }

    let done: Vec<String> = steps
        .iter()
        .map(|step| {
            let tool: &'static str = step.tool.into();
            let outcome = if step.success { "done" } else { "failed" };
            format!("{tool} {} ({outcome})", step.args)
        })
        .collect();
    Some(format!("{ALREADY_DID}{}.", done.join("; ")))
}

/// How recent a stopped turn is for the next request to be read as
/// following it up.
const STOPPED_RECENT: chrono::TimeDelta = chrono::TimeDelta::minutes(2);

/// A note that the turn before was stopped by the user, just now, usually by
/// talking over it in live mode: the new words often correct it ("no, the
/// other one"), add to it ("also open Slack") or replace it.
fn stopped_note(conversation: &Conversation, now: chrono::DateTime<Utc>) -> Option<String> {
    let mut said = conversation
        .entries()
        .iter()
        .rev()
        .filter(|entry| entry.is_user() || entry.is_assistant())
        .filter(|entry| !entry.content().trim().is_empty());
    let last = said.next()?;
    let stopped = last.is_assistant()
        && last.content().trim_end().ends_with(STOPPED)
        && now - last.timestamp < STOPPED_RECENT;

    if !stopped {
        return None;
    }

    let asked = said
        .find(|entry| entry.is_user())
        .map(|entry| {
            entry
                .content()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|asked| !asked.is_empty())?;
    Some(format!(
        "Note: the user stopped their last request, \"{}\", before it finished, to say \
         this. What it did on the Mac is above. Read their words as correcting it, adding \
         to it or replacing it, and do not redo what is done.",
        crate::apps::permissions::shorten(&asked, EARLIER_CHARS)
    ))
}

/// What the full assistant is told of a request live mode handed on: the
/// job as the planner wrote it, when it differs from the user's words, and,
/// for one routed to the connected apps, to do it with their tools.
fn task_note(said: &str, goal: &str, routed: Option<&str>, apps: &[String]) -> Option<String> {
    let mut notes = Vec::new();
    let goal = goal.trim();

    if !goal.is_empty() && goal != said.trim() {
        notes.push(format!("Live mode handed this request on as: {goal}"));
    }

    if let Some(why) = routed {
        let apps = if apps.is_empty() {
            "your tools".to_owned()
        } else {
            format!("their tools ({})", apps.join(", "))
        };
        notes.push(format!(
            "Live mode sent this request to you because the user's connected apps or your \
             tools can do it ({why}). Do it with {apps}, not by operating the Mac, even when \
             that app is open on the screen. Read the earlier turns for what the request \
             refers to."
        ));
    }

    (!notes.is_empty()).then(|| notes.join("\n"))
}

/// What the user said into a turn that was then handed on, which the full
/// assistant follows as part of the request.
fn steered_note(steered: &[String]) -> Option<String> {
    (!steered.is_empty()).then(|| {
        format!(
            "While live mode worked, the user also said: {}",
            steered.join(" / ")
        )
    })
}

fn join_notes<const N: usize>(notes: [Option<String>; N]) -> Option<String> {
    let notes: Vec<String> = notes.into_iter().flatten().collect();
    (!notes.is_empty()).then(|| notes.join("\n"))
}

/// The chat's last few lines, oldest first, cut short. A shared chat it began as
/// is left out: the planner acts on the Mac.
fn earlier(conversation: &Conversation) -> Vec<String> {
    let mut lines: Vec<String> = conversation
        .entries()
        .iter()
        .rev()
        .filter(|entry| user_wrote(entry) || entry.is_assistant())
        .filter_map(|entry| {
            // Markup a model left in a reply would teach the planner to write it.
            let text = planner::lines::plain(entry.content());
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");

            if text.is_empty() {
                // What a turn did on the Mac, so "again" or "the other one" can follow it.
                return did(entry).map(|did| {
                    format!(
                        "Thingy did: {}",
                        crate::apps::permissions::shorten(&did, EARLIER_CHARS)
                    )
                });
            }

            let who = if entry.is_user() { "User" } else { "Thingy" };
            Some(format!(
                "{who}: {}",
                crate::apps::permissions::shorten(&text, EARLIER_CHARS)
            ))
        })
        .take(EARLIER_LINES)
        .collect();
    lines.reverse();
    lines
}

/// The calls an assistant entry made, as `name args` in order.
fn did(entry: &ConversationEntry) -> Option<String> {
    let EntryKind::Assistant {
        tool_calls: Some(calls),
        ..
    } = &entry.kind
    else {
        return None;
    };
    let calls: Vec<String> = calls
        .iter()
        .map(|call| format!("{} {}", call.name, call.arguments))
        .collect();
    (!calls.is_empty()).then(|| calls.join("; "))
}

/// Whether the turn before the request pressed `cmd+w`, closing a tab.
fn closed_a_tab(conversation: &Conversation) -> bool {
    conversation
        .entries()
        .iter()
        .rev()
        .take_while(|entry| !entry.is_user())
        .filter_map(|entry| match &entry.kind {
            EntryKind::Assistant {
                tool_calls: Some(calls),
                ..
            } => Some(calls),
            _ => None,
        })
        .flatten()
        .filter(|call| call.name == "mac_key")
        .filter_map(|call| {
            call.arguments
                .get("keys")?
                .as_str()?
                .parse::<KeyPress>()
                .ok()
        })
        .any(|press| planner::closes_tab(&press))
}
