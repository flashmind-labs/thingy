//! One turn of the assistant: tools, context, the model loop and its checks.

use super::{
    super::{
        App, Message,
        agents::{self, ScriptCall, TurnScripts},
        context::{ContextInput, was_live},
        desktop::{self, MacSession},
        device::Parked,
        learning::{
            Capture, ServerCall, TurnScores, TurnState, add_server_calls, drop_follow_ups,
            drop_text_since, earlier_turns,
        },
        memory_context,
    },
    IDLE_TIMEOUT, LIVE_BLIND, MEMORY_RECALL_TIMEOUT, PickedIn, RESUMED, SCHEDULED_TASK_CHARS,
    TOOL_IDLE_TIMEOUT,
    attached::{self, Reader, Reading},
    failure_on, gave_up, keep_stopped, linked, mentions, prompt, recover, register_web_tools,
    steer::{self, Pass, Taken},
};
use crate::account::user::Recall;
use crate::agent::metering::{ForJob, Work, as_agent, for_job};
use crate::app::{TurnKind, terminals::ChatKey};
use crate::protocol::AgentName;
use crate::{
    account::user::User,
    agent::compaction,
    agent::followups,
    agent::gates,
    agent::images::{self, Described},
    agent::live::LiveRun,
    agent::shared_chat,
    agent::sources::ReplySources,
    agent::steps::{self, Scripted, TurnsByTime},
    agent::timing::{Output, TurnTimer},
    agent::tool_attachments,
    agent::tool_cost,
    apps::grants::{RequestGrantTool, RoutineGrants},
    apps::permissions::{self, ApprovalPayload, Approved, Rules},
    apps::shelf::{self, Group, Shelf},
    apps::{bound, kept, markdown},
    config::RoleModel,
    memory::memories::{self, Exchange, Turn, did},
    protocol::{ApprovalDecision, Run, RunEvent, SPAWN_AGENT, Usage, desktop::Request},
    routines::cron::{self, Sees},
    routines::events,
    routines::history::{self, Outcome, PastRun},
    routines::listeners,
    routines::waits,
    routines::wake,
    store::{
        BotRow, BotTool, FinishedTurn, Others, Outside, PicturesOf, RunStatus, SavedTurn,
        SessionRef, Step, StepBody, TurnRecord, kept_before,
    },
    tools::{
        self,
        command_secrets::AllowFor,
        lasting::{self, Guard, Sights, Speaks},
        mac::Mac,
        media::{self, Media, Meshy, SentPictures},
        search::WebAccess,
    },
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use flashmind::{
    core::{Agent, Conversation, ConversationEntry},
    types::{
        AgentEvent, AgentInput, ToolCall, ToolRegistry,
        tool::{Tool, ToolResult},
    },
};
use futures::{Stream, StreamExt};
use secrecy::ExposeSecret;
use std::{
    collections::{HashMap, HashSet},
    mem,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{
    sync::watch,
    time::{Instant, timeout, timeout_at},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

impl App {
    /// What text from outside has to do with `run`, saved with it for the run that answers its
    /// card.
    async fn outside_of(
        &self,
        user: &User,
        run: &Run,
        message: &Message,
    ) -> Result<Option<Outside>> {
        let woken = message.woken.as_ref();
        let outside = if woken.is_some_and(|woken| woken.rule.untrusted()) {
            Outside::Event
        } else if message.untrusted {
            Outside::Routine
        } else if let Some(routine) = message.cron_id.as_deref() {
            let chat = Uuid::parse_str(&run.session_id)?;

            // One that starts from scratch sees nothing of the chat.
            if user.starts_fresh(routine).await?
                || !user.can_repeat(run, chat, Others::Outside).await?
            {
                return Ok(None);
            }

            Outside::Seen
        } else {
            return self.store.outside(run).await;
        };

        self.store.note_outside(run, outside).await?;
        Ok(Some(outside))
    }

    pub(in crate::app) async fn execute(
        self: &Arc<Self>,
        user: &Arc<User>,
        run: &Run,
        message: &Message,
        live: &LiveRun,
    ) -> Result<()> {
        let cancel = &live.cancel;
        let is_cron = message.cron_id.is_some();
        let background = message.is_background();
        let mut timer = TurnTimer::start();
        // An answer, or a pick-up after a restart, carries on the turn before
        // it from its saved history instead of starting one.
        let resuming = message.answer.is_some() || message.resumed;

        if !background && !resuming {
            user.forget_used_starter(&message.message);
        }

        let chat = Uuid::parse_str(&run.session_id)?;
        let bot: Option<BotRow> = user.chat_bot(chat).await?;

        if let Some(requested) = &message.bot_id
            && bot.as_ref().is_none_or(|bound| bound.id != *requested)
        {
            bail!("The requested bot does not own this chat.");
        }

        let bot_model = bot
            .as_ref()
            .and_then(|b| b.model.as_deref())
            .and_then(|id| self.models.find(id))
            .cloned();
        let answer = message.answer.as_ref();
        // Spoken turns, and turns resuming one, run on the fast voice model.
        let kind = self
            .turn_kind(user, chat, message.is_voice_turn(), resuming)
            .await;
        // An event wake runs on the event triage pick; a routine runs as a turn of its chat.
        let kind = match kind {
            TurnKind::Chat if message.woken.is_some() => TurnKind::EventTriage,
            kind => kind,
        };
        let resumed = if resuming {
            self.resumed_turn(user, chat).await
        } else {
            None
        };

        // The agents of the turn a restart cut off, claimed before anything can stop this run,
        // so a second restart finds them here.
        let handed = match message.resumed {
            true => user.claim_subagents(run).await.unwrap_or_else(|error| {
                log::warn!("unable to resume agents: {error:#}; run_id={}", run.id);
                Vec::new()
            }),
            false => Vec::new(),
        };

        let outside = self.outside_of(user, run, message).await?;
        // A turn on text that anyone can send only reads: below, no app tool that acts.
        let untrusted = matches!(outside, Some(Outside::Event | Outside::Routine));

        // Whose text can speak through the turn from its start.
        let shared_from = shared_from(user, chat).await?;
        let read_shared = self.store.has_read_shared(run).await?;
        // An answer on the card of a call that asks each time counts for that call alone.
        let asks_each_time = |tool: &str| {
            Speaks::of(shared_from.is_some(), read_shared, outside)
                .any(|speaks| speaks.asks_for(tool))
        };

        // The user's Mac, when one is linked now and they let the assistant use it.
        // External event wakes stay off the Mac; user-created routines may use Mac
        // commands and files (not screen control) within the user's Mac access settings.
        // Live mode only watches, so nothing in such a turn, or one that carries it on after
        // an approval or a restart, reaches the Mac.
        let watches = message.sight.is_some()
            || (resuming
                && user
                    .context(chat)
                    .await?
                    .is_some_and(|context| was_live(&context.conversation)));
        let linked_mac = (!untrusted && !watches)
            .then(|| self.mac_of(user.id()))
            .flatten()
            .filter(|mac| mac.access.any());
        // Each group's tools come only with the user's leave: the screen's (only on
        // interactive turns so background routines never take over the screen), and the
        // commands' and files'.
        let screen = (!background)
            .then(|| {
                linked_mac
                    .as_ref()
                    .filter(|mac| mac.access.screen)
                    .map(|mac| mac.connection.clone())
            })
            .flatten();
        let commands = linked_mac
            .as_ref()
            .filter(|mac| mac.access.commands)
            .map(|mac| mac.connection.clone());
        let desktop = linked_mac.as_ref().map(|mac| mac.connection.clone());
        let desktop_linked = screen.is_some();
        // A routine sees its chat, unless its run holds outside text or it starts each run from
        // scratch. An answer goes on from the saved history as it is.
        let own_routine = message
            .cron_id
            .as_deref()
            .filter(|_| answer.is_none() && !message.untrusted);
        let starts_fresh = match own_routine {
            Some(routine) => user.starts_fresh(routine).await?,
            None => false,
        };
        let sees = match message.untrusted || starts_fresh {
            true => Sees::NoteOnly,
            false => Sees::Chat,
        };
        let chat_pick = match is_cron && !resuming {
            true => user.chat_pick(chat).await?,
            false => None,
        };
        let chat_model = chat_pick
            .as_ref()
            .and_then(|pick| pick.model.as_deref())
            .and_then(|id| {
                super::super::openrouter_model(id)
                    .ok()
                    .or_else(|| self.models.find(id).cloned())
            });
        let chat_thinking = chat_pick.and_then(|pick| pick.thinking);
        let model = if kind == TurnKind::Voice {
            self.model_for(user.id(), TurnKind::Voice)
        } else {
            message
                .model
                .clone()
                .or_else(|| chat_model.clone())
                .or_else(|| resumed.as_ref().map(|turn| turn.model.clone()))
                .or(bot_model)
                .unwrap_or_else(|| self.model_for(user.id(), kind))
        };

        if message.sight.is_some() && !self.provider.capabilities(&model).await.images {
            live.push(RunEvent::Error {
                message: LIVE_BLIND.to_owned(),
            });
            bail!(LIVE_BLIND);
        }

        // A chat whose compaction after its last turn did not happen, or whose model
        // now has a smaller window, is compacted before the prompt is built. The context
        // is read after, as a compaction already under way is waited for.
        cancel
            .run_until_cancelled(self.compact_if_over(user, chat, &model))
            .await;
        // The model runs on the context, which may be compacted. The apps
        // read the turn's steps, saved as messages when it ends.
        let stored_context = user.context(chat).await?;
        let mut conversation =
            stored_context.map_or_else(Conversation::new, |context| context.conversation);
        drop_follow_ups(&mut conversation);

        if let Some(routine) = own_routine {
            history::shrink(&mut conversation, routine);
        }

        // Such a run goes without the chat's history; its turn joins the context once it ends.
        let chat_context = (is_cron && answer.is_none() && sees == Sees::NoteOnly)
            .then(|| mem::replace(&mut conversation, Conversation::new()));

        // Calls of the last model turn still without a result: the session
        // stopped on the first one to ask the user.
        let open = permissions::open_calls(&conversation);
        // What the run works on when it is a routine's, or finishes a call of one that needs it.
        let of_routine = |call: &ToolCall| {
            matches!(call.name.as_str(), waits::WAIT_FOR_USER | cron::END_ROUTINE)
        };
        let work = match is_cron || open.iter().any(of_routine) {
            true => waits::work_of(self, run, message).await?,
            false => None,
        };
        let routine = work.as_ref().map(|work| work.routine);

        let thinking = message
            .thinking
            .or(chat_thinking)
            .or_else(|| resumed.as_ref().and_then(|turn| turn.thinking))
            .unwrap_or_else(|| self.thinking_for(user.id(), kind));
        // Where the model was picked, named when it fails.
        let picked =
            if message.model.as_ref() == Some(&model) || chat_model.as_ref() == Some(&model) {
                Some(PickedIn::Chat)
            } else {
                self.job_pick(user.id(), kind)
                    .filter(|pick| *pick == model)
                    .map(|_| PickedIn::Settings)
            };

        let cache_session = match chat_context.is_some() {
            true => flashmind::types::SessionId::try_from(run.id.clone())
                .unwrap_or_else(|_| chat.into()),
            false => chat.into(),
        };
        let mut llm = self
            .llm
            .with_model(model.clone())
            .with_user(user.id())
            .with_reasoning(thinking)
            .with_session_id(cache_session);
        if let Some(routing) = self.models.routing(&model) {
            llm.provider_preferences = Some(routing.clone());
        }

        let timezone = user.get_timezone().await.ok();
        let web = self.web_access(user).await;
        let _ = user.memory_provider().await;
        let tool_memories = tools::memory::Recalled::default();
        let mut registry = tools::registry(
            self.clone(),
            run,
            user,
            tools::Caller {
                bot_id: bot.as_ref().map(|bot| bot.id.as_str()),
                recalled: tool_memories.clone(),
                timezone: timezone.as_deref(),
                origin: message.origin,
                draws: message.draws,
                transitous: self.tools.transitous.clone(),
            },
        );

        let allow_builtin = |tool: BotTool| bot.as_ref().is_none_or(|b| b.has_builtin(tool));

        if let Some(bot) = &bot {
            registry.remove("memory");
            if bot.has_builtin(BotTool::Memory) {
                registry.register(tools::recall_tool(user));
            }
            if !untrusted && !background {
                registry.register(Arc::new(tools::bots::BotMemoryTool {
                    user: user.clone(),
                    bot_id: bot.id.clone(),
                }));
            }
            if !bot.has_builtin(BotTool::Routines) {
                cron::remove_changing_tools(&mut registry);
                registry.remove("cron_list");
                registry.remove("save_place");
                registry.remove("list_places");
                registry.remove("delete_place");
            }
            if !bot.has_builtin(BotTool::Charts) {
                registry.remove("show");
                registry.remove(tools::STOCK_QUOTE);
            }
        }

        if is_cron {
            cron::remove_changing_tools(&mut registry);
        }

        // A watch ends itself once it has told the user; the digest is always sent and never
        // ends. An answer's run gets the tool only to finish the call that asked.
        if !message.always_sent
            && (is_cron || open.iter().any(|call| call.name == cron::END_ROUTINE))
            && let Some(routine) = routine
        {
            registry.register(Arc::new(cron::EndRoutineTool::new(
                self.store.clone(),
                user.id(),
                routine,
            )));
        }

        if allow_builtin(BotTool::Web) {
            self.register_server_tools(&mut registry, user, chat, &web, desktop_linked);
            if !allow_builtin(BotTool::Charts) {
                registry.remove("get_route");
            }
        } else if allow_builtin(BotTool::Charts)
            && let Some(transitous) = &self.tools.transitous
        {
            registry.register(Arc::new(tools::GetRouteTool {
                user: user.clone(),
                transitous: transitous.clone(),
                chat,
            }));
        }
        if message.draws.trips && allow_builtin(BotTool::Charts) {
            registry.register(Arc::new(tools::ShowRouteTool {
                transitous: self.tools.transitous.clone(),
            }));
        }

        // Outside text does not change routines: a routine's run is trusted, so one made here would act on the text.
        if untrusted {
            cron::remove_changing_tools(&mut registry);
            registry.register(Arc::new(tools::dashboards::SaveDashboardTool {
                user: user.clone(),
                chat: Some(chat),
                pages: false,
            }));
        }

        if message
            .woken
            .as_ref()
            .is_some_and(|woken| woken.rule == wake::Rule::Accounts)
        {
            registry.register(Arc::new(events::tools::HoldEventsTool {
                user: user.clone(),
            }));
        }

        if allow_builtin(BotTool::Files) {
            registry.register(Arc::new(tools::SendImageTool));
        }
        let notify = Arc::new(AtomicBool::new(message.always_sent));

        if background {
            registry.register(Arc::new(tools::NotifyUserTool {
                notify: notify.clone(),
            }));
        }

        // A card of the guard, which counts for its one call.
        let is_alone = match answer {
            Some(answer) => {
                let why = self.store.card_field(chat, &answer.card, lasting::WHY);
                why.await?.is_some()
            }
            None => false,
        };
        let lasts = |call: &&ToolCall| !is_alone && !asks_each_time(&call.name);
        let saved = answer
            .filter(|answer| answer.decision == (ApprovalDecision::Always {}))
            .and_then(|answer| open.iter().find(|call| call.id == answer.call_id))
            .filter(lasts)
            .map(|call| call.name.clone());
        // Allow in this chat saves the same action for this chat only.
        let for_chat = answer
            .filter(|answer| answer.for_session && answer.decision == (ApprovalDecision::Allow {}))
            .and_then(|answer| open.iter().find(|call| call.id == answer.call_id))
            .filter(lasts)
            .map(|call| call.name.clone());

        // The calls an answer covers: the one asked about and the other calls of its tool its
        // card listed. Allowed, they run without asking again; denied, none of them runs.
        let mut covered = answer
            .map(|answer| permissions::approval_group(&open, &answer.call_id))
            .unwrap_or_default();

        if is_alone {
            covered.retain(|call| answer.is_some_and(|answer| call.id == answer.call_id));
        }

        let answered: HashSet<String> = covered.iter().map(|call| call.id.clone()).collect();
        let allowed = answer.is_some_and(|answer| answer.decision != (ApprovalDecision::Deny {}));
        // The user's secrets for commands: tool results hide their values, should one come back.
        let vault = Arc::new(tools::command_secrets::Vault::load(self, user).await);
        let approved = Approved::new(vault.clone());

        // Their names and hosts, with or without a way to run commands. A turn on untrusted
        // text learns none, and a custom bot only when it may run commands.
        let secret_list: Option<Arc<dyn Tool>> = (!untrusted && allow_builtin(BotTool::Shell))
            .then(|| {
                Arc::new(tools::command_secrets::ListSecretsTool {
                    vault: vault.clone(),
                }) as _
            });

        if let Some(tool) = &secret_list {
            registry.register(tool.clone());
        }

        if let Some(answer) = answer.filter(|_| allowed) {
            let device = self.store.card_field(chat, &answer.card, lasting::WHERE);
            let device = device.await?;

            for call in covered {
                let lasts = match lasts(&call) {
                    true => AllowFor::of(answer.decision, answer.for_session),
                    false => AllowFor::Once,
                };
                approved.add(call.clone(), lasts, device.clone());
            }
        }

        // A routine's run may act without asking where a grant of the
        // routine lets the call through.
        let routine_grants = message
            .cron_id
            .as_deref()
            .filter(|_| is_cron && answer.is_none())
            .and_then(|id| id.parse::<Uuid>().ok())
            .map(|routine| Arc::new(RoutineGrants::new(user.clone(), routine, &run.id, chat)));

        let allowed_apps: Option<HashSet<String>> =
            bot.as_ref().map(|b| b.apps.iter().cloned().collect());
        let allowed_mcps: Option<HashSet<String>> = bot
            .as_ref()
            .map(|b| b.mcp_servers.iter().cloned().collect());
        let loading = async {
            tokio::join!(
                user.app_tools_for(allowed_apps.as_ref()),
                user.mcp_tools_for(allowed_apps.as_ref(), allowed_mcps.as_ref()),
                user.apps()
            )
        };
        let Some((composio, mcp, apps)) = cancel.run_until_cancelled(loading).await else {
            return self.stopped_early(user, run, message, live, None).await;
        };
        // Persist any approval decision after loading app tools so dynamically
        // connected Composio toolkits are registered in `permissions::lookup`.
        if let Some(slug) = saved
            && let Err(error) = permissions::allow_always_in(user, &slug, false).await
        {
            log::warn!(
                "permissions: unable to save; run_id={} error={error:#}",
                run.id
            );
        }
        if let Some(slug) = for_chat
            && let Err(error) = permissions::allow_in_chat(user, chat, &slug, false).await
        {
            log::warn!(
                "permissions: unable to allow for the chat; run_id={} error={error:#}",
                run.id
            );
        }
        let mut rules = user.app_rules().await.unwrap_or_else(|error| {
            log::warn!("permissions: unable to load, asking for everything: {error:#}");
            Rules::default()
        });

        match user.chat_allows(chat).await {
            Ok(allows) => rules.allow_in_chat(allows),
            Err(error) => {
                log::warn!("permissions: unable to load the chat's allows: {error:#}");
            }
        }

        // Connecting an app only opens a sign-in the user completes, so it
        // runs without asking; a turn with nobody watching or a custom bot never gets it.
        if bot.is_none() && !background && !untrusted {
            registry.register(Arc::new(tools::ConnectAppTool {
                user: user.clone(),
                desktop: desktop.clone(),
            }));
            // A skill from a link asks every time, outside the rules.
            registry.register(Arc::new(tools::InstallSkillTool {
                store: self.store.clone(),
                owner: user.skill_owner(),
                approved: approved.clone(),
                folders: user
                    .runs_on_server()
                    .then(|| tools::skill_folder::ROOT.into()),
            }));
        }

        // Thingy manages custom bots; custom bots stay focused on their own scope.
        if bot.is_none() {
            registry.register(Arc::new(tools::bots::ListBotsTool { user: user.clone() }));

            if !background && !untrusted {
                registry.register(Arc::new(tools::bots::CreateBotTool {
                    app: self.clone(),
                    user: user.clone(),
                }));
                registry.register(Arc::new(tools::bots::UpdateBotTool {
                    app: self.clone(),
                    user: user.clone(),
                }));
                registry.register(Arc::new(tools::bots::DeleteBotTool { user: user.clone() }));
            }
        }

        // Adding or removing an MCP server asks every time, outside the rules, so a turn
        // nobody watches or a custom bot never gets them; one on untrusted text gets them only to refuse.
        if bot.is_none() {
            registry.register(Arc::new(tools::mcp_servers::ListMcpServersTool {
                user: user.clone(),
            }));
            if !background {
                registry.register(Arc::new(tools::mcp_servers::AddMcpServerTool {
                    user: user.clone(),
                    desktop: desktop.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::mcp_servers::SetMcpProxyTool {
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::mcp_servers::SetMcpComputerTool {
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::mcp_servers::RestartMcpServerTool {
                    user: user.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::mcp_servers::SetMcpServerIconTool {
                    user: user.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::mcp_servers::RemoveMcpServerTool {
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));

                // Only a server that can run them offers to deploy servers.
                if user.hosting.is_some() {
                    registry.register(Arc::new(tools::mcp_servers::DeployMcpServerTool {
                        user: user.clone(),
                        approved: approved.clone(),
                        untrusted,
                    }));
                    registry.register(Arc::new(tools::mcp_servers::McpServerLogsTool {
                        user: user.clone(),
                    }));
                }
            }
        }

        // Event listeners sign in as the user, so custom bots get none.
        if bot.is_none() {
            registry.register(Arc::new(listeners::tools::ListListenersTool {
                app: self.clone(),
                user: user.clone(),
            }));

            if !background {
                registry.register(Arc::new(listeners::tools::PreviewListenerTool {
                    app: self.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(listeners::tools::CreateListenerTool {
                    app: self.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(listeners::tools::UpdateListenerTool {
                    app: self.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(listeners::tools::DeleteListenerTool {
                    app: self.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
            }
        }

        // Inbound webhooks: listing and verifying are free; creating, updating,
        // deleting and setting the server public URL ask every time and are
        // unavailable on background or untrusted turns.
        if allow_builtin(BotTool::Webhooks) {
            registry.register(Arc::new(tools::webhooks::ListWebhooksTool {
                app: self.clone(),
                user: user.clone(),
            }));
            registry.register(Arc::new(tools::webhooks::VerifyPublicUrlTool {
                app: self.clone(),
            }));
            registry.register(Arc::new(tools::app_triggers::ListAppTriggersTool {
                user: user.clone(),
            }));
            if !background {
                registry.register(Arc::new(tools::webhooks::CreateWebhookTool {
                    app: self.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::webhooks::UpdateWebhookTool {
                    app: self.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::webhooks::DeleteWebhookTool {
                    app: self.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::app_triggers::CreateAppTriggerTool {
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                registry.register(Arc::new(tools::app_triggers::DeleteAppTriggerTool {
                    user: user.clone(),
                    approved: approved.clone(),
                    untrusted,
                }));
                // The address is the whole server's, so members do not change it.
                if bot.is_none() && !user.is_member() {
                    registry.register(Arc::new(tools::webhooks::SetPublicUrlTool {
                        app: self.clone(),
                        user: user.clone(),
                        approved: approved.clone(),
                        untrusted,
                    }));
                }
            }
        }

        // A question with answers to click waits for the user, so a turn nobody
        // watches never gets it.
        if !background {
            registry.register(Arc::new(tools::ask_user::AskUserTool {
                app: self.clone(),
                user: user.id().to_owned(),
                run_id: run.id.clone(),
                session_id: run.session_id.clone(),
                cards: message.draws.choices,
            }));
        }

        let mut sights = Sights::default();
        // The browser on the server is signed in as the user, so a turn on
        // untrusted text gets none, and one nobody watches only reads.
        if allow_builtin(BotTool::Shell)
            && !untrusted
            && let Some(browser) = self.browser_of(user, &run.session_id)
        {
            let can_sign_in = (message.draws.browser && message.draws.choices)
                || (!background && desktop.is_some());
            let sign_in = can_sign_in.then(|| tools::browser::SignIn {
                app: self.clone(),
                user: user.id().to_owned(),
                run_id: run.id.clone(),
                session_id: run.session_id.clone(),
            });
            sights.browser = Some(tools::browser::register(
                &mut registry,
                &browser,
                !background,
                sign_in,
            ));
        }

        // Command sessions keep running between calls for this chat, on the server
        // and on a Mac that lets Thingy run commands; a turn nobody watches, or one
        // on untrusted text, gets none.
        let owner = ChatKey {
            user: user.id().to_owned(),
            chat,
        };
        // No card waits any more: this turn answers it, or goes on without an answer.
        self.terminals().release(&owner);
        let sessions = (allow_builtin(BotTool::Shell) && !background && !untrusted)
            .then(|| tools::sessions::Place {
                app: self.clone(),
                owner: owner.clone(),
                server: user.runs_on_server(),
                mac: commands
                    .clone()
                    .filter(|_| permissions::mac_free(&rules).is_some()),
            })
            .filter(tools::sessions::Place::any);

        if let Some(place) = &sessions {
            registry.register(Arc::new(tools::sessions::CommandSessionTool {
                place: place.clone(),
            }));
            // Only an app that shows secret cards, or a connected computer, gets to ask for a secret.
            if message.draws.secrets || desktop.is_some() {
                registry.register(Arc::new(tools::sessions::AskSecretTool {
                    place: place.clone(),
                    run_id: run.id.clone(),
                }));
            }
            tools::sessions::stop_on_cancel(place.clone(), live.cancel.clone(), live.done.clone());
        }

        // The devices commands and files work on: the server, and the Mac as the user lets
        // Thingy use it. Commands and saves run without asking, so a turn on untrusted text
        // only reads, and a Mac kept to reading only reads too.
        let server = match (user.runs_on_server(), untrusted) {
            _ if user.is_member() => tools::ServerAccess::Closed,
            (false, _) => tools::ServerAccess::Off,
            (true, true) => tools::ServerAccess::Untrusted,
            (true, false) => tools::ServerAccess::Runs,
        };
        let mac_name = linked_mac.as_ref().and_then(|mac| mac.name.clone());
        let mac_access = match (&desktop, commands.clone()) {
            _ if untrusted => tools::MacAccess::Untrusted,
            (None, _) => tools::MacAccess::NotConnected,
            (Some(_), None) => tools::MacAccess::FilesOff,
            (Some(_), Some(link)) if permissions::mac_free(&rules).is_none() => {
                tools::MacAccess::Reads {
                    link,
                    acting: tools::devices::READ_ONLY,
                }
            }
            (Some(_), Some(link)) => tools::MacAccess::Full(link),
        };
        let devices = Arc::new(tools::Devices {
            server,
            workspace: tools::server_shell::WORKSPACE.into(),
            mac_name: mac_name.clone(),
            mac: mac_access,
        });

        // Commands on the server or the Mac use the user's secrets; on the Mac they reach the
        // server's proxy through the desktop link. A turn someone watches shows a card on a
        // secret's first use; so do the turn's agents. A routine's run uses only those the
        // user allowed before.
        let runs_somewhere =
            server == tools::ServerAccess::Runs || matches!(devices.mac, tools::MacAccess::Full(_));
        let secrets_offered = !untrusted && runs_somewhere && !vault.is_empty();
        let command_secrets = match secrets_offered {
            true => {
                let secrets = tools::command_secrets::CommandSecrets::new(
                    self.clone(),
                    user.clone(),
                    chat,
                    vault.clone(),
                )
                .await;
                Some(Arc::new(secrets))
            }
            false => None,
        };

        let runs_commands = allow_builtin(BotTool::Shell)
            && !untrusted
            && (matches!(
                server,
                tools::ServerAccess::Runs | tools::ServerAccess::Untrusted
            ) || desktop.is_some());

        if runs_commands {
            let mut run_command =
                tools::RunCommandTool::new(devices.clone(), approved.clone(), sessions.clone());

            if let Some(secrets) = &command_secrets {
                run_command = run_command.with_secrets(secrets.clone(), !background);
            }

            registry.register(Arc::new(run_command));
        }

        let saves_free = permissions::mac_saves_free(&rules);
        let sees_images = self.provider.capabilities(&model).await.images;
        let describer = self.describer(user, &model, sees_images);
        if allow_builtin(BotTool::Files) {
            if self.store.has_embedders() {
                tools::documents::register(
                    &mut registry,
                    user,
                    chat,
                    devices.clone(),
                    describer.clone(),
                    message.files.clone(),
                );
            }

            registry.register(Arc::new(tools::ReadFileTool::new(
                user.clone(),
                chat,
                devices.clone(),
                describer.clone(),
            )));
            // Saving a file on the Mac asks, until the user allows saves in this chat or always.
            let send_file = tools::SendFileTool::new(
                user.clone(),
                chat,
                devices.clone(),
                approved.clone(),
                saves_free,
            );
            registry.register(Arc::new(send_file.opening_pages(!untrusted)));
        }
        // Media costs the owner money, so a turn on untrusted text makes none.
        let sent_pictures = SentPictures::default();
        sent_pictures.sent(&message.images);

        let mut meshy_group = None;

        if allow_builtin(BotTool::Files) && !untrusted {
            let media = Media {
                user: user.clone(),
                chat,
                services: self.media_services(user),
                sent: sent_pictures.clone(),
                voices: self.openrouter_voices(),
                vision: Some(self.vision_context(user, kind, &model)),
            };
            let services = media::register(&mut registry, media, !background, approved.clone());
            live.offer_media(services);

            // Its card needs someone to answer it.
            if let Some(client) = self.meshy(user).filter(|_| !background) {
                let meshy = Meshy {
                    user: user.clone(),
                    chat,
                    sent: sent_pictures.clone(),
                    client,
                    approved: approved.clone(),
                    owner: self.is_owner(user).await.unwrap_or(false),
                    stop: cancel.clone(),
                };

                match media::register_meshy(&mut registry, meshy) {
                    Ok(group) => meshy_group = Some(group),
                    Err(error) => log::error!("could not offer Meshy's tools: {error:#}"),
                }
            }
        }

        // What needs the Mac waits for it. Bots without commands and files never use it.
        // An answer's run gets it only to finish the call that asked.
        let may_wait = !untrusted
            && (allow_builtin(BotTool::Shell) || allow_builtin(BotTool::Files))
            && (is_cron || open.iter().any(|call| call.name == waits::WAIT_FOR_USER));
        let work = work.filter(|_| may_wait);
        let leaves_work = work.is_some();

        if let Some(work) = work {
            registry.register(Arc::new(waits::WaitForUserTool {
                app: self.clone(),
                user: user.clone(),
                run: run.clone(),
                chat,
                work,
                answered: answer.is_some(),
                mac: commands.clone(),
            }));
        }

        // One session per turn. The Mac's tools run without asking unless the user set them to
        // ask; then the first such action asks once.
        // A page the user links is read from their Chrome before the first model call.
        let chrome = screen
            .clone()
            .filter(|_| !resuming && allow_builtin(BotTool::Screen));
        let chat_files = kept::ChatFiles {
            user: user.clone(),
            chat,
        };
        // `None` when the user keeps the Mac to reading.
        let free = permissions::mac_free(&rules);
        let act = free.is_some();
        let mac = match screen.filter(|_| allow_builtin(BotTool::Screen)) {
            Some(connection) => {
                let goal = desktop::goal(&message.message, &conversation);
                let sees_images = self.provider.capabilities(&model).await.images;
                let mac = Arc::new(Mac {
                    session: MacSession::new(connection, goal),
                    files: Some(chat_files.clone()),
                    approved: approved.clone(),
                    describer: self.describer(user, &model, sees_images),
                    free: free.unwrap_or_default(),
                    told_chrome_setting: Default::default(),
                    seen: Default::default(),
                    looks: Default::default(),
                    risks_allowed: Default::default(),
                });
                tools::mac::register(&mut registry, &mac, act);
                sights.mac = Some(mac.clone());
                Some(mac)
            }
            None => None,
        };

        let guard = Arc::new(Guard {
            store: self.store.clone(),
            user: user.clone(),
            run: run.clone(),
            live: self.live(&run.id),
            approved: approved.clone(),
            devices: devices.clone(),
            sessions: sessions.clone(),
            vault: vault.clone(),
            sights,
            routine,
            shared_chat: shared_from.is_some(),
            outside,
            read: AtomicBool::new(read_shared),
        });

        let mut said = mcp.said;
        said.extend(composio.said);
        let app_tools: Vec<_> = composio.tools.into_iter().chain(mcp.tools).collect();
        let webhook_turn = message
            .woken
            .as_ref()
            .is_some_and(|woken| woken.rule == wake::Rule::Webhook);
        let app_tools = if webhook_turn {
            // Webhook turns are untrusted, but may read through added MCP servers
            // whose tools are marked read-only (e.g., verifying a webhook against its source).
            app_tools
                .into_iter()
                .filter(|tool| {
                    permissions::is_strictly_read_only(tool.name(), &composio.hinted, &said)
                })
                .collect()
        } else if untrusted {
            permissions::read_tools_only(app_tools, &composio.hinted)
        } else {
            app_tools
        };
        let app_tools = kept::wrap(markdown::wrap(app_tools), &chat_files);
        // Each agent keeps to its own few app calls at a time, as a turn does.
        let agent_app_tools = app_tools.clone();
        let tools = bound::wrap(app_tools);
        // Agents the turn spawns get its app tools under the same rules, and what reads.
        // A turn nobody watches, or one on untrusted text, spawns none.
        let toolkit = (!background && !untrusted).then(|| {
            let mut plain: Vec<Arc<dyn Tool>> = vec![
                tools::time_tool(),
                Arc::new(tools::SendImageTool),
                Arc::new(tools::ReadFileTool::new(
                    user.clone(),
                    chat,
                    devices.clone(),
                    describer.clone(),
                )),
            ];

            if allow_builtin(BotTool::Memory) {
                plain.push(tools::recall_tool(user));
            }

            if let Some(search) = &web.search {
                plain.push(search.clone());
            }

            plain.extend(secret_list.clone());

            // An agent reads no secret typed into the chat's sessions either.
            let plain = tools::sessions::scrub_tools(plain, self, &owner, &vault);
            let mut agent_app_tools =
                tools::sessions::scrub_tools(agent_app_tools, self, &owner, &vault);

            for name in [media::LOCATE, media::EDIT, "x_search"] {
                if let Some(tool) = registry.get(name).cloned() {
                    agent_app_tools.push(tool);
                }
            }

            agents::Toolkit {
                approved: approved.clone(),
                app_tools: agent_app_tools,
                groups: composio
                    .groups
                    .iter()
                    .chain(&mcp.groups)
                    .cloned()
                    .chain(shelf::built_in_groups())
                    .collect(),
                devices: devices.clone(),
                guard: guard.clone(),
                commands: runs_commands,
                secrets: command_secrets.clone(),
                saves_free,
                owner: owner.clone(),
                vault: vault.clone(),
                rules: rules.clone(),
                hinted: composio.hinted.clone(),
                said: said.clone(),
                plain,
                firecrawl: web
                    .key
                    .as_ref()
                    .map(|key| (key.expose_secret().to_owned(), desktop_linked)),
            }
        });
        // Grants are asked for where routines are set up. A routine's own
        // run and a turn on untrusted text never ask for one.
        if !is_cron && !untrusted && registry.contains("cron_create") {
            registry.register(Arc::new(RequestGrantTool {
                user: user.clone(),
                approved: approved.clone(),
            }));
        }

        let readers = permissions::read_unasked(&tools, &rules, &composio.hinted, &said);

        for tool in permissions::guard(
            tools,
            rules,
            approved.clone(),
            &composio.hinted,
            &said,
            routine_grants.clone(),
            Some(guard.clone()),
        ) {
            registry.register(tool);
        }
        let agent_turn = match toolkit {
            Some(toolkit) => self.live(&run.id).map(|live_run| {
                // Agents run on their own pick, else on the server's default.
                let agents_model = self.model_for(user.id(), TurnKind::SubAgents);
                let thinking = self.thinking_for(user.id(), TurnKind::SubAgents);
                let cheaper = self.models.cheapest();
                let usable = self.provider_supports(user.id(), cheaper);
                let cheaper = (usable && *cheaper != agents_model).then(|| agents::Choice {
                    model: RoleModel {
                        model: cheaper.clone(),
                        thinking,
                    },
                    routing: self.routing_for(cheaper),
                });
                let own = agents::Choice {
                    routing: self.routing_for(&agents_model),
                    model: RoleModel {
                        model: agents_model,
                        thinking,
                    },
                };
                let place = agents::Place {
                    user: user.clone(),
                    run: run.clone(),
                    chat,
                    live: live_run,
                };
                agents::Turn::new(self.clone(), place, toolkit, own, cheaper)
            }),
            None => None,
        };

        if let Some(agent_turn) = &agent_turn
            && bot.is_none()
        {
            registry.register(agent_turn.tool());
            for tool in agent_turn.control_tools() {
                registry.register(tool);
            }
            registry.register(agent_turn.call_bot_tool());
        }
        registry.register(Arc::new(tools::usage::UsageTool {
            store: self.store.clone(),
            chat,
            run: run.id.clone(),
            agent: None,
        }));

        // What another person wrote must not make the assistant keep or do something by itself.
        let steps = agent_turn.as_ref().map(|turn| turn.script_asker());
        guard.wrap(&mut registry, &readers, steps);

        // The user asked for nothing in a turn that an event itself started, so it keeps
        // nothing. A routine of theirs can be meant to, so it asks.
        if outside == Some(Outside::Event) {
            lasting::only_reads(&mut registry, user);
        }

        // No tool result shows a secret typed into the chat's sessions.
        tools::sessions::scrub(&mut registry, self, &owner, &vault);
        // Apps and added servers are one line of context each until the model
        // finds the tools it needs; what the chat found before stays loaded.
        let groups: Vec<Group> = composio
            .groups
            .into_iter()
            .chain(mcp.groups)
            .chain(meshy_group)
            .chain(shelf::built_in_groups())
            .collect();
        let shelf = Shelf::take(&mut registry, groups, &conversation);

        // Last of the tools: scripts call the others as the model does, with their rules on. A
        // turn nobody watches has no one to answer a card while a script waits.
        let scripts = Arc::new(TurnScripts::new(self.live(&run.id), agent_turn.clone()));
        let asks = agent_turn.as_ref().map(|agent_turn| tools::js::Asks {
            user: user.clone(),
            asker: agent_turn.script_asker(),
            approved: approved.clone(),
        });
        tools::js::register(&mut registry, scripts.clone(), asks);

        if let Some(js) = registry.get(tools::js::NAME).cloned() {
            for js in tools::sessions::scrub_tools(vec![js], self, &owner, &vault) {
                registry.register(js);
            }
        }

        // The prompt says what the turn's tools offer, so it is set once they are all in. It
        // stays the same across users for the same tools and Mac access, for caching.
        let mac_offer = linked_mac.as_ref().map(|mac| {
            let mut access = mac.access;
            if background {
                access.screen = false;
            }
            access
        });
        let prompt = prompt::system_prompt(&prompt::Offer {
            tool: &|name| registry.contains(name),
            mac: mac_offer.filter(|access| access.any()),
            server: allow_builtin(BotTool::Shell) && server == tools::ServerAccess::Runs,
            secrets: allow_builtin(BotTool::Shell) && secrets_offered && !untrusted,
            bot: bot.as_ref(),
        });
        conversation.set_system(with_shared_line(shared_from.as_deref(), prompt));

        let turn_label = if is_cron {
            "routine"
        } else if background {
            "background"
        } else {
            "coordinator"
        };
        tool_cost::log(turn_label, &registry);
        let can_map = gates::MAP_TOOLS.iter().any(|tool| registry.contains(tool));
        let can_schedule = gates::SCHEDULE_TOOLS
            .iter()
            .any(|tool| registry.contains(tool));

        // Entries from here on belong to this turn. Matching by time rather than
        // index survives the agent compacting mid-run.
        let turn_started = Utc::now();
        // Conversation entries do not record whether a tool failed; the apps need it.
        let mut failed_tools = HashSet::new();
        // The turn's calls, which the gates read with the reply. An approved
        // call that ran on resuming counts, so "sent" after Allow holds.
        let mut calls = Vec::new();
        // The web pages the reply used, shown under it.
        let mut sources = ReplySources::default();
        // The calls scripts made, which the conversation holds only in their `js` call.
        let mut scripted = ScriptedCalls::default();

        // Close the open calls first: an answer runs them, a new message leaves them undone.
        let resume = match answer {
            None => Resume::Skipped,
            Some(_) if allowed => Resume::Allowed,
            Some(_) => Resume::Denied(&answered),
        };
        let started = |call: &ToolCall| {
            live.tool_started(
                call.name.clone(),
                call.id.clone(),
                registry.humanize(call),
                &call.arguments,
            );
        };
        // The guarded call the run stops on to ask the user, if any.
        let (closed, mut parked) = run_open_calls(&registry, open, resume, cancel, started).await;

        for (call, result) in closed {
            conversation.add(ConversationEntry::tool(&call.id, result.output()));

            if answer.is_some() {
                if !result.is_success() {
                    failed_tools.insert(call.id.clone());
                }
                if result.output() != permissions::DENIED {
                    calls.push(gates::Call {
                        name: call.name.clone(),
                        success: result.is_success(),
                    });
                }

                live.push(RunEvent::ToolResult {
                    name: call.name,
                    call_id: call.id,
                    output: result.output(),
                    success: result.is_success(),
                });
            }
        }

        // An allowed call that ran on resuming may have been a script.
        scripted.take(&scripts, &mut calls, &mut failed_tools, &mut sources);

        let building = Instant::now();
        let mut apps = apps.unwrap_or_default();
        if let Some(allowed) = &allowed_apps {
            apps.retain(|app| allowed.contains(&app.slug));
        }
        let building_context = self.build_context(
            user,
            &conversation,
            ContextInput {
                message,
                apps: &apps,
                shelf: &shelf,
                mac: mac.is_some(),
                desktop: desktop.is_some(),
                bot: bot.as_ref(),
                include_profile: true,
                sees,
            },
        );
        let reading_linked = async {
            let connection = chrome.as_ref()?;
            let started = Instant::now();
            let ask = |request: Request, wait| async move {
                desktop::ask_once(connection, &request, wait).await
            };
            let part = linked::read(&message.message, ask).await;

            if part.is_some() {
                log::info!(
                    "linked page: read from Chrome in {} ms; run_id={}",
                    started.elapsed().as_millis(),
                    run.id
                );
            }

            part
        };
        let preparing = async {
            tokio::join!(
                building_context,
                reading_linked,
                mentions::read(self, user, chat, &message.mentions)
            )
        };
        let Some((context, linked_page, mentioned)) = cancel.run_until_cancelled(preparing).await
        else {
            let ran = answer.map(|_| Ran {
                conversation: &mut conversation,
                started: turn_started,
                failed: failed_tools,
                resumes: !background,
            });
            return self.stopped_early(user, run, message, live, ran).await;
        };

        timer.context_built(building.elapsed());

        // Within the turn the agent compacts by the user's rule, as after it.
        let settings = self
            .store
            .compaction_settings(user.id())
            .await
            .unwrap_or_else(|error| {
                log::warn!("reading compaction settings failed: {error:#}; user={user}");
                compaction::DEFAULTS
            });
        let window = self.provider.context_window(&model).await;
        let work = Work {
            job: Some(kind.into()),
            agent: Some(AgentName::ChatTurn),
        };
        let (heard, last_heard) = watch::channel(Instant::now());
        let provider =
            Arc::new(ForJob::new(self.provider.clone(), work, user.id()).heard_by(heard));
        let mut agent = Agent::builder(provider)
            .llm(llm)
            .tools(registry)
            .allow_parallel_tool_calls(true)
            .compaction_override(Some(compaction::agent_rule(window, &settings)))
            .build()
            .await;

        // Images are described alongside the run. A model that sees images gets them now, with
        // descriptions replacing them once saved; one that does not waits for the descriptions.
        let reader = Reader {
            app: self,
            user,
            model: &model,
            chat,
        };
        let reading = reader.read(&message.message, &message.images, &message.files);
        let Some(Reading {
            mut parts,
            describing,
        }) = cancel.run_until_cancelled(reading).await
        else {
            let ran = answer.map(|_| Ran {
                conversation: &mut conversation,
                started: turn_started,
                failed: failed_tools,
                resumes: !background,
            });
            return self.stopped_early(user, run, message, live, ran).await;
        };
        parts.extend(linked_page);
        parts.extend(mentioned);

        if let Some(sight) = &message.sight {
            parts.extend(images::sight_parts(sight));
        }

        let mut recalled = if allow_builtin(BotTool::Memory) {
            saved_memories(user, &mut conversation, None).await
        } else {
            memory_context::discard_saved(&mut conversation);
            Vec::new()
        };
        let query = if !allow_builtin(BotTool::Memory) {
            None
        } else if message.is_prompt() {
            Some(message.message.as_str())
        } else if resuming && !background {
            conversation
                .entries()
                .iter()
                .rev()
                .find(|entry| entry.is_user())
                .map(|entry| entry.content())
        } else {
            None
        };

        let mut turn_recalled = Vec::new();

        if parked.is_none()
            && let Some(query) = query.filter(|query| !query.trim().is_empty())
        {
            turn_recalled = recall_for(user, &conversation, query, chat, None, &mut recalled).await;
        }

        // Flashmind saves `context` as a developer message before the user message. It
        // stays in history, which keeps the cached prefix intact and timestamps each turn.
        // An answer adds no message: the model carries on from the call results.
        // A pick-up after a restart is told why it carries on.
        // The agents it resumed, whose cards sit in the turn the restart cut off.
        let mut resumed_agents = Vec::new();

        if message.resumed {
            conversation.add(ConversationEntry::system_message(RESUMED));

            if let Some(agent_turn) = agent_turn.as_ref().filter(|_| bot.is_none()) {
                resumed_agents = agent_turn.resume(&handed);
            }

            // The turn's model was told these go on, so it hears that they do not.
            for agent in handed.iter().filter(|agent| {
                agent.finished.is_none()
                    && !resumed_agents
                        .iter()
                        .any(|(call_id, _)| *call_id == agent.call_id)
            }) {
                conversation.add(ConversationEntry::system_message(format!(
                    "Agent \"{}\" (id: {}) could not be started again after the restart. Do its \
                     task again if it is still needed.",
                    agent.title, agent.call_id
                )));

                if let Some(shown) = agents::shown_abandoned(agent)
                    && let Err(error) = self
                        .store
                        .update_tool_result(chat, &agent.call_id, &shown, false)
                        .await
                {
                    log::warn!(
                        "unable to update an agent's card: {error:#}; run_id={}",
                        run.id
                    );
                }
            }

            if !resumed_agents.is_empty() {
                let named: Vec<String> = resumed_agents
                    .iter()
                    .map(|(call_id, title)| format!("\"{title}\" (id: {call_id})"))
                    .collect();
                conversation.add(ConversationEntry::system_message(format!(
                    "These agents run again in the background from their saved work: {}. Do not \
                     start them again; each summary arrives on its own when its agent finishes.",
                    named.join(", ")
                )));
            }
        }

        let mut turn_context = (!resuming).then_some(context).flatten();
        let input = match resuming {
            true => AgentInput::Resume,
            false => AgentInput::User {
                content: message.message.clone(),
                context: None,
                parts: (!parts.is_empty()).then_some(parts),
            },
        };

        // The reply the memory extractor reads once the run completes.
        let mut reply = String::new();
        // What the user sent into the run while it ran, in order.
        let mut steered: Vec<Taken> = Vec::new();
        // Prompt size of the last model call, which decides later compaction.
        let mut prompt_tokens = 0;
        let mut was_compacted = false;
        let mut memories = Vec::new();
        let mut status = if parked.is_some() {
            RunStatus::Waiting
        } else {
            timer.prepared();
            let mut input = input;
            // A finished reply is checked once; one that stopped partway is rechecked after each
            // pass until it is done.
            let mut checks_left = 1;
            // Where the reply stood at the last check, so the next one reads
            // only what the agent wrote since.
            let mut checked_to = 0;
            // When the second pass only adds a card, its text stays off the
            // phone and out of the transcript; this is when that pass began.
            let mut quiet_since = None;

            // A routine's turn joins its chat only once it ends.
            // Nor does an event's turn in a chat that was there before.
            let joined = message.woken.as_ref().is_some_and(|woken| woken.joined);
            let mut checkpoints = (!is_cron && !joined).then(|| {
                recover::Checkpoints::new(turn_started, model.to_string(), message.thinking)
            });

            // Record only memories newly recalled for this turn; earlier turns'
            // carried memories already belong to the messages that brought them up.
            memories.extend(turn_recalled);

            loop {
                // Flashmind removes memory entries after each agent pass; strip
                // first so older memories trimmed by the chat cap leave too.
                memory_context::strip_all(&mut conversation);
                memory_context::restore(&mut conversation, &recalled, false);
                // Add the turn's developer context (with dedup hash metadata) right before the
                // user message, matching `AgentInput::User.context` ordering.
                if let Some(turn_context) = turn_context.take() {
                    conversation.add(turn_context.into_entry());
                }
                // What the model said and thought since its last tool calls,
                // which a stopped run would otherwise lose.
                let mut said = String::new();
                let mut thought = String::new();
                let status = {
                    let stream = steer::run_with_agents(
                        &mut agent,
                        &mut conversation,
                        cancel.clone(),
                        mem::take(&mut input),
                        live,
                        turn_started,
                        Some(reader),
                        agent_turn.as_deref(),
                    );
                    tokio::pin!(stream);

                    let mut tools_running = 0usize;
                    // A summary of a long chat streams nothing until it is
                    // written, which takes about as long as a tool may.
                    let mut compacting = false;
                    // Text after a tool call starts a new paragraph; the phone
                    // joins the deltas, so "month." and "Here's" would touch.
                    let mut after_tool = false;

                    loop {
                        let agents_active = agent_turn
                            .as_ref()
                            .is_some_and(|agent_turn| agent_turn.has_active());
                        let save_due = checkpoints.as_ref().and_then(|saves| saves.due());
                        let idle_limit = if tools_running > 0 || compacting || agents_active {
                            TOOL_IDLE_TIMEOUT
                        } else {
                            IDLE_TIMEOUT
                        };
                        let event = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => break self.stopped(),
                            _ = async {
                                match &agent_turn {
                                    Some(agent_turn) => agent_turn.stepped().await,
                                    None => std::future::pending().await,
                                }
                            }, if checkpoints.is_some() => {
                                if let Some(checkpoints) = &mut checkpoints {
                                    checkpoints.agent_stepped();
                                }
                                continue;
                            }
                            _ = tokio::time::sleep_until(save_due.unwrap_or_else(Instant::now)),
                                if save_due.is_some() =>
                            {
                                if let (Some(checkpoints), Some(agent_turn)) =
                                    (&mut checkpoints, &agent_turn)
                                {
                                    let subagents = agent_turn.checkpoints();
                                    checkpoints.save_agents(user, run, subagents).await;
                                }
                                continue;
                            }
                            event = next_unless_idle(&mut stream, &last_heard, idle_limit) => match event {
                                Some(event) => event,
                                // Nothing from the model or a tool for this long: the stream is stuck.
                                None => { cancel.cancel(); break RunStatus::Stalled; }
                            },
                        };
                        let event = match event {
                            Some(Pass::Agent(event)) => {
                                compacting &= matches!(
                                    event,
                                    AgentEvent::Status(_) | AgentEvent::CompactionUsage { .. }
                                );
                                Some(event)
                            }
                            // What came before is already in the conversation;
                            // the reply goes on in a new paragraph.
                            Some(Pass::Steered(taken)) => {
                                said.clear();
                                thought.clear();
                                after_tool = true;
                                for message in &taken {
                                    sent_pictures.sent(&message.images);
                                }
                                steered.extend(taken);
                                continue;
                            }
                            Some(Pass::AgentsFinished) => {
                                said.clear();
                                thought.clear();
                                after_tool = true;
                                continue;
                            }
                            Some(Pass::Heartbeat) => continue,
                            Some(Pass::Checkpoint(snapshot)) => {
                                if let Some(checkpoints) = &mut checkpoints {
                                    let subagents = agent_turn
                                        .as_ref()
                                        .map(|agent_turn| agent_turn.checkpoints())
                                        .unwrap_or_default();
                                    checkpoints.save(user, run, snapshot, subagents).await;
                                }
                                continue;
                            }
                            Some(Pass::Compacting) => {
                                compacting = true;
                                live.push(RunEvent::Compacting {});
                                continue;
                            }
                            None => None,
                        };

                        let data = match event {
                            Some(AgentEvent::TextDelta(delta)) => {
                                if quiet_since.is_some() {
                                    continue;
                                }

                                said.push_str(&delta);
                                timer.output(Output::Text);
                                let delta = if mem::take(&mut after_tool)
                                    && !reply.is_empty()
                                    && !reply.ends_with(char::is_whitespace)
                                {
                                    format!("\n\n{delta}")
                                } else {
                                    delta
                                };
                                reply.push_str(&delta);
                                RunEvent::TextDelta { delta }
                            }
                            Some(AgentEvent::ReasoningDelta(delta)) => {
                                timer.output(Output::Reasoning);
                                thought.push_str(&delta);
                                RunEvent::ReasoningDelta { delta }
                            }
                            Some(AgentEvent::ToolStart {
                                name,
                                id,
                                humanized,
                                arguments,
                            }) => {
                                timer.output(Output::Tool);
                                said.clear();
                                thought.clear();
                                tools_running += 1;
                                after_tool = true;
                                let agent = agent_turn
                                    .as_ref()
                                    .filter(|_| name == SPAWN_AGENT)
                                    .and_then(|agent_turn| agent_turn.started(&id, &arguments));
                                live.tool_started(name, id, humanized, &arguments);

                                match agent {
                                    Some(agent) => agent,
                                    None => continue,
                                }
                            }
                            Some(AgentEvent::ToolResult {
                                name,
                                id,
                                output,
                                success,
                                sources: found,
                                ..
                            }) => {
                                tools_running = tools_running.saturating_sub(1);
                                sources.add(&name, &found);

                                if tools_running == 0 {
                                    timer.tools_done();
                                }

                                if !success {
                                    failed_tools.insert(id.clone());
                                }
                                calls.push(gates::Call {
                                    name: name.clone(),
                                    success,
                                });

                                scripted.take(
                                    &scripts,
                                    &mut calls,
                                    &mut failed_tools,
                                    &mut sources,
                                );
                                // A detached agent keeps its live card open until its background
                                // task finishes and pushes its final `ToolResult`.
                                if name == SPAWN_AGENT
                                    && agent_turn
                                        .as_ref()
                                        .is_some_and(|agent_turn| agent_turn.detached(&id))
                                {
                                    continue;
                                }
                                // An agent's step shows what it did; the model read its summary.
                                let output = agent_turn
                                    .as_ref()
                                    .filter(|_| name == SPAWN_AGENT || name == tools::bots::CALL)
                                    .and_then(|agent_turn| agent_turn.shown(&id))
                                    .unwrap_or(output);
                                RunEvent::ToolResult {
                                    name,
                                    call_id: id,
                                    output,
                                    success,
                                }
                            }
                            Some(AgentEvent::Usage(u)) => {
                                timer.usage(&u);
                                prompt_tokens = u.prompt_tokens;
                                RunEvent::Usage {
                                    usage: Usage {
                                        prompt_tokens: u.prompt_tokens,
                                        completion_tokens: u.completion_tokens,
                                        total_tokens: u.total_tokens,
                                        cache_read_tokens: u.cache_read_tokens,
                                        cache_creation_tokens: u.cache_creation_tokens,
                                    },
                                }
                            }
                            Some(AgentEvent::Interrupted {
                                tool_call_id,
                                payload,
                                ..
                            }) => {
                                tools_running = tools_running.saturating_sub(1);
                                // A parallel batch can stop on several calls; ask
                                // about the first; resuming reaches the others.
                                if parked.is_some() {
                                    continue;
                                }
                                parked = payload
                                    .as_ref()
                                    .and_then(|payload| {
                                        payload.as_any().downcast_ref::<ApprovalPayload>()
                                    })
                                    .map(|payload| {
                                        Parked::new(tool_call_id, payload.approval.clone())
                                    });
                                continue;
                            }
                            Some(AgentEvent::Compacted(_)) => {
                                was_compacted = true;
                                compacting = false;
                                RunEvent::Compacted {}
                            }
                            Some(AgentEvent::Done(_)) => break RunStatus::Completed,
                            Some(AgentEvent::Error(error)) => {
                                // Provider errors can contain upstream response details. Keep them off the wire.
                                let error = RunEvent::Error {
                                    message: failure_on(&error, &model, picked),
                                };
                                live.push(error);
                                break RunStatus::Failed;
                            }
                            None => break RunStatus::Failed,
                            _ => continue,
                        };

                        live.push(data);
                    }
                };
                // Nothing else tells a chat why the reply stopped.
                if let Some(message) = gave_up(status) {
                    live.push(RunEvent::Error {
                        message: message.to_owned(),
                    });
                }

                if matches!(status, RunStatus::Cancelled | RunStatus::Interrupted) {
                    let restarted = status == RunStatus::Interrupted;
                    let mut notices = Vec::new();

                    // The agents go on in the run that picks this one up.
                    if let Some(agent_turn) = agent_turn.as_ref().filter(|_| restarted) {
                        agent_turn.shutdown().await;
                        let mut subagents = agent_turn.checkpoints();
                        recover::keep_entries(&mut subagents);

                        match user.save_subagents(run, &subagents).await {
                            Ok(()) => {
                                notices = agents::hand_over(&mut conversation, &subagents);
                            }
                            Err(error) => {
                                log::warn!("unable to keep agents: {error:#}; run_id={}", run.id)
                            }
                        }
                    }

                    failed_tools.extend(keep_stopped(&mut conversation, said, thought, restarted));

                    for notice in notices {
                        conversation.add(notice);
                    }
                }
                // A failed check gets the agent one more pass to fix it.
                if let Some(since) = quiet_since {
                    drop_text_since(&mut conversation, since);
                }

                // A message sent after the model's last step, or a background agent
                // still finishing, gets its own pass.
                if status == RunStatus::Completed
                    && parked.is_none()
                    && (live.has_steers()
                        || agent_turn.as_ref().is_some_and(|agent_turn| {
                            agent_turn.has_notifications() || agent_turn.has_active()
                        }))
                {
                    continue;
                }

                if checks_left == 0 || status != RunStatus::Completed || parked.is_some() {
                    break status;
                }
                checks_left -= 1;
                let Some(decision) = user.decision() else {
                    break status;
                };
                let scheduled = self.scheduled_tasks(user, message.cron_id.as_deref()).await;
                let asked = asked_with(&message.message, &steered);
                let draft = gates::Draft {
                    asked: &asked,
                    reply: &reply[checked_to..],
                    calls: &calls,
                    scheduled: &scheduled,
                    can_map,
                    can_schedule,
                };
                let verdict = gates::review(decision.as_ref(), &draft).await;
                checked_to = reply.len();
                let Some(verdict) = verdict else {
                    break status;
                };

                if verdict.card_only() {
                    quiet_since = Some(Utc::now());
                }

                if verdict.unfinished() {
                    checks_left = 1;
                }

                conversation.add(ConversationEntry::system_message(verdict.note));
            }
        };

        // A message sent from here on goes as a prompt of its own.
        live.close_steering();
        if let Some(agent_turn) = &agent_turn {
            agent_turn.shutdown().await;
            failed_tools.extend(agent_turn.failed_calls());
        }
        timer.streamed();

        // The Mac stops showing that Thingy works as soon as the model is done.
        if let Some(mac) = &mac {
            mac.session.end().await;
        }

        if parked.is_some() && status == RunStatus::Completed {
            status = RunStatus::Waiting;
        }

        // The card of a script's call or an agent's went with the turn.
        if parked.is_none() {
            self.terminals().release(&owner);
        }

        // What grants let the run do without asking. Each use already sent
        // its own notification; the chat keeps it as a message.
        let used = routine_grants
            .as_ref()
            .map(|grants| grants.take_used())
            .unwrap_or_default();
        // Quiet routine runs still save their separator and output in the chat,
        // but skip push notifications and leave the chat's list position alone.
        let quiet = is_cron && status == RunStatus::Completed && !notify.load(Ordering::SeqCst);
        let used_grant = !used.is_empty();
        // An event the user is not told about leaves no trace in a chat they already had.
        let left_out = message
            .woken
            .as_ref()
            .is_some_and(|woken| woken.leaves_no_trace(status, notify.load(Ordering::SeqCst)));
        let silent = quiet && !used_grant;
        let completed_cron = is_cron && status == RunStatus::Completed;
        // A stopped script's calls count too.
        scripted.take(&scripts, &mut calls, &mut failed_tools, &mut sources);
        let sources = (!sources.is_empty()).then(|| sources.to_wire());

        if let Some(sources) = &sources {
            live.push(RunEvent::Sources {
                sources: sources.clone(),
            });
        }

        let told = completed_cron
            .then(|| steps::routine_reply(conversation.entries(), Some(turn_started)))
            .flatten();
        let told = match &told {
            Some(Step {
                body: StepBody::Assistant { content },
                ..
            }) => content.as_str(),
            _ => reply.as_str(),
        };
        // A run that stops to ask notifies with the question instead.
        if is_cron && status != RunStatus::Waiting && !quiet {
            self.notify_run_complete(user, run, status, told).await;
        }

        // A resumed turn counts from the message that started it.
        let asked = resuming
            .then(|| {
                conversation
                    .entries()
                    .iter()
                    .rev()
                    .find(|entry| entry.timestamp < turn_started && entry.is_user())
            })
            .flatten();
        let turn_from = asked.map_or(turn_started, |entry| entry.timestamp);
        // What the turn did in the user's apps, so the next starters do not suggest it.
        let mut actions = permissions::actions_since(&conversation, turn_from, &said);
        actions.extend(
            scripted
                .0
                .values()
                .flatten()
                .filter_map(|Scripted { call, output }| {
                    permissions::action_of(call, output, &conversation, &said)
                }),
        );

        if !actions.is_empty()
            && let Err(error) = user.record_actions(&actions).await
        {
            log::warn!("unable to record actions: {error}; run_id={}", run.id);
        }

        // Memory is kept by a background agent that reads the chat once the turn ends; a routine's turn only when the
        // user answered it, and never a turn on untrusted text. A turn that did not complete, or
        // that scored as not worth remembering, is read by the next capture of the chat.
        let mut capture = None;
        let mut memory_score = None;
        // Whether the user corrected the last turn's approach, worth a skill review now.
        let mut corrected = false;
        let keeps_memory = bot.is_none() && !untrusted && (!background || answer.is_some());
        let mut skip_until = None;

        // A routine waiting on the user is stored once they answer it.
        if !keeps_memory && status != RunStatus::Waiting {
            // A turn the chat does not keep leaves nothing to skip.
            if !left_out {
                skip_until = Some(Utc::now());
            }
        } else if status == RunStatus::Completed {
            // What live mode did on the Mac before it handed the request on.
            let handed = message
                .handed
                .as_deref()
                .and_then(|note| {
                    note.lines()
                        .find_map(|line| line.strip_prefix(super::plan::ALREADY_DID))
                })
                .map(|steps| {
                    did::redact(&format!(
                        "Just before, live mode on the Mac: {}",
                        permissions::shorten(steps, 600)
                    ))
                });
            capture = Some(Capture {
                chat,
                conversation: conversation.clone(),
                started: turn_from,
                descriptions: live.tool_descriptions(),
                live: handed.into_iter().collect(),
                repeats_shared: live.told_read_shared(),
            });
        }

        if status == RunStatus::Completed && !background {
            let exchange = Exchange {
                session_id: run.session_id.clone(),
                started: turn_from,
                ended: Utc::now(),
                zone: user.zone().await,
                earlier: earlier_turns(&conversation, turn_from),
                latest: Turn {
                    message: asked_with(
                        asked.map_or(message.message.as_str(), |entry| entry.content()),
                        &steered,
                    ),
                    reply: reply.clone(),
                    actions,
                },
            };

            let llm = self.llm_for(user.id(), TurnKind::Helpers);
            let generator = self.generator_at(user.id(), &llm);
            let follow_up_input = followups::Input::new(
                &conversation,
                turn_from,
                &exchange.earlier,
                &exchange.latest,
            );
            let kind = followups::Kind::of(&exchange.latest.reply);
            let follow_up_state = follow_up_input.to_string();

            let scoring = async {
                if bot.is_some() || user.decision().is_none() {
                    return TurnScores::default();
                }

                let known = user
                    .related_memories(&exchange)
                    .await
                    .unwrap_or_else(|error| {
                        log::warn!(
                            "unable to find related memories: {error}; run_id={}",
                            run.id
                        );
                        Vec::new()
                    });
                self.score_turn(
                    user,
                    &TurnState {
                        known: &known,
                        exchange: &exchange,
                        follow_up: &follow_up_input,
                    },
                )
                .await
            };

            // Follow-ups run concurrently with memory scoring so they do not wait
            // on related_memories or the memory decision.
            let follow_up = async {
                let decision = user.decision()?;
                let score = followups::score(&decision, &follow_up_state, kind).await;
                let writing = followups::write(
                    generator,
                    follow_up_state,
                    kind,
                    &exchange.latest.reply,
                    score,
                );
                as_agent(AgentName::Other, for_job(TurnKind::Helpers.into(), writing)).await
            };

            let (scores, follow_up) = tokio::join!(scoring, follow_up);

            if let Some(probability) = scores.memory {
                live.push(RunEvent::MemoryScore { probability });
            }

            memory_score = scores.memory;
            corrected = scores.corrected;

            if let Some(output) = follow_up {
                add_server_calls(
                    &mut conversation,
                    live,
                    vec![ServerCall {
                        name: tools::SUGGEST_REPLIES.to_owned(),
                        arguments: serde_json::json!({}),
                        description: tools::SUGGESTING_REPLIES.to_owned(),
                        output,
                    }],
                );
            }
        }

        let capture_to_run = if let Some(capture) = capture {
            let native_sweeps = user
                .memory_capabilities()
                .await
                .is_ok_and(|cap| cap.native_background_sweeps);
            let run_it = !native_sweeps
                || TurnScores::worth_keeping(memory_score, corrected)
                || !capture.live.is_empty();
            log::info!(
                "memory keeper {}; score={memory_score:?} run_id={}",
                if run_it { "runs" } else { "skipped" },
                run.id
            );

            run_it.then_some(capture)
        } else {
            None
        };

        // Save the turn before clients see the run finish, so they can load it.
        // A stopped turn keeps its pictures rather than wait for their descriptions.
        let stopped = matches!(status, RunStatus::Cancelled | RunStatus::Interrupted);

        let opener = describing.map(|task| (Described::Opener(turn_started), task));
        let sent = steered.iter_mut().filter_map(|taken| {
            let task = taken.describing.take()?;
            Some((Described::Sent(taken.at), task))
        });

        for (of, task) in opener.into_iter().chain(sent) {
            if stopped {
                continue;
            }

            match task.await {
                Ok(descriptions) => {
                    images::replace_with_descriptions(&mut conversation, of, &descriptions)
                }
                Err(error) => {
                    log::warn!("image description task failed: {error}; run_id={}", run.id)
                }
            }
        }

        // However the turn ended, what the user showed live is not kept.
        if message.sight.is_some() {
            images::drop_sight(&mut conversation, turn_started);
        }

        // What the turn ran with sits on its opening message; a resumed turn
        // adds to the one it carries on.
        let record = TurnRecord {
            model: model.to_string(),
            auto_thinking: message.thinking,
            memory_score: if resuming { None } else { memory_score },
            ..TurnRecord::default()
        };
        let mut turns = TurnsByTime::new();
        let got_calls_done = !calls.is_empty();
        let calls = steps::CallNotes {
            failed: failed_tools,
            descriptions: live.tool_descriptions(),
            scripted: scripted.0,
            models: live.models_used(),
        };

        // A resumed turn's first message here is one sent into it, not its opener.
        if let Some(asked) = conversation
            .entries()
            .iter()
            .find(|entry| entry.timestamp >= turn_started && entry.is_user())
            .filter(|_| !resuming)
        {
            turns.insert(asked.timestamp.timestamp_millis(), record);
        }
        // Every routine run keeps its scheduled separator, tool steps and reply
        // in the chat so what streamed live stays visible once it finishes.
        let mut saved = steps::steps(conversation.entries(), Some(turn_started), &calls, &turns);
        if let Some(agent_turn) = &agent_turn {
            for step in &mut saved.steps {
                if let StepBody::Tool {
                    call_id,
                    name,
                    output,
                    success,
                    ..
                } = &mut step.body
                    && (name == SPAWN_AGENT || name == tools::bots::CALL)
                    && let Some(shown) = agent_turn.shown(call_id)
                {
                    *output = shown;
                    if let Some(ok) = agent_turn.outcome(call_id) {
                        *success = ok;
                    }
                }
            }
        }
        // What grants let through comes first, so the reply after it reads
        // in order.
        let routine_output = {
            let mut parts: Vec<&str> = used
                .iter()
                .map(|item| item.text.trim())
                .filter(|text| !text.is_empty())
                .collect();
            let told = told.trim();

            if !told.is_empty() {
                parts.push(told);
            }

            parts.join("\n\n")
        };
        // What the routine's later runs see of this one.
        let outcome = match status {
            RunStatus::Completed if silent => Outcome::Quiet,
            RunStatus::Completed => Outcome::Told,
            _ => Outcome::Unfinished,
        };

        let past_run = message.cron_id.as_ref().map(|routine| PastRun {
            routine: routine.clone(),
            label: message.scheduled.clone().unwrap_or_default(),
            outcome,
            result: routine_output.clone(),
        });

        if let Some(run) = &past_run {
            history::tag(&mut conversation, run);
        } else if resuming {
            history::finish_answered(&mut conversation, outcome, &routine_output);
        }

        let shift = used.len();
        // The result of a card's call this turn closed comes before the turn opens.
        let insert_at = saved
            .steps
            .iter()
            .position(|step| step.body.opens_turn())
            .map_or(0, |opening| opening + 1);
        saved.steps.splice(
            insert_at..insert_at,
            used.into_iter().map(|used| Step {
                sent_at: used.at,
                body: StepBody::Assistant { content: used.text },
            }),
        );

        for thought in &mut saved.thoughts {
            if thought.at >= insert_at {
                thought.at += shift;
            }
        }
        // A call that only names its records, such as a message ID, says what
        // they are, so the user knows what it acts on.
        if let Some(parked) = &mut parked {
            permissions::describe_parked(
                user,
                &mut parked.approval,
                &parked.call_id,
                &conversation,
            )
            .await;
            parked.card =
                permissions::card_id(&conversation, chat_context.as_ref(), &parked.call_id);
            saved.steps.push(Step {
                sent_at: Utc::now(),
                body: StepBody::Approval {
                    query_id: parked.card.clone(),
                    approval: parked.approval.clone(),
                },
            });
        }
        // A run on outside text in a chat with prior user conversation keeps that
        // conversation and appends a summary of its result (or its raw entries
        // while parked for approval so the open call can be resumed). In a
        // standalone routine chat it replaces the context. The run of a routine that starts
        // from scratch joins whole, as it would have if it had seen the chat.
        let mut stored = chat_context.and_then(|mut chat_context| {
            let prior_chat = history::has_conversation(&chat_context);

            if !prior_chat && !starts_fresh {
                return None;
            }

            // Showing the turn drops the chat's waiting card, so its call is answered as not done
            // rather than left open.
            permissions::close_open_calls(&mut chat_context, permissions::SUPERSEDED);

            if parked.is_none() && !starts_fresh {
                if let Some(run) = &past_run
                    && !routine_output.is_empty()
                {
                    chat_context.add(run.entry(Utc::now()));
                    history::shrink(&mut chat_context, &run.routine);
                }

                return Some(chat_context);
            }

            conversation
                .entries()
                .iter()
                .filter(|entry| entry.timestamp >= turn_started)
                .for_each(|entry| chat_context.add(entry.clone()));

            if starts_fresh {
                chat_context.strip_memories();
            }

            Some(chat_context)
        });
        // Keep facts in the saved context only while their stored values still
        // match. Compaction drops them so a later turn can recall them again.
        conversation.strip_memories();
        // Files tools showed the model are not saved; only a note stays.
        tool_attachments::drop_attachments(&mut conversation);

        if let Some(stored) = &mut stored {
            tool_attachments::drop_attachments(stored);
        }

        if !was_compacted && !recalled.is_empty() {
            let ids = memory_context::entry_ids(&recalled);

            match timeout(MEMORY_RECALL_TIMEOUT, user.memories_by_ids(&ids)).await {
                Ok(Ok(rows)) => {
                    memory_context::retain_current(
                        &mut recalled,
                        &rows,
                        user.today().await,
                        user.zone().await,
                    );
                    memory_context::restore(&mut conversation, &recalled, true);
                }
                _ => log::warn!("unable to save recalled memories; user={user}"),
            }
        }

        memories.extend(tool_memories.take());

        let turn = FinishedTurn {
            memories: &memories,
            context: stored.as_ref().unwrap_or(&conversation),
            // Zero means no call measured it, which must not hide the last count.
            prompt_tokens: (stored.is_none() && prompt_tokens > 0).then_some(prompt_tokens),
            steps: &saved.steps,
            bump: !silent,
            carried: TurnRecord {
                reasoning: saved.carried_reasoning.clone(),
                memory_score: if resuming { memory_score } else { None },
                ..TurnRecord::default()
            },
            thoughts: &saved.thoughts,
        };
        let finished = user
            .finish(run, (!left_out).then_some(turn), status)
            .await?;

        if !left_out {
            // A chat's first turn inserts its `sessions` row in `finish` above; set or advance
            // `memory_watermark` only after that row exists.
            let session = SessionRef {
                user: user.id().to_owned(),
                id: chat,
            };

            if let Err(error) = self.store.init_memory_watermark(&session, turn_from).await {
                log::warn!(
                    "unable to set the memory watermark: {error:#}; run_id={}",
                    run.id
                );
            }
        }

        if let Some(until) = skip_until {
            self.skip_capture(user, chat, until);
        }

        if let Some(capture) = capture_to_run {
            self.capture_memories(user, capture);
        }

        if is_cron {
            let notified = status == RunStatus::Completed && (!quiet || used_grant);
            let note = cron_run_note(status, quiet, used_grant, told, &reply, parked.as_ref());

            if let Err(error) = user
                .record_cron_run_finish(&run.id, status.as_ref(), notified, &note)
                .await
            {
                log::warn!(
                    "unable to record cron run finish: {error:#}; run_id={}",
                    run.id
                );
            }
        }
        // A chat turn a restart cut off is picked up when the server is back.
        // One that got a call done is not stuck.
        // A resumed agent's card is a step of the turn the restart cut off.
        if let Some(agent_turn) = &agent_turn {
            for (call_id, _) in &resumed_agents {
                let Some(shown) = agent_turn.shown(call_id) else {
                    continue;
                };
                let success = agent_turn.outcome(call_id).unwrap_or(true);

                if let Err(error) = self
                    .store
                    .update_tool_result(chat, call_id, &shown, success)
                    .await
                {
                    log::warn!(
                        "unable to update an agent's card: {error:#}; run_id={}",
                        run.id
                    );
                }
            }
        }

        if status == RunStatus::Interrupted && !background && finished.is_some() {
            recover::mark(user, run, got_calls_done).await;
        }
        let opened = finished.as_ref().and_then(|saved| saved.opened);

        if let Some(turn) = finished.as_ref().and_then(|saved| saved.turn)
            && let Some(sources) = &sources
        {
            match user.save_sources(chat, turn, sources, !silent).await {
                Ok(()) => user.changed(&run.session_id),
                Err(error) => log::warn!(
                    "unable to keep the reply's sources: {error:#}; run_id={}",
                    run.id
                ),
            }
        }

        if let Some(message_id) = opened {
            let of = PicturesOf {
                chat,
                message: message_id,
            };
            attached::keep(user, run, of, &message.images, &message.files).await;

            if !message.mentions.is_empty() {
                match user
                    .save_mentions(chat, message_id, &message.mentions)
                    .await
                {
                    Ok(()) => user.changed(&run.session_id),
                    Err(error) => log::warn!(
                        "unable to keep the message's mentions: {error:#}; run_id={}",
                        run.id
                    ),
                }
            }
        }

        // Each message sent into the turn keeps its own.
        for taken in &steered {
            let saved = finished.iter().flat_map(|saved| &saved.prompts);

            if let Some((_, message_id)) = saved.into_iter().find(|(at, _)| *at == taken.at) {
                let of = PicturesOf {
                    chat,
                    message: *message_id,
                };
                attached::keep(user, run, of, &taken.images, &taken.files).await;

                if !taken.mentions.is_empty() {
                    match user.save_mentions(chat, *message_id, &taken.mentions).await {
                        Ok(()) => user.changed(&run.session_id),
                        Err(error) => log::warn!(
                            "unable to keep the steered message's mentions: {error:#}; run_id={}",
                            run.id
                        ),
                    }
                }
            }
        }

        // A held reply's recording is not kept: spoken turns are text.
        if let Some(opened) = opened
            && message.is_spoken()
        {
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

        // A routine's turns were written once, not asked, so they teach no skill.
        if status == RunStatus::Completed && !background && bot.is_none() {
            let calls = crate::memory::skills::tool_calls(
                conversation
                    .entries()
                    .iter()
                    .filter(|entry| entry.timestamp >= turn_from),
            );
            self.count_for_skills(user, chat, calls, corrected);
        }

        // The keeper must not read a turn on untrusted text before the skip above lands.
        self.compact_after_turn(user, chat, model.clone(), keeps_memory);
        log::info!(
            "turn timing; run_id={} status={} model={model} {timer}",
            run.id,
            status.as_ref()
        );
        // Asked only once the turn is saved, so the answer finds the open call.
        if let Some(parked) = parked {
            self.park(user, run, live, parked).await;
        }

        live.push(RunEvent::RunFinished {
            status: status.as_ref().to_owned(),
            updated_at: finished.map(|saved| SystemTime::from(saved.updated_at)),
        });
        // A task that ended, such as a routine run, an event's wake or work
        // handed back, is read by the watchers now rather than once quiet.
        if background && !matches!(status, RunStatus::Waiting | RunStatus::Interrupted) {
            self.watchers.task_ended(user.id(), chat);
        }

        if let Some(woken) = &message.woken {
            let finished = wake::Finished {
                woken,
                status,
                notified: notify.load(Ordering::SeqCst),
                reply: &reply,
            };
            wake::finish(self, user, run, finished).await;
        }

        // The Mac may have linked while this run was still saving what it left for it.
        if leaves_work {
            waits::resume_on_mac(self, user).await;
        }

        Ok(())
    }

    /// Ends a run stopped before the model started. A prompt the user
    /// stopped stays in the chat with the note, like any stopped turn, so
    /// the chat still shows what was asked. So do the calls an answer ran:
    /// left open, the next message would call them refused.
    pub(super) async fn stopped_early(
        &self,
        user: &User,
        run: &Run,
        message: &Message,
        live: &LiveRun,
        ran: Option<Ran<'_>>,
    ) -> Result<()> {
        let status = self.stopped();
        let kept = status == RunStatus::Cancelled
            && message.is_prompt()
            && !(message.message.trim().is_empty()
                && message.images.is_empty()
                && message.files.is_empty());

        let finished = if let Some(ran) = ran {
            let restarted = status == RunStatus::Interrupted;
            // A call still open here never ran, such as one that asked in its turn.
            permissions::close_open_calls(ran.conversation, NOT_RUN);
            let open = keep_stopped(ran.conversation, String::new(), String::new(), restarted);
            let calls = steps::CallNotes {
                failed: ran.failed.into_iter().chain(open).collect(),
                models: live.models_used(),
                ..steps::CallNotes::default()
            };
            let finished =
                finish_stopped(user, run, ran.conversation, ran.started, &calls, status).await?;

            // Picked up when the server is back. The answer got calls done, so it is not stuck.
            if restarted && ran.resumes && finished.is_some() {
                recover::mark(user, run, true).await;
            }

            finished
        } else if kept {
            let chat = Uuid::parse_str(&run.session_id)?;
            let mut conversation = user
                .context(chat)
                .await?
                .map_or_else(Conversation::new, |context| context.conversation);
            drop_follow_ups(&mut conversation);
            let turn_started = Utc::now();
            conversation.add(ConversationEntry::user_with_parts(
                message.message.clone(),
                attached::unread(&message.images, &message.files),
            ));
            keep_stopped(&mut conversation, String::new(), String::new(), false);
            let calls = steps::CallNotes::default();
            let finished =
                finish_stopped(user, run, &conversation, turn_started, &calls, status).await?;

            if let Some(message_id) = finished.as_ref().and_then(|saved| saved.opened) {
                let of = PicturesOf {
                    chat,
                    message: message_id,
                };
                attached::keep(user, run, of, &message.images, &message.files).await;
            }

            finished
        } else {
            user.finish(run, None, status).await?
        };

        if message.cron_id.is_some()
            && let Err(error) = user
                .record_cron_run_finish(
                    &run.id,
                    status.as_ref(),
                    false,
                    gave_up(status).unwrap_or(status.as_ref()),
                )
                .await
        {
            log::warn!(
                "unable to record early stopped cron run: {error:#}; run_id={}",
                run.id
            );
        }

        live.push(RunEvent::RunFinished {
            status: status.as_ref().to_owned(),
            updated_at: finished.map(|saved| SystemTime::from(saved.updated_at)),
        });
        Ok(())
    }

    /// The tasks `user` has scheduled other than `running`, one line each.
    pub(super) async fn scheduled_tasks(&self, user: &User, running: Option<&str>) -> Vec<String> {
        let jobs = match self.store.cron_jobs(Some(user.id())).await {
            Ok(jobs) => jobs,
            Err(error) => {
                log::warn!("gates: unable to list scheduled tasks: {error:#}");
                return Vec::new();
            }
        };
        jobs.into_iter()
            .filter(|job| job.enabled && running != Some(job.id.to_string().as_str()))
            .filter_map(|job| {
                let line = job.task.lines().find(|line| !line.trim().is_empty())?;
                Some(line.trim().chars().take(SCHEDULED_TASK_CHARS).collect())
            })
            .collect()
    }

    /// How a run ends when it is told to stop: shutting down interrupts it.
    pub(super) fn stopped(&self) -> RunStatus {
        if self.shutting_down.load(Ordering::Relaxed) {
            RunStatus::Interrupted
        } else {
            RunStatus::Cancelled
        }
    }
}

/// What an answered turn did before it was stopped.
pub(super) struct Ran<'a> {
    conversation: &'a mut Conversation,
    started: DateTime<Utc>,
    /// The calls that failed.
    failed: HashSet<String>,
    /// Whether a restart picks the turn up again, as it does a chat's.
    resumes: bool,
}

/// The result of an open call when its turn was stopped before it ran.
const NOT_RUN: &str = "Not done: the turn was stopped before this ran.";

/// Saves a turn stopped before the model wrote, from `started` on.
async fn finish_stopped(
    user: &User,
    run: &Run,
    conversation: &Conversation,
    started: DateTime<Utc>,
    calls: &steps::CallNotes,
    status: RunStatus,
) -> Result<Option<SavedTurn>> {
    let saved = steps::steps(
        conversation.entries(),
        Some(started),
        calls,
        &TurnsByTime::new(),
    );
    let turn = FinishedTurn {
        memories: &[],
        context: conversation,
        prompt_tokens: None,
        steps: &saved.steps,
        bump: true,
        carried: TurnRecord::default(),
        thoughts: &saved.thoughts,
    };
    user.finish(run, Some(turn), status).await
}

/// How the user answered the card a resumed turn stopped on.
#[derive(Clone, Copy)]
enum Resume<'a> {
    /// They wrote again instead, so no open call runs.
    Skipped,
    /// The calls the card covered do not run; the others do.
    Denied(&'a HashSet<String>),
    Allowed,
}

/// The result of a call that asks under an ID that an earlier call of its reply used.
const SAME_ID: &str = "Not done: this call has the ID of another call in the same reply, so the \
     user cannot be asked about it. Make it again by itself.";

/// Runs the open calls of a resumed turn as `resume` says, in batches as the agent runs a
/// reply's calls, at most [`bound::AT_ONCE`] at a time; `started` hears of each that runs.
/// Returns the calls closed, with their results in call order, and the first call that asked
/// again: it stays open, and no later batch runs. A paid 3D model settles its own stop, so what
/// it says of the charge is true; dropping it half way would lose what was paid for.
async fn run_open_calls(
    registry: &ToolRegistry,
    open: Vec<ToolCall>,
    resume: Resume<'_>,
    cancel: &CancellationToken,
    started: impl Fn(&ToolCall),
) -> (Vec<(ToolCall, ToolResult)>, Option<Parked>) {
    let mut closed = Vec::with_capacity(open.len());
    let mut parked = None;
    let mut ids = HashSet::new();
    let never = CancellationToken::new();

    for batch in resumed_batches(registry, open) {
        if parked.is_some() {
            break;
        }

        let runs: Vec<_> = batch
            .iter()
            .map(|call| async {
                match resume {
                    Resume::Skipped => ToolResult::success(&call.id, permissions::SKIPPED),
                    Resume::Denied(covered) if covered.contains(&call.id) => {
                        ToolResult::success(&call.id, permissions::DENIED)
                    }
                    Resume::Denied(_) | Resume::Allowed => {
                        started(call);
                        let settles = media::pays(&call.name);
                        let cancel = if settles { &never } else { cancel };
                        registry.execute(call, None, cancel).await
                    }
                }
            })
            .collect();
        let results: Vec<ToolResult> = futures::stream::iter(runs)
            .buffered(bound::AT_ONCE)
            .collect()
            .await;

        for (call, result) in batch.into_iter().zip(results) {
            let is_first = ids.insert(call.id.clone());

            match Parked::from(&call.id, &result) {
                Some(stop) if is_first => {
                    parked.get_or_insert(stop);
                }
                // It asks again after the one before it.
                Some(_) if parked.as_ref().is_some_and(|stop| stop.call_id == call.id) => {}
                // The answer to its card would name an ID that already has a result.
                Some(_) => {
                    let result = ToolResult::failure(&call.id, SAME_ID);
                    closed.push((call, result));
                }
                None => closed.push((call, result)),
            }
        }
    }

    (closed, parked)
}

/// The open calls in batches, as the agent runs a reply's calls: consecutive calls that may run
/// together, and each call that must run alone by itself.
fn resumed_batches(registry: &ToolRegistry, open: Vec<ToolCall>) -> Vec<Vec<ToolCall>> {
    let mut batches = Vec::new();
    let mut together = Vec::new();

    for call in open {
        if registry.is_concurrent(&call) {
            together.push(call);
            continue;
        }

        if !together.is_empty() {
            batches.push(mem::take(&mut together));
        }

        batches.push(vec![call]);
    }

    if !together.is_empty() {
        batches.push(together);
    }

    batches
}

/// The calls the turn's scripts made, by their `js` call.
#[derive(Default)]
struct ScriptedCalls(HashMap<String, Vec<Scripted>>);

impl ScriptedCalls {
    /// Takes the calls that ended from `scripts`, counting them among the turn's own.
    fn take(
        &mut self,
        scripts: &TurnScripts,
        calls: &mut Vec<gates::Call>,
        failed: &mut HashSet<String>,
        sources: &mut ReplySources,
    ) {
        for ScriptCall {
            made,
            success,
            sources: found,
        } in scripts.take()
        {
            let call = &made.call;
            sources.add(&call.name, &found);
            calls.push(gates::Call {
                name: call.name.clone(),
                success,
            });

            if !success {
                failed.insert(call.id.clone());
            }

            let script = tools::js::script_of(&call.id).unwrap_or_default();
            self.0.entry(script.to_owned()).or_default().push(made);
        }
    }
}

/// What the user asked in a turn: its message, then each one sent into it.
fn asked_with(message: &str, steered: &[Taken]) -> String {
    std::iter::once(message)
        .chain(steered.iter().map(|taken| taken.text.as_str()))
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
#[path = "../../tests/app_run_turn.rs"]
mod tests;

impl App {
    /// The tools a turn gets from `web`, the server's own keys and the user's events:
    /// search, web pages, decisions, routes and the events the user's accounts sent.
    pub(super) fn register_server_tools(
        &self,
        registry: &mut ToolRegistry,
        user: &Arc<User>,
        chat: Uuid,
        web: &WebAccess,
        desktop_linked: bool,
    ) {
        if let Some(search) = &web.search {
            registry.register(search.clone());
        }

        if let Some(x_search) = self.x_search_tool(user.id()) {
            registry.register(Arc::new(x_search));
        }

        if let Some(key) = &web.key {
            register_web_tools(registry, key.expose_secret(), desktop_linked);
        }

        if let Some(decision) = user.decision() {
            registry.register(decision);
        }

        if let Some(transitous) = &self.tools.transitous {
            registry.register(Arc::new(tools::GetRouteTool {
                user: user.clone(),
                transitous: transitous.clone(),
                chat,
            }));
        }

        registry.register(Arc::new(events::tools::EventTopicsTool {
            user: user.clone(),
        }));
        registry.register(Arc::new(events::tools::RecentEventsTool {
            user: user.clone(),
        }));
    }
}

/// Who shared `chat` with the user, if anyone. A turn must not run when this
/// cannot tell: the model has to know whose text the chat holds.
pub(super) async fn shared_from(user: &User, chat: Uuid) -> Result<Option<String>> {
    user.shared_from(chat)
        .await
        .context("unable to read who shared the chat")
}

/// `prompt`, and in a chat that `from` shared a line that says so.
pub(super) fn with_shared_line(from: Option<&str>, prompt: String) -> String {
    match from {
        Some(from) => format!("{prompt}\n\n{}", shared_chat::prompt_line(from)),
        None => prompt,
    }
}

/// Adds to `recalled` the memories that `query`, the user's message, brings up,
/// and returns references to the newly added memories for this turn.
/// With `before`, only memories last changed before it come up.
pub(super) async fn recall_for(
    user: &User,
    conversation: &Conversation,
    query: &str,
    chat: Uuid,
    before: Option<DateTime<Utc>>,
    recalled: &mut Vec<memory_context::Recalled>,
) -> Vec<(String, [u8; 32])> {
    let zone = user.zone().await;
    // The last turn gives a short follow-up like "and her address?" its subject.
    let with_context = memory_context::recall_query(query, conversation);
    let has_prior_turns = conversation
        .entries()
        .iter()
        .any(|entry| entry.is_assistant() && !entry.content().trim().is_empty());
    let recall = Recall {
        message: query,
        with_context: &with_context,
        span: memories::mentioned_span(query, Utc::now(), zone),
        chat: Some(chat),
        compacted: memory_context::compacted_at(conversation),
        has_prior_turns,
    };
    let started = std::time::Instant::now();

    match timeout(MEMORY_RECALL_TIMEOUT, user.prompt_memories(&recall)).await {
        Ok(Ok(mut found)) => {
            found.retain(|scored| kept_before(scored.row.changed_at(), before));
            let fresh = memory_context::select(found, recalled, zone);
            let added: Vec<_> = fresh
                .iter()
                .filter_map(memory_context::Recalled::reference)
                .collect();
            log::debug!(
                "automatic memory recall took {}ms, {} added; user={user}",
                started.elapsed().as_millis(),
                fresh.len()
            );
            recalled.extend(fresh);
            memory_context::trim_carried(recalled);
            added
        }
        Ok(Err(_)) => {
            log::warn!("automatic memory recall failed; user={user}");
            Vec::new()
        }
        Err(_) => {
            log::warn!("automatic memory recall timed out; user={user}");
            Vec::new()
        }
    }
}

/// The memories earlier turns of the chat recalled, checked against what the user keeps now;
/// with `before`, those changed from then on count as gone.
pub(super) async fn saved_memories(
    user: &User,
    conversation: &mut Conversation,
    before: Option<DateTime<Utc>>,
) -> Vec<memory_context::Recalled> {
    if !memory_context::has_saved(conversation) {
        return Vec::new();
    }

    let ids = memory_context::saved_ids(conversation);

    match timeout(MEMORY_RECALL_TIMEOUT, user.memories_by_ids(&ids)).await {
        Ok(Ok(mut rows)) => {
            rows.retain(|row| kept_before(row.changed_at(), before));
            let zone = user.zone().await;
            memory_context::activate(conversation, &rows, user.today().await, zone)
        }
        _ => {
            log::warn!("unable to check recalled memories; user={user}");
            memory_context::discard_saved(conversation);
            Vec::new()
        }
    }
}

/// The next of `stream`, or `None` once it gave nothing and the model wrote nothing for `limit`.
/// A tool call's arguments are written without an event of their own.
async fn next_unless_idle<S: Stream + Unpin>(
    stream: &mut S,
    last_heard: &watch::Receiver<Instant>,
    limit: Duration,
) -> Option<Option<S::Item>> {
    let mut until = Instant::now() + limit;

    loop {
        if let Ok(next) = timeout_at(until, stream.next()).await {
            return Some(next);
        }

        until = *last_heard.borrow() + limit;

        if until <= Instant::now() {
            return None;
        }
    }
}

/// How many characters of a routine run's outcome `cron_runs.note` keeps.
const CRON_RUN_NOTE_CHARS: usize = 240;

/// Short single-line summary of how a routine run ended, for `cron_list` debugging.
fn cron_run_note(
    status: RunStatus,
    quiet: bool,
    used_grant: bool,
    told: &str,
    reply: &str,
    parked: Option<&Parked>,
) -> String {
    let raw = match status {
        RunStatus::Waiting => match parked {
            Some(parked) => {
                return format!(
                    "Waiting for approval: {}: {}",
                    parked.approval.app, parked.approval.action
                );
            }
            None => "Waiting for approval",
        },
        RunStatus::Completed if !quiet => told,
        RunStatus::Completed if used_grant => "Ran granted action",
        RunStatus::Completed => reply,
        other => gave_up(other).unwrap_or_else(|| Into::<&'static str>::into(other)),
    };
    let line = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let clipped: String = line.chars().take(CRON_RUN_NOTE_CHARS).collect();
    clipped.trim_end().to_owned()
}
