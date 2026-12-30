//! Submitting a message to a user's chat, live runs and shutdown.

use super::{App, Draws, Message, STOPPING_WAIT, TurnKind, UserNotice, display_model_id};
use crate::agent::metering::{as_agent, for_job};
use crate::protocol::AgentName;
use crate::{
    account::user::User,
    agent::live::LiveRun,
    agent::metering::{Charge, charged_to},
    agent::titles,
    apps::permissions,
    protocol::{ChatPick, DeviceKind, Run, RunEvent},
    store::{CreateRun, RunStatus, Separator, SessionRef},
};
use anyhow::Result;
use flashmind::core::CancellationToken;
use futures::future::join_all;
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

/// How long a prompt that waits for its chat pauses while the last run there is being saved.
const BUSY_RETRY: Duration = Duration::from_secs(1);
/// How long shutdown waits for the listeners to store what they heard.
const LISTENERS_WAIT: Duration = Duration::from_secs(5);
/// How long shutdown waits for the users' Rayfish and Tailscale processes.
const NETWORKS_WAIT: Duration = Duration::from_secs(7);

impl App {
    pub async fn submit(self: &Arc<Self>, user: &Arc<User>, message: Message) -> Result<CreateRun> {
        // Serialize registration with cancellation so a newly created run can always be stopped.
        let runs = self.runs.lock().await;
        self.submit_locked(runs, user, message).await
    }

    /// Resumes chat `message.session_id` with `message`, the answer to its card `query_id`,
    /// while that card's call still waits; `None` when it does not. The check holds the runs
    /// lock, so a message sent at the same time either answers the call first, and this finds
    /// it closed, or meets the run this starts and is refused as busy.
    pub async fn submit_answer(
        self: &Arc<Self>,
        user: &Arc<User>,
        mut message: Message,
        query_id: &str,
    ) -> Result<Option<CreateRun>> {
        let runs = self.runs.lock().await;
        let Some(context) = user.context(message.session_id).await? else {
            return Ok(None);
        };
        let conversation = &context.conversation;
        let open = permissions::open_calls(conversation).into_iter().next();
        let Some(call) =
            open.filter(|call| permissions::card_id(conversation, None, &call.id) == query_id)
        else {
            return Ok(None);
        };

        if let Some(answer) = &mut message.answer {
            answer.call_id = call.id;
        }

        self.submit_locked(runs, user, message).await.map(Some)
    }

