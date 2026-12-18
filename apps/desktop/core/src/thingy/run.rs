//! Runs: sending a prompt with what is attached, answering an approval,
//! and streaming a run's events to the bar (`BarEvent`) and to what else
//! listens (`Listener`), such as live mode.

pub use crate::approvals::{Asking, Decision, Field};
use crate::{
    chat::{
        history::{
            SUGGEST_REPLIES, SentFile, SentImage, SpawnedAgent, suggested_replies, tool_step,
        },
        markdown,
        products::ProductCard,
    },
    error::{DesktopError, Result},
    thingy::Thingy,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};
use thingy_proto::{
    ActiveRun, AnswerApproval, Chart, Chat, DeleteTurnsFrom, DeviceAnswer, DeviceQuery,
    DeviceResult, Event, GetEvents, GetSession, HistoryEntry, MAX_UPLOAD, Platform, RunEvent,
    Upload, WebSource, agent_of_step, client::Replies,
};
use tokio::time::{Instant, sleep};
use uuid::Uuid;

const NOT_HERE: &str = "not available on desktop";
/// Images one message may carry, as many as the server takes.
pub const MAX_IMAGES: usize = 8;
/// How long a run's stream is opened again after its connection drops,
/// long enough for a server restart.
const RECONNECT: Duration = Duration::from_secs(90);
/// The first and longest pause between tries to open it.
const FIRST_PAUSE: Duration = Duration::from_millis(500);
const LAST_PAUSE: Duration = Duration::from_secs(5);

