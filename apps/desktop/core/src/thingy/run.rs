//! Runs: sending a prompt with what is attached, answering an approval,
//! and streaming a run's events to the bar (`BarEvent`) and to what else
//! listens (`Listener`), such as live mode.

pub use crate::approvals::{Asking, Decision, Field};
use crate::{
    chat::{
        history::{
            AnsweredChoice, MapCard, SUGGEST_REPLIES, SentFile, SentImage, SpawnedAgent, TripCard,
            arguments_detail, suggested_replies, tool_step,
        },
        markdown,
        products::ProductCard,
    },
    error::{DesktopError, Result},
    thingy::Thingy,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};
use thingy_proto::{
    ActiveRun, AnswerApproval, ApiError, Chart, Chat, ChatLive, DeleteTurnsFrom, DeviceAnswer,
    DeviceQuery, DeviceResult, Event, GetEvents, GetSession, HistoryEntry, LiveFrame, LiveSource,
    MAX_UPLOAD, Mention, ReasoningLevel, Run, RunEvent, Upload, WebSource, agent_of_step,
    client::Replies,
};
use thingy_proto::{
    AnswerChoice, AnswerSecret, ChoiceAnswer, ChoiceOption, CommandSession, SecretAnswer,
    SecretText, SessionHost,
};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

const NOT_HERE: &str = "not available on desktop";
/// Images one message may carry, as many as the server takes.
pub const MAX_IMAGES: usize = 8;
/// The first and longest pause between tries to open a run's stream again
/// after it dropped. It is tried until the server is back.
const FIRST_PAUSE: Duration = Duration::from_millis(500);
const LAST_PAUSE: Duration = Duration::from_secs(5);
/// How long a run's stream may stay quiet before it is opened again from
/// the last event: a connection that died without closing sends nothing,
/// and a run still working quietly loses nothing by it.
const QUIET: Duration = Duration::from_secs(60);
/// How long opening a run's stream may take before the server counts as
/// out of reach.
const OPENING: Duration = Duration::from_secs(30);
/// The status of a run a server restart cut off; the server picks it up
/// again as a new run of the same chat.
const CUT_OFF: &str = "interrupted";

/// Where a followed run's stream opens again from.
enum RunSource {
    /// A prompt sent from here, before its run said its id: sent again
    /// with the same request id, which follows the run it started.
    Chat(Box<Chat>),
    /// As `Chat`, for a question about what the user shows live.
    Live(Box<ChatLive>),
    /// A run by id.
    Run(String),
}

/// A question about what the user shows live, with the pictures of it.
#[derive(Debug, Clone)]
pub struct LiveAsk {
    pub message: String,
    pub source: LiveSource,
    /// Oldest first, at least one.
    pub frames: Vec<LiveFrame>,
    /// Said aloud rather than typed.
    pub spoken: bool,
}

impl LiveAsk {
    fn request(self, session_id: Uuid) -> ChatLive {
        ChatLive {
            session_id,
            request_id: Uuid::new_v4(),
            message: self.message,
            source: self.source,
            frames: self.frames,
            spoken: self.spoken,
            platform: Some(crate::link::current_platform()),
            thinking_pick: None,
            model_pick: None,
            secrets: true,
            choices: true,
            browser: true,
            trips: true,
            openui: true,
            read_shared: true,
            tool_arguments: true,
        }
    }
}

/// Whether `e` passes once the server is back: the connection dropped or
/// could not open, or the server was restarting.
fn passing(e: &DesktopError) -> bool {
    match e {
        DesktopError::Other(_) => true,
        DesktopError::Api(api) => api.is_restarting(),
        _ => false,
    }
}

/// Where the prompt of a run the bar follows was sent from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Here,
    /// On another device, which answers the run's device queries itself.
    Elsewhere,
}

