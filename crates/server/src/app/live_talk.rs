//! `LiveTalk`: live mode on a realtime engine (`crate::voice::realtime`).
//! The engine hears the app's microphone and answers in text; its tool
//! calls run on the user's Mac through the planner's lines, without asking,
//! and a longer job goes to the full assistant in the chat.

use super::{App, DeviceKind, Draws, Message, desktop::MacSession, learning::Capture};
use crate::{
    account::user::User,
    agent::planner::{Driver, End, Hands, Show, Shown, Started, Step},
    app::desktop::MacError,
    memory::memories::did::{self, DoneCall},
    protocol::{
        LiveEngine, LiveEngineInfo, LiveTalkEvent, RunEvent,
        desktop::{Reply, Request},
    },
    store::CreateRun,
    voice::realtime::{BrainError, BrainEvent, BrainSession, CallResult, Setup, ToolSpec},
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use flashmind::core::Conversation;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc::{Receiver, UnboundedSender};
use uuid::Uuid;

/// What the engine is told.
const PROMPT: &str = include_str!("../../prompts/live-realtime.md");
/// What the Mac shows while the engine uses it.
const GOAL: &str = "Live mode";
/// The longest a session runs.
const MAX_SESSION: Duration = Duration::from_secs(30 * 60);

/// Why a session did not run.
#[derive(Debug, thiserror::Error)]
pub enum TalkError {
    #[error("{0}")]
    Brain(#[from] BrainError),
    #[error("too many live sessions at once")]
    Busy,
}

impl App {
    /// The live engines, with whether each is set up here.
    pub fn live_engines(&self, user: &User) -> Vec<LiveEngineInfo> {
        if self.check_voice(user.id()).is_err() {
            return Vec::new();
        }

        self.brains.infos(self.realtime_stt().available())
    }

    /// Runs one `LiveTalk` session until the app stops sending audio, the
    /// engine fails or it runs too long. Audio comes in on `audio`; what the
    /// app is told goes to `out`.
    pub async fn live_talk(
        self: &Arc<Self>,
        user: &Arc<User>,
        engine: LiveEngine,
        pause: Duration,
        chat: Option<Uuid>,
        audio: Receiver<Vec<u8>>,
        out: UnboundedSender<LiveTalkEvent>,
    ) -> Result<(), TalkError> {
        let shared = self.check_voice(user.id()).is_ok();
        let Some(brain) = self.brains.get(engine).filter(|_| shared).cloned() else {
            let _ = out.send(LiveTalkEvent::Unavailable {});
            return Ok(());
        };
        let _slot = self
            .live_transcriptions
            .take(user.id())
            .ok_or(TalkError::Busy)?;
        let instructions = match user.spoken_languages().await {
            Ok(Some(languages)) => format!("{PROMPT}\nThe user speaks: {languages}"),
            _ => PROMPT.to_owned(),
        };
        let session = brain
            .open(Setup {
                instructions,
                tools: tools(),
                pause,
            })
            .await?;
        log::info!("live talk started; user={user} engine={engine:?}");

        let mac = self.screen_of(user.id()).map(|connection| {
            // The user is right there, talking to it: using the Mac asks no one.
            let session = MacSession::new(connection, GOAL.to_owned())
                .with_commands(self.runs_commands_of(user.id()));
            session.allow();
            session
        });
        let hands: &dyn Hands = match &mac {
            Some(mac) => mac,
            None => &NoMac,
        };
        let exchanged = Arc::new(Mutex::new(Exchanged::default()));
        let show = TalkShow(out.clone(), exchanged.clone());
        let shown = Shown::new(&show);
        let mut driver = Driver::new(hands, None, &shown, GOAL);
        let talk = Talk {
            app: self,
            user,
            chat: chat.unwrap_or_else(Uuid::new_v4),
            out: &out,
            exchanged: &exchanged,
            zone: user.zone().await,
        };
        let ended = tokio::time::timeout(
            MAX_SESSION,
            talk.run(session, audio, &mut driver, mac.as_ref()),
        )
        .await;

        if ended.is_err() {
            let _ = out.send(LiveTalkEvent::Failed {
                message: "Live mode ran too long and stopped.".to_owned(),
            });
        }

        if let Some(mac) = &mac {
            mac.end().await;
        }

        talk.remember();
        log::info!("live talk ended; user={user}");
        Ok(())
    }
}

/// One session's loop.
struct Talk<'a> {
    app: &'a Arc<App>,
    user: &'a Arc<User>,
    /// Where a job handed to the assistant goes.
    chat: Uuid,
    out: &'a UnboundedSender<LiveTalkEvent>,
    /// The exchange going on now.
    exchanged: &'a Arc<Mutex<Exchanged>>,
    zone: Tz,
}

impl Talk<'_> {
    async fn run(
        &self,
        session: BrainSession,
        mut audio: Receiver<Vec<u8>>,
        driver: &mut Driver<'_>,
        mac: Option<&MacSession>,
    ) {
        let BrainSession {
            audio: up,
            results,
            mut events,
        } = session;

        loop {
            tokio::select! {
                chunk = audio.recv() => match chunk {
                    // A full engine queue drops a stretch rather than fall behind.
                    Some(pcm) => { let _ = up.try_send(pcm); }
                    None => return,
                },
                event = events.recv() => {
                    let Some(event) = event else { return };

                    match event {
                        BrainEvent::Heard(text) => {
                            self.note(|exchanged| {
                                exchanged.started.get_or_insert_with(Utc::now);
                                push_line(&mut exchanged.heard, &text);
                            });
                            self.tell(LiveTalkEvent::Heard { text });
                        }
                        BrainEvent::SpeechStarted => self.tell(LiveTalkEvent::Interrupted {}),
                        BrainEvent::Text(delta) => {
                            self.note(|exchanged| exchanged.said.push_str(&delta));
                            self.tell(LiveTalkEvent::Text { delta });
                        }
                        BrainEvent::ReplyDone => {
                            self.remember();
                            self.tell(LiveTalkEvent::ReplyDone {});

                            // The next turn works on the app the user means
                            // then, not the one this turn used.
                            if let Some(mac) = mac {
                                mac.end_turn().await;
                            }
                        }
                        BrainEvent::Failed(_) => {
                            self.tell(LiveTalkEvent::Failed {
                                message: "The live engine stopped.".to_owned(),
                            });
                            return;
                        }
                        BrainEvent::Call { id, name, arguments } => {
                            let (output, end) = self.call(&name, &arguments, driver).await;

                            if results.send(CallResult { id, output }).await.is_err() {
                                return;
                            }

                            if end == Some(End::MacStopped) {
                                self.tell(LiveTalkEvent::Failed {
                                    message: "You pressed Stop on the Mac.".to_owned(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    fn tell(&self, event: LiveTalkEvent) {
        let _ = self.out.send(event);
    }

    fn note(&self, change: impl FnOnce(&mut Exchanged)) {
        change(&mut crate::lock(self.exchanged));
    }

    /// Hands the exchange so far to the memory keeper, then starts a new one.
    fn remember(&self) {
        let exchanged = std::mem::take(&mut *crate::lock(self.exchanged));

        if !exchanged.happened() {
            return;
        }

        let app = self.app.clone();
        let user = self.user.clone();
        let chat = self.chat;
        let started = exchanged.started.unwrap_or_else(Utc::now);
        let live = exchanged.lines(self.zone);
        // The talk is not in the chat, so the keeper reads it after the chat as saved.
        tokio::spawn(async move {
            let conversation = match user.context(chat).await {
                Ok(context) => {
                    context.map_or_else(Conversation::new, |context| context.conversation)
                }
                Err(error) => {
                    log::warn!("live talk: unable to read the chat for memory: {error:#}");
                    Conversation::new()
                }
            };
            let repeats_shared = app.newest_repeats_shared(&user, chat).await;
            app.capture_memories(
                &user,
                Capture {
                    chat,
                    conversation,
                    started,
                    descriptions: HashMap::new(),
                    live,
                    repeats_shared,
                },
            );
        });
    }

    /// Runs one tool call; returns its output and how the Mac ended it.
    async fn call(
        &self,
        name: &str,
        arguments: &str,
        driver: &mut Driver<'_>,
    ) -> (String, Option<End>) {
        let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };

        match name {
            "act" => driver.lines(&text("lines")).await,
            "look" => driver.look().await,
            "find" => driver.find(text("words")).await,
            "task" => (self.hand(text("job")).await, None),
            other => (format!("There is no tool {other:?}."), None),
        }
    }

    /// Hands `job` to the full assistant in the chat and streams its reply
    /// to the app as it comes.
    async fn hand(&self, job: String) -> String {
        if job.trim().is_empty() {
            return "Give the job to hand over.".to_owned();
        }

        let message = Message {
            mentions: Vec::new(),
            session_id: self.chat,
            request_id: Uuid::new_v4(),
            message: job,
            bot_id: None,
            cron_id: None,
            scheduled: None,
            always_sent: false,
            woken: None,
            images: Vec::new(),
            files: Vec::new(),
            voice: None,
            spoken: false,
            screen: None,
            answer: None,
            model: None,
            thinking: None,
            origin: DeviceKind::Desktop {},
            platform: None,
            draws: Draws::default(),
            handed: None,
            sight: None,
            resumed: false,
            untrusted: false,
            read_shared: false,
        };
        let run = match self.app.submit(self.user, message).await {
            Ok(CreateRun::Created(run)) => run,
            Ok(_) => {
                return "The assistant is busy with this chat; try again in a moment.".to_owned();
            }
            Err(error) => {
                log::warn!("live talk could not hand a job over: {error:#}");
                return "The assistant could not take it.".to_owned();
            }
        };
        let Some(live) = self.app.live(&run.id).await else {
            return "The assistant finished it already.".to_owned();
        };
        let out = self.out.clone();
        tokio::spawn(async move {
            let mut feed = live.subscribe(0);
            let mut backlog = std::mem::take(&mut feed.backlog).into_iter();
            let _ = out.send(LiveTalkEvent::Text {
                delta: " ".to_owned(),
            });

            loop {
                let event = match backlog.next() {
                    Some(event) => event,
                    None => match feed.live.recv().await {
                        Ok(event) => event,
                        Err(_) => return,
                    },
                };

                match event.event {
                    RunEvent::TextDelta { delta } => {
                        let _ = out.send(LiveTalkEvent::Text { delta });
                    }
                    RunEvent::RunFinished { .. } => {
                        let _ = out.send(LiveTalkEvent::ReplyDone {});
                        return;
                    }
                    _ => {}
                }
            }
        });
        "Handed to the assistant: its answer shows to the user as it comes. Say nothing more \
         about it."
            .to_owned()
    }
}

/// The app is told about steps as they run; the memory keeper reads them after each reply.
struct TalkShow(UnboundedSender<LiveTalkEvent>, Arc<Mutex<Exchanged>>);

/// What one spoken exchange of a session heard, said and did, for the memory keeper.
#[derive(Debug, Default)]
pub(super) struct Exchanged {
    pub(super) started: Option<DateTime<Utc>>,
    pub(super) heard: String,
    pub(super) said: String,
    /// Each step's description, as it started, by step id.
    pub(super) descriptions: HashMap<String, String>,
    pub(super) steps: Vec<(Step, DateTime<Utc>)>,
}

impl Exchanged {
    /// The talk as the memory keeper reads it: what was heard and said, and each step with its time.
    pub(super) fn lines(&self, zone: Tz) -> Vec<String> {
        let mut lines = Vec::new();

        if let Some(started) = self.started {
            lines.push(format!(
                "Started at {}.",
                started.with_timezone(&zone).format("%H:%M")
            ));
        }

        if !self.heard.trim().is_empty() {
            lines.push(format!("The user said: {}", did::redact(self.heard.trim())));
        }

        if !self.said.trim().is_empty() {
            lines.push(format!("Thingy said: {}", did::redact(self.said.trim())));
        }

        lines.extend(
            self.did(zone)
                .into_iter()
                .map(|step| format!("Thingy did: {step}")),
        );
        lines
    }

    /// The "Thingy did" log of its steps in `zone`.
    fn did(&self, zone: Tz) -> Vec<String> {
        let calls: Vec<DoneCall<'_>> = self
            .steps
            .iter()
            .map(|(step, at)| DoneCall {
                name: step.tool.into(),
                args: &step.args,
                description: self.descriptions.get(&step.id).map(String::as_str),
                output: &step.output,
                success: step.success,
                at: *at,
            })
            .collect();
        did::log(&calls, zone)
    }

    /// Whether the user said anything or a step ran.
    fn happened(&self) -> bool {
        !self.heard.trim().is_empty() || !self.steps.is_empty()
    }
}

impl Show for TalkShow {
    fn said(&self, words: &str) {
        let _ = self.0.send(LiveTalkEvent::Text {
            delta: words.to_owned(),
        });
    }

    fn started(&self, step: &Started) {
        crate::lock(&self.1)
            .descriptions
            .insert(step.id.clone(), step.description.clone());
        let _ = self.0.send(LiveTalkEvent::Step {
            id: step.id.clone(),
            description: step.description.clone(),
        });
    }

    fn ended(&self, step: &Step) {
        crate::lock(&self.1).steps.push((step.clone(), Utc::now()));
        let _ = self.0.send(LiveTalkEvent::StepDone {
            id: step.id.clone(),
            success: step.success,
        });
    }
}

/// Adds a line heard to `text`.
fn push_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push('\n');
    }

    text.push_str(line.trim());
}

/// No Mac is linked: every step says so.
struct NoMac;

#[async_trait]
impl Hands for NoMac {
    async fn ask(&self, _: &Request) -> Result<Reply, MacError> {
        Ok(Reply::Failed {
            reason: "no Mac is linked to Thingy right now".to_owned(),
            missing: None,
        })
    }
}

/// The engine's tools.
fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "act",
            description: "Run command lines on the user's Mac, one command a line, each as it \
                          comes: click #N, click \"name\", type \"text\", type #N \"text\", \
                          press cmd+t, scroll down 3, open \"Safari\", wait 500.",
            parameters: json!({
                "type": "object",
                "properties": { "lines": { "type": "string" } },
                "required": ["lines"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "look",
            description: "List the frontmost app's elements, numbered for act.",
            parameters: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        },
        ToolSpec {
            name: "find",
            description: "List the frontmost app's elements whose names hold these words.",
            parameters: json!({
                "type": "object",
                "properties": { "words": { "type": "string" } },
                "required": ["words"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "task",
            description: "Hand a request to the full assistant, with the user's memory, mail, \
                          calendar and apps. Its answer shows to the user by itself.",
            parameters: json!({
                "type": "object",
                "properties": { "job": { "type": "string" } },
                "required": ["job"],
                "additionalProperties": false
            }),
        },
    ]
}