    pub(super) async fn submit_locked(
        self: &Arc<Self>,
        mut runs: tokio::sync::MutexGuard<'_, HashMap<String, Arc<LiveRun>>>,
        user: &Arc<User>,
        message: Message,
    ) -> Result<CreateRun> {
        // Checked under the runs lock, so `drain` counts every run started before it.
        if self.draining() {
            return Ok(CreateRun::Restarting);
        }

        let result = if message.is_prompt() {
            let pick = ChatPick {
                model: message.model.as_ref().map(display_model_id),
                thinking: message.thinking,
            };
            user.create_prompt_run_for_bot(
                message.session_id,
                &message.request(),
                &message.message,
                message.bot_id.as_deref(),
                &pick,
            )
            .await?
        } else if let Some(label) = message.scheduled.as_deref() {
            user.create_scheduled_run_for_bot(
                message.session_id,
                &message.request(),
                &message.message,
                Separator {
                    label,
                    read_shared: message.read_shared,
                },
                message.bot_id.as_deref(),
            )
            .await?
        } else if message.woken.is_some() {
            user.create_event_run_for_bot(
                message.session_id,
                &message.request(),
                &message.message,
                message.bot_id.as_deref(),
            )
            .await?
        } else {
            user.create_run_for_bot(
                message.session_id,
                &message.request(),
                &message.message,
                message.bot_id.as_deref(),
            )
            .await?
        };
        if let CreateRun::Created(run) = &result {
            let live = Arc::new(LiveRun::new(CancellationToken::new()));
            live.push(RunEvent::RunStarted {
                run_id: run.id.clone(),
                session_id: run.session_id.clone(),
            });

            if message.voice.is_some() {
                live.push(RunEvent::Transcript {
                    text: message.message.clone(),
                });
            }

            // Someone watches a chat turn, so it takes what they send from the start: while it
            // prepares, and while the calls an approval allowed run, the messages wait for
            // the model's first step.
            if message.cron_id.is_none() && message.woken.is_none() {
                live.open_steering();
            }

            runs.insert(run.id.clone(), live.clone());
            drop(runs);

            let (app, user, run) = (self.clone(), user.clone(), run.clone());
            let session = SessionRef {
                user: user.id().to_owned(),
                id: message.session_id,
            };
            // A woken chat is named after its event, and only if it is kept; a routine's
            // chat after the routine.
            match self.store.needs_first_title(&session).await {
                Ok(true) if message.woken.is_none() && message.cron_id.is_none() => {
                    let (app, text) = (self.clone(), message.message.clone());
                    tokio::spawn(async move {
                        let llm = app.llm_for(&session.user, TurnKind::Helpers);
                        let generator = app.generator_at(&session.user, &llm);

                        let naming = titles::name_first(&app.store, generator, &session, &text);
                        let naming = as_agent(AgentName::ChatTitler, naming);

                        if for_job(TurnKind::Helpers.into(), naming).await {
                            // Nobody listening just means no phone is online.
                            let _ = app
                                .notifications
                                .send(UserNotice::changed(&session.user, ""));
                        }
                    });
                }
                Ok(_) => {}
                Err(error) => log::warn!("unable to check title: {error}; run_id={}", run.id),
            }

            tokio::spawn(async move {
                // Its model calls count for the chat too, for its usage.
                let charge = match Uuid::parse_str(&run.session_id) {
                    Ok(chat) => Some(Charge::turn(chat, &run.id)),
                    Err(_) => None,
                };
                let is_cron = message.cron_id.is_some();
                let respond = app.respond(&user, &run, message, &live);
                // Boxed: the turn's future is too large to nest on the stack.
                let respond = as_agent(AgentName::ChatTurn, Box::pin(respond));
                let turn = async move {
                    match charge {
                        Some(charge) => charged_to(charge, respond).await,
                        None => respond.await,
                    }
                };

                if let Err(error) = turn.await {
                    log::error!("run failed: {error}; run_id={}", run.id);

                    if let Err(error) = user.finish(&run, None, RunStatus::Failed).await {
                        log::error!("unable to persist failure: {error}; run_id={}", run.id);
                    }

                    if is_cron
                        && let Err(err) = user
                            .record_cron_run_finish(
                                &run.id,
                                RunStatus::Failed.as_ref(),
                                false,
                                "Run failed before completion",
                            )
                            .await
                    {
                        log::warn!(
                            "unable to record failed cron run: {err:#}; run_id={}",
                            run.id
                        );
                    }

                    live.push(RunEvent::RunFinished {
                        status: RunStatus::Failed.as_ref().to_owned(),
                        updated_at: None,
                    });
                }

                // A turn that stopped before its model loop never took them: the app sends them
                // as a prompt.
                live.close_steering();
                app.runs.lock().await.remove(&run.id);
                live.done.cancel();
                // Node reports wait for the chat to be free.
                app.subagents.turn_ended();
            });
        }

        Ok(result)
    }