/// What the bar draws while a run streams.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BarEvent {
    Started {
        run_id: String,
        session_id: String,
    },
    /// The text the reply writes now, as sanitized HTML: what came since
    /// it last thought or called a tool. `segment` counts those pieces of
    /// text from 0, so a new one starts after the steps before it.
    Text {
        segment: u32,
        html: String,
    },
    Reasoning {
        delta: String,
    },
    ToolStarted {
        call_id: String,
        name: String,
        description: String,
        /// The `spawn_agent` call whose agent made this call, `None` for a
        /// call of the turn itself.
        parent: Option<String>,
    },
    /// What call `call_id` was called with, as `history::arguments_detail`
    /// shows it.
    ToolArguments {
        call_id: String,
        arguments: String,
    },
    /// The model and whole task of the agent of `spawn_agent` call `call_id`.
    AgentStarted {
        call_id: String,
        model: String,
        task: String,
    },
    ToolResult {
        call_id: String,
        name: String,
        success: bool,
        /// As for `ToolStarted`.
        parent: Option<String>,
        /// A `spawn_agent` result's agent.
        agent: Option<Box<SpawnedAgent>>,
        file: Option<Box<SentFile>>,
        /// A `send_image` result's pictures.
        images: Vec<SentImage>,
        /// A `show_products` result's cards.
        products: Option<Vec<ProductCard>>,
        /// A `show_cards` result's cards, as HTML.
        cards: Option<String>,
        /// A `show_chart` or `show_stock_chart` result's chart, boxed to
        /// keep the event small.
        chart: Option<Box<Chart>>,
        /// An `open_maps` result's places.
        map: Option<MapCard>,
        /// A `show_route` result's trip.
        trip: Option<TripCard>,
        /// A `code_agent` result's text, which names the session the bar
        /// shows a card for.
        code_agent: Option<String>,
        /// An `ask_user` result's answered card.
        choice: Option<Box<AnsweredChoice>>,
        /// What the call returned, as `history::detail` shows it.
        output: String,
    },
    /// The web pages the reply used, for the chips under it.
    Sources {
        sources: Vec<WebSource>,
    },
    /// Follow-ups to offer under the reply.
    Replies {
        replies: Vec<String>,
    },
    Approval {
        query_id: String,
        app: String,
        action: String,
        fields: Vec<Field>,
        arguments: String,
    },
    /// The assistant asks for a secret for command session `session`, which
    /// runs `command` in `cwd` (empty when not given) on `host`.
    Secret {
        run_id: String,
        query_id: String,
        prompt: String,
        session: CommandSession,
        host: SessionHost,
        command: String,
        cwd: String,
    },
    /// The assistant asks `question` and waits for one of `options`, or
    /// several when `multi_select`, or words of the user's own.
    Choice {
        run_id: String,
        query_id: String,
        question: String,
        options: Vec<ChoiceOption>,
        multi_select: bool,
    },
    /// What the user said, once the server transcribed a spoken message.
    Transcript {
        text: String,
    },
    Error {
        message: String,
    },
    Finished {
        status: String,
    },
    /// The reply can hold text of a chat that another person shared, the part
    /// that came already too.
    ReadShared,
    /// The agent summarizes the chat's older messages before it goes on.
    Compacting,
    /// It is done summarizing.
    Compacted,
    /// Whether the server can be reached while the run is followed.
    Connection {
        reach: Reach,
    },
}

/// Whether a followed run's server answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Its stream could not be opened again; it is tried until it opens.
    Lost,
    /// It opened again after it was lost.
    Back,
}

/// What a followed run's connection says when it changes: lost on the first
/// try that fails, back on the first that opens after.
#[derive(Debug, Default)]
pub(crate) struct Reaching {
    lost: bool,
}

impl Reaching {
    /// A try to open the stream failed.
    pub(crate) fn failed(&mut self) -> Option<BarEvent> {
        (!mem::replace(&mut self.lost, true)).then_some(BarEvent::Connection { reach: Reach::Lost })
    }

    /// The stream opened.
    pub(crate) fn opened(&mut self) -> Option<BarEvent> {
        mem::take(&mut self.lost).then_some(BarEvent::Connection { reach: Reach::Back })
    }
}

/// An image the bar attaches to a message, as a `data:image/...;base64,`
/// URI.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "String")]
pub struct DataImage(String);

impl TryFrom<String> for DataImage {
    type Error = DesktopError;