/// Where a followed run's stream opens again from.
enum RunSource {
    /// A prompt sent from here, before its run said its id: sent again
    /// with the same request id, which follows the run it started.
    Chat(Box<Chat>),
    /// A run by id.
    Run(String),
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
        /// The same piece as Markdown, for a shell that draws it natively.
        /// Left out of the JSON, which carries `html`.
        #[serde(skip)]
        text: String,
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
    ToolResult {
        call_id: String,
        name: String,
        success: bool,
        /// As for `ToolStarted`.
        parent: Option<String>,
        /// A `spawn_agent` result's agent.
        agent: Option<Box<SpawnedAgent>>,
        file: Option<SentFile>,
        /// A `send_image` result's pictures.
        images: Vec<SentImage>,
        /// A `show_products` result's cards.
        products: Option<Vec<ProductCard>>,
        /// A `show_cards` result's cards, as HTML.
        cards: Option<String>,
        /// A `show_chart` or `show_stock_chart` result's chart, boxed to
        /// keep the event small.
        chart: Option<Box<Chart>>,
        /// A `code_agent` result's text, which names the session the bar
        /// shows a card for.
        code_agent: Option<String>,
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
    /// A spoken message, which the server transcribes into `message`.
    pub voice: Option<Upload>,
    /// Said aloud in live mode.
    pub spoken: bool,
    /// What the Mac showed when it was said, for live mode to act on.
    pub screen: Option<thingy_proto::desktop::Tree>,
}

impl Sent {
    /// Just words, as Retry sends a prompt again.
    fn text(message: String) -> Self {
        Self {
            message,
            images: Vec::new(),
            files: Vec::new(),
            voice: None,
            spoken: false,
            screen: None,
        }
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

/// `session` as the chat id a request takes.
pub fn session_uuid(session: &str) -> Result<Uuid> {
    Uuid::parse_str(session).map_err(|_| DesktopError::BadRequest("bad session".into()))
}

impl Thingy {
    /// Sends `sent` to `session_id` and streams the run into `sink`,
    /// leaving the bar's chat as it is. Returns the reply's text.
    pub async fn post(&self, session_id: Uuid, sent: Sent, sink: RunSink<'_>) -> Result<String> {
        let images = image_uris(sent.images)?;
        let files = uploads(sent.files)?;
        let chat = Chat {
            session_id,
            request_id: Uuid::new_v4(),
            message: sent.message,
            images,
            // The server picks the model and thinking.
            model: None,
            thinking: None,
            platform: Some(Platform::Macos {}),
            files,
            research: false,
            voice: sent.voice,
            spoken: sent.spoken,
            screen: sent.screen,
        };
        let from = RunSource::Chat(Box::new(chat));
        let replies = self.reopen(&from, 0, Instant::now() + RECONNECT).await?;
        Ok(self.follow(replies, from, sink, Asked::Here).await)
    }

    /// Opens `from`'s stream after event `seq`, again and again while the
    /// server is out of reach or restarting, until `until`.
    async fn reopen(&self, from: &RunSource, seq: i64, until: Instant) -> Result<Replies<Event>> {
        let mut pause = FIRST_PAUSE;

        loop {
            let opened = match from {
                // The same request id follows the run it started, if any.
                RunSource::Chat(chat) => self.stream(chat.as_ref().clone()).await,
                RunSource::Run(run_id) => {
                    let more = GetEvents {
                        run_id: run_id.clone(),
                        after: seq,
                    };
                    self.stream(more).await
                }
            };

            match opened {
                Ok(replies) => return Ok(replies),
                Err(e) if passing(&e) && Instant::now() + pause < until => {
                    log::info!("reconnecting to follow a run: {e}");
                    sleep(pause).await;
                    pause = (pause * 2).min(LAST_PAUSE);
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Sends `prompt` of the session again, after removing it and every
    /// turn after it. A prompt the server never kept is just sent. Pictures
    /// and files sent with it are not resent.
    pub async fn rerun(&self, session: String, prompt: Retried, sink: RunSink<'_>) -> Result<()> {
        let entries = self
            .call(GetSession {
                id: session.clone(),
            })
            .await?;
        let Some(timestamp) = retried_at(entries, &prompt) else {
            self.post(chat_id(Some(&session)), Sent::text(prompt.text), sink)
                .await?;
            return Ok(());
        };
        self.call(DeleteTurnsFrom {
            session_id: session.clone(),
            timestamp,
        })
        .await?;
        self.post(chat_id(Some(&session)), Sent::text(prompt.text), sink)
            .await?;
        Ok(())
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
            })
            .await?;
        Ok(run.id)
    }

    /// Streams run `run_id`, resumed by an answer given here, into `sink`.
    pub async fn follow_answered(&self, run_id: String, sink: RunSink<'_>) -> Result<()> {
        let from = RunSource::Run(run_id);
        let replies = self.reopen(&from, 0, Instant::now() + RECONNECT).await?;
        self.follow(replies, from, sink, Asked::Here).await;
        Ok(())
    }

    /// The run going on in `session`, started here or on another device.
    pub async fn active_run(&self, session: &str) -> Result<Option<String>> {
        let session_id = session_uuid(session)?;
        Ok(self.call(ActiveRun { session_id }).await?.map(|run| run.id))
    }

    /// Streams run `run_id` from its start, for a chat that another device
    /// asked in.
    pub async fn follow_run(&self, run_id: String, sink: RunSink<'_>) -> Result<()> {
        let from = RunSource::Run(run_id);
        let replies = self.reopen(&from, 0, Instant::now() + RECONNECT).await?;
        self.follow(replies, from, sink, Asked::Elsewhere).await;
        Ok(())
    }

    /// Streams the run into `sink` until it finishes, and returns the
    /// reply's text. A stream cut off, as a server restart or a network
    /// change does, is opened again from `from` after the last event.
    async fn follow(
        &self,
        mut replies: Replies<Event>,
        mut from: RunSource,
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
            RunSource::Chat(_) => String::new(),
        };
        let mut seq = 0;
        // Tries to follow it again end `RECONNECT` after the first that
        // brought no event.
        let mut lost: Option<Instant> = None;

        loop {
            let event = match replies.next().await {
                Ok(Some(event)) => {
                    seq = event.seq;
                    lost = None;
                    event.event
                }
                Ok(None) if run_id.is_empty() => break,
                next => {
                    let reopened = match next {
                        // The server ends a stream after a while; a run
                        // still going is picked up again from the last event.
                        Ok(_) => self.reopen(&from, seq, Instant::now() + RECONNECT).await,
                        // So is one cut off, as by a server restart.
                        Err(e) => match self.failed(e) {
                            error if passing(&error) => {
                                log::info!("lost a run's stream, following it again: {error}");
                                let until = *lost.get_or_insert_with(Instant::now) + RECONNECT;
                                self.reopen(&from, seq, until).await
                            }
                            error => Err(error),
                        },
                    };

                    match reopened {
                        Ok(more) => {
                            replies = more;
                            continue;
                        }
                        Err(e) => {
                            let message = e.to_string();
                            hear.failed(Failure::Lost(message.clone()));
                            // The bar may have closed; the run ends either way.
                            show(BarEvent::Error { message });
                            break;
                        }
                    }
                }
            };
            let out = match event {
                RunEvent::RunStarted {
                    run_id: id,
                    session_id,
                } => {
                    run_id.clone_from(&id);
                    from = RunSource::Run(id.clone());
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
                        text: piece.clone(),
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
                        file: step.file,
                        images: step.images,
                        products: step.products,
                        cards: step.cards,
                        chart: step.chart.map(Box::new),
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
                        };
                        hear.approval(&asking);
                        BarEvent::Approval {
                            query_id: asking.query_id,
                            app: asking.app,
                            action: asking.action,
                            fields: asking.fields,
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
                    hear.finished(&status);
                    BarEvent::Finished { status }
                }
                RunEvent::Transcript { text } => BarEvent::Transcript { text },
                RunEvent::Sources { sources } => BarEvent::Sources { sources },
                RunEvent::Usage { .. }
                | RunEvent::MemoryScore { .. }
                | RunEvent::AutoPicked { .. } => continue,
            };
            let finished = matches!(out, BarEvent::Finished { .. });

            if !show(out) || finished {
                break;
            }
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
}

/// The time of the user entry in `entries` that is `prompt`: the one at its
/// time, else the newest with its words. `None` when the server has no such
/// prompt, as for one whose turn could not be saved.
fn retried_at(entries: Vec<HistoryEntry>, prompt: &Retried) -> Option<i64> {
    let prompts: Vec<(i64, String)> = entries
        .into_iter()
        .filter_map(|entry| match entry {
            HistoryEntry::User {
                content, timestamp, ..
            } => Some((timestamp, content)),
            _ => None,
        })
        .collect();

    if let Some(at) = prompt.at
        && prompts.iter().any(|(timestamp, _)| *timestamp == at)
    {
        return Some(at);
    }

    let text = prompt.text.trim();
    prompts
        .iter()
        .rev()
        .find(|(_, content)| content.trim() == text)
        .map(|(timestamp, _)| *timestamp)
}

#[cfg(test)]
#[path = "../tests/thingy_run.rs"]
mod tests;