    /// Picks up the chat turns a restart or a crash cut off, carrying on from
    /// their saved history so calls that ran are not run again. Called on
    /// start, before the apps connect.
    pub async fn resume_cut_off(self: &Arc<Self>) -> Result<Vec<Run>> {
        let mut resumed = Vec::new();

        for cut in self.store.cut_off().await? {
            let Some(account) = self.store.account(&cut.user).await? else {
                continue;
            };

            if !self.may_sign_in(&account.id).await? {
                continue;
            }

            let user = self.user_for(&account);
            let message = Message {
                mentions: Vec::new(),
                session_id: cut.chat,
                request_id: Uuid::new_v4(),
                message: cut.message.clone(),
                bot_id: None,
                cron_id: None,
                scheduled: None,
                always_sent: false,
                woken: None,
                images: Vec::new(),
                files: Vec::new(),
                voice: None,
                spoken: false,
                answer: None,
                model: None,
                thinking: None,
                // Nobody holds a phone for it, so it gets no tools that act on one.
                origin: DeviceKind::Desktop {},
                platform: None,
                draws: Draws {
                    openui: false,
                    sources: true,
                    secrets: false,
                    choices: false,
                    browser: false,
                    trips: false,
                },
                handed: None,
                sight: None,
                screen: None,
                resumed: true,
                untrusted: false,
                read_shared: false,
            };

            match self.submit(&user, message).await {
                Ok(CreateRun::Created(run)) => {
                    if let Err(error) = self.store.picked_up(&cut, &run).await {
                        log::warn!("unable to record a pick-up: {error:#}; run_id={}", run.id);
                    }

                    log::info!(
                        "picked up a run a restart cut off; run_id={} from={}",
                        run.id,
                        cut.run
                    );
                    user.changed(&run.session_id);
                    resumed.push(run);
                }
                Ok(_) => log::info!(
                    "a cut off run's chat is busy, not picked up; run_id={}",
                    cut.run
                ),
                Err(error) => {
                    log::warn!(
                        "unable to pick up a cut off run: {error:#}; run_id={}",
                        cut.run
                    );
                }
            }
        }

        Ok(resumed)
    }

    /// The event feed of a run in progress, `None` once it has finished.
    pub async fn live(&self, id: &str) -> Option<Arc<LiveRun>> {
        self.runs.lock().await.get(id).cloned()
    }

    /// Waits for the run going on in `chat` to be saved, however long it takes. A run no
    /// longer live is being saved now, so it waits only [`BUSY_RETRY`].
    pub(crate) async fn wait_for_run(&self, user: &User, chat: Uuid) -> Result<()> {
        let live = match user.active_run(chat).await? {
            Some(run) => self.live(&run.id).await,
            None => None,
        };

        match live {
            Some(live) => live.done.cancelled().await,
            None => sleep(BUSY_RETRY).await,
        }

        Ok(())
    }

    /// Stops the run and returns once it is saved, so the next message can follow at once.
    pub async fn cancel(&self, id: &str) {
        if let Some(live) = self.live(id).await {
            live.close_steering();
            live.cancel.cancel();
            let _ = timeout(STOPPING_WAIT, live.done.cancelled()).await;
        }
    }

    /// Stops taking prompts and waits up to `limit` for the running turns
    /// to end, so a restart does not cut them off.
    pub async fn drain(&self, limit: Duration) {
        self.draining.store(true, Ordering::Relaxed);
        let running = self.runs.lock().await.len();

        if running == 0 {
            return;
        }

        log::info!("shutdown: waiting up to {limit:?} for {running} runs to end");
        let ended = timeout(limit, async {
            while !self.runs.lock().await.is_empty() {
                sleep(Duration::from_millis(250)).await;
            }
        })
        .await;

        if ended.is_err() {
            let left = self.runs.lock().await.len();
            log::warn!("shutdown: interrupting {left} runs still going");
        }
    }

    /// Whether the server stopped taking prompts because it is restarting.
    pub fn draining(&self) -> bool {
        self.draining.load(Ordering::Relaxed)
    }

    pub async fn shutdown(&self) {
        // Read by runs as they stop, so they end as interrupted, not cancelled.
        self.shutting_down.store(true, Ordering::Relaxed);
        // First, so what they heard is stored for the next start.
        self.listeners.stop(LISTENERS_WAIT).await;
        self.events.stop();
        self.watchers.stop();
        self.subagents.stop();

        for live in self.runs.lock().await.values() {
            live.close_steering();
            live.cancel.cancel();
        }

        let _ = timeout(Duration::from_secs(10), async {
            loop {
                if self.runs.lock().await.is_empty() {
                    break;
                }

                sleep(Duration::from_millis(25)).await;
            }
        })
        .await;

        // Their Rayfish and Tailscale processes end with them, so none keeps a folder locked.
        let users = self.users();
        users.iter().for_each(|user| user.stop());
        let ended = join_all(users.iter().map(|user| async {
            tokio::join!(
                user.networks.rayfish.ended(),
                user.networks.tailscale.ended()
            )
        }));

        if timeout(NETWORKS_WAIT, ended).await.is_err() {
            log::warn!("shutdown: Rayfish or Tailscale did not end in {NETWORKS_WAIT:?}");
        }
    }
}