    fn try_from(uri: String) -> Result<Self> {
        if !uri.starts_with("data:image/") || !uri.contains(";base64,") {
            return Err(DesktopError::BadRequest("not an image".into()));
        }

        Ok(Self(uri))
    }
}

/// A file other than a picture the bar attaches to a message, its bytes in
/// base64.
#[derive(Debug, Clone, Deserialize)]
pub struct FileUpload {
    pub name: String,
    pub mime: String,
    pub data: String,
}

/// What the user sends: the prompt and what is attached to it.
pub struct Sent {
    pub message: String,
    pub images: Vec<DataImage>,
    pub files: Vec<FileUpload>,
    /// What the user picked in the `@` menu.
    pub mentions: Vec<Mention>,
    /// A spoken message, which the server transcribes into `message`.
    pub voice: Option<Upload>,
    /// Said aloud in live mode.
    pub spoken: bool,
    /// What the Mac showed when it was said, for live mode to act on.
    pub screen: Option<thingy_proto::desktop::Tree>,
    /// The thinking level the user fixed for the chat; `None` uses Settings > Models > Chat.
    pub thinking: Option<ReasoningLevel>,
    /// The OpenRouter model id picked for this turn; `None` uses Settings > Models > Chat.
    pub model: Option<String>,
    /// Optional custom bot id when starting a new bot chat.
    pub bot_id: Option<String>,
}

impl Sent {
    /// Just words, as Retry sends a prompt again.
    fn text(message: String, thinking: Option<ReasoningLevel>, model: Option<String>) -> Self {
        Self {
            message,
            mentions: Vec::new(),
            images: Vec::new(),
            files: Vec::new(),
            voice: None,
            spoken: false,
            screen: None,
            thinking,
            model,
            bot_id: None,
        }
    }

    /// The request that sends this to `session_id`, with its pictures and files read.
    fn request(self, session_id: Uuid) -> Result<Chat> {
        let images = image_uris(self.images)?;
        let files = uploads(self.files)?;
        Ok(Chat {
            session_id,
            request_id: Uuid::new_v4(),
            message: self.message,
            images,
            // Settings > Models > Chat is used unless the user overrode them per turn.
            model: None,
            thinking: None,
            thinking_pick: self.thinking,
            model_pick: self.model,
            platform: Some(crate::link::current_platform()),
            files,
            mentions: self.mentions,
            research: false,
            voice: self.voice,
            spoken: self.spoken,
            screen: self.screen,
            progress: true,
            secrets: true,
            choices: true,
            bot_id: self.bot_id,
            agents: true,
            read_shared: true,
            tool_arguments: true,
            browser: true,
            trips: true,
            openui: true,
        })
    }
}

/// Where a followed run's events go: the bar draws them, and a listener,
/// such as live mode reading the reply out, may hear the run too.
pub struct RunSink<'a> {
    show: Box<dyn FnMut(BarEvent) -> bool + Send + 'a>,
    listener: Option<&'a dyn Listener>,
}

impl<'a> RunSink<'a> {
    /// Draws each event with `show`, which returns false once nothing
    /// draws them any more; that stops following the run.
    pub fn new(show: impl FnMut(BarEvent) -> bool + Send + 'a) -> Self {
        Self {
            show: Box::new(show),
            listener: None,
        }
    }

    /// Also tells `listener` of the run, when there is one.
    pub fn heard_by(self, listener: Option<&'a dyn Listener>) -> Self {
        Self { listener, ..self }
    }
}

/// What a listener hears of a run as it streams, each before the bar draws
/// it. Hearing must never wait, so the bar is never held up.
pub trait Listener: Sync {
    /// The run started, with its id, so it can be cancelled.
    fn started(&self, _run_id: &str) {}
    /// The reply can hold text that another person shared.
    fn read_shared(&self) {}
    /// More of the reply's text, as the model writes it.
    fn text(&self, _delta: &str) {}
    /// A tool step started.
    fn tool_started(&self, _name: &str, _description: &str) {}
    /// A tool step ended with `output`.
    fn tool_result(&self, _name: &str, _output: &str, _success: bool) {}
    /// The run waits for the user to allow an action.
    fn approval(&self, _asking: &Asking) {}
    /// The run, or the stream of it, failed.
    fn failed(&self, _failure: Failure) {}
    /// The run finished with this status, such as `completed`, `waiting`
    /// for an approval, or `cancelled`.
    fn finished(&self, _status: &str) {}
}

/// The listener of a run nobody else hears.
struct Unheard;

impl Listener for Unheard {}

/// Why a run failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The server said why, in words for the user, such as running out of
    /// model credits.
    Told(String),
    /// The request or its stream broke; the message is for the log.
    Lost(String),
}

/// The files as `Chat` takes them, or an error past `MAX_UPLOAD` in all.
pub fn uploads(files: Vec<FileUpload>) -> Result<Vec<Upload>> {
    let mut total = 0;
    let mut out = Vec::with_capacity(files.len());

    for file in files {
        let data = STANDARD
            .decode(file.data.as_bytes())
            .map_err(|_| DesktopError::BadRequest(format!("{} could not be read", file.name)))?;
        total += data.len();

        if total > MAX_UPLOAD {
            return Err(DesktopError::BadRequest(format!(
                "files up to {} MB in one message",
                MAX_UPLOAD >> 20
            )));
        }

        out.push(Upload {
            name: file.name,
            mime: file.mime,
            data,
        });
    }

    Ok(out)
}

/// The URIs `Chat` takes, or an error past `MAX_IMAGES`.
pub fn image_uris(images: Vec<DataImage>) -> Result<Vec<String>> {
    if images.len() > MAX_IMAGES {
        return Err(DesktopError::BadRequest(format!(
            "up to {MAX_IMAGES} images in one message"
        )));
    }

    Ok(images.into_iter().map(|image| image.0).collect())
}

/// The chat a message goes to: `session` when it names one, else a new one.
pub fn chat_id(session: Option<&str>) -> Uuid {
    session
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or_else(Uuid::new_v4)
}

/// The request that follows run `run_id` after event `seq`.
fn events_of(run_id: String, seq: i64) -> GetEvents {
    GetEvents {
        run_id,
        after: seq,
        progress: true,
        secrets: true,
        choices: true,
        agents: true,
        read_shared: true,
        tool_arguments: true,
    }
}

/// `session` as the chat id a request takes.
pub fn session_uuid(session: &str) -> Result<Uuid> {
    Uuid::parse_str(session).map_err(|_| DesktopError::BadRequest("bad session".into()))
}

impl Thingy {
    /// Sends `sent` to `session_id` and streams the run into `sink`,
    /// leaving the bar's chat as it is. Returns the reply's text.
    pub async fn post(&self, session_id: Uuid, sent: Sent, sink: RunSink<'_>) -> Result<String> {
        let chat = sent.request(session_id)?;
        let session = session_id.to_string();
        let from = RunSource::Chat(Box::new(chat));
        let replies = self.first_open(&from).await?;
        Ok(self
            .follow(replies, from, Some(session), sink, Asked::Here)
            .await)
    }

    /// Asks `ask` in chat `session_id` and streams the run into `sink`, as
    /// `post` does.
    pub async fn post_live(
        &self,
        session_id: Uuid,
        ask: LiveAsk,
        sink: RunSink<'_>,
    ) -> Result<String> {
        let from = RunSource::Live(Box::new(ask.request(session_id)));
        let replies = self.first_open(&from).await?;
        Ok(self
            .follow(
                replies,
                from,
                Some(session_id.to_string()),
                sink,
                Asked::Here,
            )
            .await)
    }

    /// Opens `from`'s stream after event `seq`. Taking too long counts as
    /// the server being out of reach.
    async fn open(&self, from: &RunSource, seq: i64) -> Result<Replies<Event>> {
        let opening = async {
            match from {
                // The same request id follows the run it started, if any.
                RunSource::Chat(chat) => self.stream(chat.as_ref().clone()).await,
                RunSource::Live(chat) => self.stream(chat.as_ref().clone()).await,
                RunSource::Run(run_id) => {
                    let more = events_of(run_id.clone(), seq);
                    self.stream(more).await
                }
            }
        };

        match timeout(OPENING, opening).await {
            Ok(opened) => opened,
            Err(_) => Err(DesktopError::Other(anyhow::anyhow!(
                "the server did not answer in {} seconds",
                OPENING.as_secs()
            ))),
        }
    }

    /// `from`'s stream from its start; `None` while the server is out of
    /// reach, which `follow` keeps trying.
    async fn first_open(&self, from: &RunSource) -> Result<Option<Replies<Event>>> {
        match self.open(from, 0).await {
            Ok(replies) => Ok(Some(replies)),
            Err(e) if passing(&e) => {
                log::info!("the server is out of reach for a new run: {e}");
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Sends `prompt` of the session again, after removing it and every
    /// turn after it. A prompt the server never kept is just sent. Pictures
    /// and files sent with it are not resent.
    pub async fn rerun(&self, session: String, prompt: Retried, sink: RunSink<'_>) -> Result<()> {
        let prompts = self.saved_prompts(session.clone()).await?;

        if let Some(timestamp) = retried_at(&prompts, &prompt) {
            self.call(DeleteTurnsFrom {
                session_id: session.clone(),
                timestamp,
            })
            .await?;
        }

        let sent = Sent {
            mentions: prompt.mentions,
            ..Sent::text(prompt.text, prompt.thinking, prompt.model)
        };
        self.post(chat_id(Some(&session)), sent, sink).await?;
        Ok(())
    }

    /// The prompts of chat `id` the server has, oldest first; none for a
    /// chat it does not have. Asks the server, as this computer's copy of
    /// the chat can lack a prompt sent just now.
    pub async fn saved_prompts(&self, id: String) -> Result<Vec<SavedPrompt>> {
        let entries = match self.call(GetSession { id, slim: true }).await {
            Ok(entries) => entries,
            Err(DesktopError::Api(ApiError::NotFound {})) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };

        Ok(entries
            .into_iter()
            .filter_map(|entry| match entry {
                HistoryEntry::User {
                    content, timestamp, ..
                } => Some(SavedPrompt {
                    at: timestamp,
                    text: content,
                }),
                _ => None,
            })
            .collect())
    }

    /// Answers an approval card and returns the id of the run it resumes.
    pub async fn approve(
        &self,
        session: &str,
        query_id: String,
        decision: Decision,
    ) -> Result<String> {
        let run = self
            .call(AnswerApproval {
                session_id: session_uuid(session)?,
                query_id,
                decision: decision.into(),
                for_session: decision.for_session(),
                secrets: true,
                choices: true,
                browser: true,
                trips: true,
                openui: true,
            })
            .await?;
        Ok(run.id)
    }

    /// Answers secret card `query_id` of run `run_id`: `None` cancels it. A
    /// secret for a Mac session is typed into it here and never leaves this
    /// Mac; one for a server session goes to the server, which types it in.
    /// Returns whether the run was still waiting.
    pub async fn answer_secret(
        &self,
        run_id: String,
        query_id: String,
        session: CommandSession,
        secret: Option<SecretString>,
    ) -> Result<bool> {
        let answer = match (secret, session.host) {
            (None, _) => SecretAnswer::Cancelled {},
            (Some(secret), SessionHost::Mac) => {
                let chars = crate::desktop::sessions::write_secret(session.number, secret)
                    .await
                    .map_err(DesktopError::BadRequest)?;
                SecretAnswer::Sent {
                    chars: u32::try_from(chars).unwrap_or(u32::MAX),
                }
            }
            (Some(secret), SessionHost::Server) => SecretAnswer::Typed {
                secret: SecretText::new(secret.expose_secret()),
            },
        };

        self.call(AnswerSecret {
            run_id,
            query_id,
            answer,
        })
        .await
    }

    /// Answers choice card `query_id` of run `run_id`. Returns whether the
    /// run was still waiting.
    pub async fn answer_choice(
        &self,
        run_id: String,
        query_id: String,
        answer: ChoiceAnswer,
    ) -> Result<bool> {
        self.call(AnswerChoice {
            run_id,
            query_id,
            answer,
        })
        .await
    }

    /// Streams run `run_id`, resumed by an answer given here, into `sink`.
    pub async fn follow_answered(&self, run_id: String, sink: RunSink<'_>) -> Result<()> {
        let from = RunSource::Run(run_id);
        let replies = self.first_open(&from).await?;
        self.follow(replies, from, None, sink, Asked::Here).await;
        Ok(())
    }

    /// The run going on in `session`, started here or on another device.
    pub async fn active_run(&self, session: &str) -> Result<Option<String>> {
        Ok(self.active_run_info(session).await?.map(|run| run.id))
    }

    /// The run going on in `session`, including its routine label when scheduled.
    pub async fn active_run_info(&self, session: &str) -> Result<Option<Run>> {
        let session_id = session_uuid(session)?;
        self.call(ActiveRun { session_id }).await
    }

    /// Streams run `run_id` from its start, for a chat that another device
    /// asked in.
    pub async fn follow_run(&self, run_id: String, sink: RunSink<'_>) -> Result<()> {
        let from = RunSource::Run(run_id);
        let replies = self.first_open(&from).await?;
        self.follow(replies, from, None, sink, Asked::Elsewhere)
            .await;
        Ok(())
    }

    /// The run the server started in `session` in place of `cut`, one a
    /// restart cut off, once it is back.
    async fn picked_up(&self, session: Option<&str>, cut: &str) -> Option<String> {
        let session = session?;

        match self.active_run(session).await {
            Ok(Some(run)) if run != cut => Some(run),
            Ok(_) => None,
            Err(e) => {
                log::info!("looking for the run that picks up a cut off one: {e}");
                None
            }
        }
    }

    /// Streams the run into `sink` until it finishes, and returns the
    /// reply's text. A stream cut off, as a server restart or a network
    /// change does, or quiet for too long, is opened again from `from`
    /// after the last event, until the server is back: `sink` hears when
    /// it is out of reach and when it is back. A run the restart cut off
    /// goes on in the run the server picks it up with. `session` is the
    /// run's chat, when known before the run says it.
    async fn follow(
        &self,
        mut replies: Option<Replies<Event>>,
        mut from: RunSource,
        mut session: Option<String>,
        sink: RunSink<'_>,
        asked: Asked,
    ) -> String {
        let RunSink { mut show, listener } = sink;
        let hear: &dyn Listener = match listener {
            Some(listener) => listener,
            None => &Unheard,
        };
        let mut text = String::new();
        // The piece of text being written, its number, and whether a
        // thought or a tool call came since, which ends it.
        let mut piece = String::new();
        let mut segment = 0;
        let mut broken = false;
        let mut run_id = match &from {
            RunSource::Run(id) => id.clone(),
            RunSource::Chat(_) | RunSource::Live(_) => String::new(),
        };
        let mut seq = 0;
        let mut reaching = Reaching::default();
        let mut pause = FIRST_PAUSE;
        // Why the stream could not be followed any more, for the bar.
        let mut failure: Option<DesktopError> = None;

        loop {
            let Some(stream) = replies.as_mut() else {
                match self.open(&from, seq).await {
                    Ok(opened) => {
                        replies = Some(opened);
                        pause = FIRST_PAUSE;

                        if let Some(back) = reaching.opened()
                            && !show(back)
                        {
                            break;
                        }
                    }
                    Err(e) if passing(&e) => {
                        log::info!("following a run again: {e}");

                        if let Some(lost) = reaching.failed()
                            && !show(lost)
                        {
                            break;
                        }

                        sleep(pause).await;
                        pause = (pause * 2).min(LAST_PAUSE);
                    }
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
                continue;
            };
            // A prompt not yet started is not sent again for being quiet:
            // a spoken one is transcribed first, and sent again would be
            // transcribed again.
            let next = if run_id.is_empty() {
                Ok(stream.next().await)
            } else {
                timeout(QUIET, stream.next()).await
            };
            let event = match next {
                Ok(Ok(Some(event))) => {
                    seq = event.seq;
                    event.event
                }
                Ok(Ok(None)) if run_id.is_empty() => break,
                // The server ends a stream after a while; a run still going
                // is picked up again from the last event. So is one quiet
                // for long, whose connection may be gone.
                Ok(Ok(None)) | Err(_) => {
                    replies = None;
                    continue;
                }
                // So is one cut off, as by a server restart.
                Ok(Err(e)) => match self.failed(e) {
                    error if passing(&error) => {
                        log::info!("lost a run's stream, following it again: {error}");
                        replies = None;
                        continue;
                    }
                    error => {
                        failure = Some(error);
                        break;
                    }
                },
            };
            let out = match event {
                RunEvent::RunStarted {
                    run_id: id,
                    session_id,
                } => {
                    run_id.clone_from(&id);
                    from = RunSource::Run(id.clone());
                    session = Some(session_id.clone());
                    hear.started(&id);
                    BarEvent::Started {
                        run_id: id,
                        session_id,
                    }
                }
                RunEvent::TextDelta { delta } => {
                    text.push_str(&delta);

                    if mem::take(&mut broken) {
                        segment += 1;
                        piece.clear();
                    }

                    piece.push_str(&delta);
                    hear.text(&delta);
                    BarEvent::Text {
                        segment,
                        html: markdown::to_html(&piece),
                    }
                }
                RunEvent::ReasoningDelta { delta } => {
                    broken |= !piece.is_empty();
                    BarEvent::Reasoning { delta }
                }
                RunEvent::ToolStarted { name, .. } if name == SUGGEST_REPLIES => continue,
                RunEvent::ToolStarted {
                    name,
                    call_id,
                    description,
                } => {
                    let parent = agent_of_step(&call_id).map(str::to_owned);
                    broken |= !piece.is_empty();
                    // Live mode tells of the turn's own calls, not its agents'.
                    if parent.is_none() {
                        hear.tool_started(&name, &description);
                    }
                    BarEvent::ToolStarted {
                        call_id,
                        name,
                        description,
                        parent,
                    }
                }
                RunEvent::ToolResult { name, output, .. } if name == SUGGEST_REPLIES => {
                    match suggested_replies(&output) {
                        Some(replies) => BarEvent::Replies { replies },
                        None => continue,
                    }
                }
                RunEvent::ToolResult {
                    name,
                    call_id,
                    success,
                    output,
                } => {
                    let step = tool_step(&name, &call_id, &output, success);
                    let parent = agent_of_step(&call_id).map(str::to_owned);

                    if parent.is_none() {
                        hear.tool_result(&name, &output, success);
                    }

                    BarEvent::ToolResult {
                        parent,
                        agent: step.agent,
                        code_agent: step.code_agent,
                        file: step.file.map(Box::new),
                        images: step.images,
                        products: step.products,
                        cards: step.cards,
                        chart: step.chart.map(Box::new),
                        map: step.map,
                        trip: step.trip,
                        choice: step.choice.map(Box::new),
                        output: step.output,
                        call_id,
                        name,
                        success,
                    }
                }
                RunEvent::DeviceQuery { query_id, query } => match query {
                    DeviceQuery::Approve { approval } => {
                        let asking = Asking {
                            query_id,
                            app: approval.app,
                            action: approval.action,
                            fields: approval.fields.into_iter().map(Field::from).collect(),
                            arguments: approval.arguments,
                        };
                        hear.approval(&asking);
                        BarEvent::Approval {
                            query_id: asking.query_id,
                            app: asking.app,
                            action: asking.action,
                            fields: asking.fields,
                            arguments: asking.arguments,
                        }
                    }
                    DeviceQuery::Choice { ask } => BarEvent::Choice {
                        run_id: run_id.clone(),
                        query_id,
                        question: ask.question,
                        options: ask.options,
                        multi_select: ask.multi_select,
                    },
                    DeviceQuery::Secret { ask } => {
                        // A Mac session's card shows what this Mac runs, not
                        // what the server says it runs.
                        let (command, cwd) = match ask.session.host {
                            SessionHost::Mac => {
                                crate::desktop::sessions::describe(ask.session.number)
                                    .unwrap_or((ask.command, ask.cwd))
                            }
                            SessionHost::Server => (ask.command, ask.cwd),
                        };
                        BarEvent::Secret {
                            run_id: run_id.clone(),
                            query_id,
                            prompt: ask.prompt,
                            session: ask.session,
                            host: ask.session.host,
                            command,
                            cwd,
                        }
                    }
                    // Another device's run asks that device, not this one.
                    _ if asked == Asked::Elsewhere => continue,
                    // The server leaves phone tools out of desktop runs; this
                    // answers any that slip through.
                    _ => {
                        let answer = DeviceResult {
                            run_id: run_id.clone(),
                            query_id,
                            answer: DeviceAnswer::Err {
                                message: NOT_HERE.into(),
                            },
                        };

                        if let Err(e) = self.call(answer).await {
                            log::warn!("answering a phone query: {e}");
                        }
                        continue;
                    }
                },
                RunEvent::Error { message } => {
                    hear.failed(Failure::Told(message.clone()));
                    BarEvent::Error { message }
                }
                RunEvent::RunFinished { status, .. } => {
                    // The server picked the turn up again after a restart:
                    // it goes on in the same place.
                    if status == CUT_OFF
                        && let Some(next) = self.picked_up(session.as_deref(), &run_id).await
                    {
                        log::info!("following the run that picks up a cut off one");
                        run_id.clone_from(&next);
                        from = RunSource::Run(next);
                        // Its text starts a new piece, as after a tool call.
                        broken |= !piece.is_empty();
                        seq = 0;
                        replies = None;
                        continue;
                    }

                    hear.finished(&status);
                    BarEvent::Finished { status }
                }
                RunEvent::AgentStarted {
                    call_id,
                    model,
                    task,
                } => BarEvent::AgentStarted {
                    call_id,
                    model,
                    task,
                },
                RunEvent::ToolArguments { call_id, arguments } => BarEvent::ToolArguments {
                    call_id,
                    arguments: arguments_detail(&arguments),
                },
                RunEvent::Compacting {} => BarEvent::Compacting,
                RunEvent::Compacted {} => BarEvent::Compacted,
                RunEvent::Transcript { text } => BarEvent::Transcript { text },
                RunEvent::Sources { sources } => BarEvent::Sources { sources },
                RunEvent::Usage { .. }
                | RunEvent::MemoryScore { .. }
                | RunEvent::AutoPicked { .. } => continue,
                RunEvent::ReadShared {} => {
                    hear.read_shared();
                    BarEvent::ReadShared
                }
            };
            let finished = matches!(out, BarEvent::Finished { .. });

            if !show(out) || finished {
                break;
            }
        }

        if let Some(e) = failure {
            let message = e.to_string();
            hear.failed(Failure::Lost(message.clone()));
            // The bar may have closed; the run ends either way.
            show(BarEvent::Error { message });
        }

        text
    }
}

/// A prompt Retry sends again, as the chat shows it.
#[derive(Debug, Clone, Deserialize)]
pub struct Retried {
    /// The server's time for the prompt, in milliseconds, once the chat
    /// has it from the server; a prompt drawn as it was sent has none yet.
    pub at: Option<i64>,
    pub text: String,
    /// What the user picked in the `@` menu for it.
    pub mentions: Vec<Mention>,
    /// The thinking level the user fixed for the chat; `None` uses Settings > Models > Chat.
    pub thinking: Option<ReasoningLevel>,
    /// The OpenRouter model id picked for this turn; `None` uses Settings > Models > Chat.
    pub model: Option<String>,
}

/// A prompt the server keeps: its time there, in milliseconds, and its words.
#[derive(Debug, Clone, Serialize)]
pub struct SavedPrompt {
    pub at: i64,
    pub text: String,
}

/// The time of the one of `prompts` that is `prompt`: the one at its
/// time, else the newest with its words. `None` when the server has no such
/// prompt, as for one whose turn could not be saved.
fn retried_at(prompts: &[SavedPrompt], prompt: &Retried) -> Option<i64> {
    if let Some(at) = prompt.at
        && prompts.iter().any(|saved| saved.at == at)
    {
        return Some(at);
    }

    let text = prompt.text.trim();
    prompts
        .iter()
        .rev()
        .find(|saved| saved.text.trim() == text)
        .map(|saved| saved.at)
}

#[cfg(test)]
#[path = "../tests/thingy_run.rs"]
mod tests;
