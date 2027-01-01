//! A chat's messages as the bar shows them (`Turn`), read from the local
//! copy or the server, and a tool result as a step of a reply (`tool_step`).

use crate::{
    chat::{
        cards, markdown,
        products::{self, ProductCard},
        tool_labels,
    },
    error::{DesktopError, Result, known},
    events::CoreEvent,
    thingy::{Field, Thingy, ToolDetails},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use thingy_proto::{
    Chart, GetSession, GetSessionImages, GetToolArguments, GetToolLabels, GetToolOutput,
    HistoryEntry, ImageEditBox, ImageEditPolygon, ImageExpandPadding, ImageRef, ListChats,
    SPAWN_AGENT, SentImages, SyncSession, SyncedTurn,
};
use thingy_report::RedactError;
use tokio::join;
use uuid::Uuid;

/// The server saves follow-up replies as this tool's result.
pub const SUGGEST_REPLIES: &str = "suggest_replies";
/// Its result names a file Thingy sent, which shows as a card, or lists the
/// picture it sent, the same as `send_image`'s; a picture names its file too,
/// for apps released before.
const SEND_FILE: &str = "send_file";
/// Its result lists pictures, from the web or kept with the chat.
const SEND_IMAGE: &str = "send_image";
/// Its result lists the picture it made, the same as `send_image`'s.
const IMAGE_GEN: &str = "image_gen";
/// Agent-facing alias or sibling tool for picture edits, carrying the same result shape as `image_gen`.
const IMAGE_EDIT: &str = "image_edit";
/// Its result is a picture, listed the same as `send_image`'s, or any other
/// file, named the same as `send_file`'s.
const ATTACH_FILE: &str = "attach_file";
/// Their results name the video, sound or 3D model they made, the same as
/// `send_file`'s. The server no longer has `3d_gen`; older chats do.
const MADE_FILES: [&str; 3] = ["video_gen", "audio_gen", "3d_gen"];
/// Their results hold a chart, drawn under the reply.
const SHOW_CHART: &str = "show_chart";
const SHOW_STOCK_CHART: &str = "show_stock_chart";
const GET_ROUTE: &str = "get_route";
/// Runs coding agents; its result describes a session, which the bar shows
/// as a card.
const CODE_AGENT: &str = "code_agent";
/// Its result lists products, which show as a row of cards.
const SHOW_PRODUCTS: &str = "show_products";
/// Its result lists recommendations, which show as a row of cards.
const SHOW_CARDS: &str = "show_cards";
/// Its result lists places, drawn on a map under the reply.
const OPEN_MAPS: &str = "open_maps";
/// Its result is a trip, drawn on a map under the reply.
const SHOW_ROUTE: &str = "show_route";
/// Puts emails and files in the chat; its card is fetched with `GetShownCard`.
const SHOW: &str = "show";
/// Its result is a question with answers to click and what the user
/// answered, which shows as the answered card.
const ASK_USER: &str = "ask_user";

/// One message of a chat, as the bar shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Turn {
    User {
        text: String,
        /// `text` as cleaned HTML, drawn as Markdown.
        html: String,
        /// When it was sent, in milliseconds: the `message` that
        /// `session_files` lists its files by.
        at: i64,
        /// The pictures sent with it, read with the `picture` command.
        images: Vec<ImageRef>,
        /// The model the turn ran on, empty when the server did not say.
        model: String,
        /// The thinking level, known only when Auto picked it.
        thinking: String,
        /// Another person wrote it: it came with a chat they shared.
        copied: bool,
        /// `@` picks sent with the prompt, in order.
        #[serde(default)]
        mentions: Vec<thingy_proto::Mention>,
    },
    /// What Thingy did in one turn, step by step in order.
    Assistant {
        /// When the last reply text was sent, in milliseconds. Tool-only turns have none.
        at: Option<i64>,
        steps: Vec<ReplyStep>,
        replies: Vec<String>,
        /// The model that wrote it, empty when the server did not say.
        model: String,
        /// Whether it ended before its reply did: stopped, cut off by a
        /// restart, failed or interrupted by a message sent into it. Its
        /// steps then show as they did, not folded.
        cut_short: bool,
        /// Why it stopped, when the user stopped it or a restart cut it off:
        /// a row under it says so, with Retry, instead of its text.
        stopped: Option<Stopped>,
        /// It came with a chat another person shared.
        copied: bool,
        /// A webhook posted it.
        posted: bool,
        /// Its turn read a chat that another person shared, or can have, so it
        /// can hold text of theirs.
        read_shared: bool,
    },
    Scheduled {
        label: String,
    },
    Approval {
        query_id: String,
        app: String,
        action: String,
        fields: Vec<Field>,
        /// Every argument the call sends, as JSON with secrets masked; empty when unknown.
        arguments: String,
    },
}

/// Why a turn stopped before its reply did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stopped {
    /// The user stopped it.
    Stopped,
    /// A server restart, or the server dying, cut it off.
    CutOff,
}

impl Stopped {
    const ALL: [Self; 2] = [Self::Stopped, Self::CutOff];

    /// The note the server ends such a turn's text with.
    fn note(self) -> &'static str {
        match self {
            Self::Stopped => "_Stopped_",
            Self::CutOff => "_Cut off by a server restart_",
        }
    }

    /// Why the turn whose last text is `text` stopped, if its note says.
    fn of(text: &str) -> Option<Self> {
        let text = text.trim_end();
        Self::ALL.into_iter().find(|why| text.ends_with(why.note()))
    }
}

/// A reply's text as HTML. One that another person shared draws no cards.
pub fn reply_html(text: &str, copied: bool) -> String {
    if copied {
        markdown::file_html(text)
    } else {
        markdown::to_html(text)
    }
}

/// Whether a turn with `steps` ended before its reply did: it ends on a
/// step other than text, or on the note of a stopped or cut off turn.
pub fn cut_short(steps: &[ReplyStep]) -> bool {
    match steps.last() {
        Some(ReplyStep::Text { text, .. }) => Stopped::of(text).is_some(),
        Some(_) => true,
        None => false,
    }
}

/// Takes the note a stopped or cut off turn ends with off `steps`, and says
/// why it stopped; a text that held only the note goes.
pub fn take_stopped(steps: &mut Vec<ReplyStep>) -> Option<Stopped> {
    let Some(ReplyStep::Text { text, html }) = steps.last_mut() else {
        return None;
    };
    let why = Stopped::of(text)?;
    let kept = text.trim_end().trim_end_matches(why.note()).trim_end();

    if kept.trim().is_empty() {
        steps.pop();
    } else {
        *text = kept.to_owned();
        *html = markdown::to_html(text);
    }

    Some(why)
}

/// One step of a turn: a piece of thinking, text it wrote, or a tool call.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplyStep {
    Thinking {
        text: String,
    },
    Text {
        html: String,
        /// The Markdown as written. Left out of the JSON, which carries `html`.
        #[serde(skip)]
        text: String,
    },
    /// Boxed, as a tool step is much larger than the others.
    Tool(Box<ToolStep>),
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolStep {
    pub name: String,
    /// What the step showed while it ran, from `GetToolLabels`. For a step
    /// the server kept none for, what a tool that takes an `action` did,
    /// read from its result.
    pub label: Option<String>,
    /// The call's id, to match the step with its `GetToolLabels` entry and
    /// with the script that made it.
    call_id: String,
    pub success: bool,
    pub file: Option<SentFile>,
    /// A `send_image` result's pictures.
    pub images: Vec<SentImage>,
    /// A `show_products` result's cards.
    pub products: Option<Vec<ProductCard>>,
    /// A `show_cards` result's cards, as HTML.
    pub cards: Option<String>,
    /// A `show_chart` or `show_stock_chart` result's chart.
    pub chart: Option<Chart>,
    /// An `open_maps` result's places.
    pub map: Option<MapCard>,
    /// A `show_route` result's trip.
    pub trip: Option<TripCard>,
    /// A `get_route` call's id, to fetch its transit card with `GetRoute`.
    pub route: Option<String>,
    /// A `show` call's id, to fetch its card of emails and files with `GetShownCard`.
    pub shown: Option<String>,
    /// An `ask_user` result's card, answered.
    pub choice: Option<AnsweredChoice>,
    /// A `code_agent` result's text, which names the session the bar shows
    /// a card for.
    pub code_agent: Option<String>,
    /// A `spawn_agent` result's agent: its task, how it ended and its calls.
    pub agent: Option<Box<SpawnedAgent>>,
    /// What the call returned, as `detail` shows it. Empty while `unloaded`.
    pub output: String,
    /// The message to load `output` by, with `Thingy::tool_output`, when the
    /// server left it out.
    pub unloaded: Option<i64>,
    /// What the call was called with, from `GetToolArguments`, as `detail`
    /// shows it. `None` when the server did not keep them.
    pub arguments: Option<String>,
}

/// The places an `open_maps` result puts on a map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapCard {
    /// What was looked up.
    pub title: String,
    pub pins: Vec<PlacePin>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacePin {
    pub label: String,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub address: Option<String>,
    /// From the user, or from the middle of the search.
    #[serde(default)]
    pub distance_m: Option<u64>,
}

/// The trip of a `show_route` result: each leg joins a stop and the next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TripCard {
    pub stops: Vec<TripStop>,
    pub legs: Vec<TripLeg>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TripStop {
    pub label: String,
    /// The airport's or station's code.
    #[serde(default)]
    pub code: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TripLeg {
    pub mode: TripMode,
    #[serde(default)]
    pub carrier: Option<String>,
    #[serde(default)]
    pub number: Option<String>,
    /// Local times like `09:05`, when a source gave them.
    #[serde(default)]
    pub departs: Option<String>,
    #[serde(default)]
    pub arrives: Option<String>,
    #[serde(default)]
    pub arrives_days_later: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TripMode {
    Flight,
    Train,
    Bus,
    Car,
    Ferry,
    Bicycle,
    Walk,
    /// One a newer server knows.
    #[serde(other)]
    Other,
}

/// An agent a turn spawned, as its `spawn_agent` step shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// An agent a turn spawned and what it did.
#[derive(Debug, Clone, Serialize)]
pub struct SpawnedAgent {
    pub task: String,
    /// A few words that name the task; `None` from an older server.
    pub title: Option<String>,
    /// The model that ran it; `None` from an older server.
    pub model: Option<String>,
    /// How long it ran, in milliseconds.
    pub ms: Option<u64>,
    pub state: AgentState,
    /// Its report, or why it ended without one.
    pub summary: String,
    /// Its own calls, in order, labelled as they showed.
    pub steps: Vec<ToolStep>,
    /// How many earlier calls the server left out of `steps`, for size.
    pub dropped: usize,
}

/// A `spawn_agent` result as the server shows it to the apps.
#[derive(Deserialize)]
struct AgentOutput {
    #[serde(rename = "type")]
    kind: String,
    task: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    ms: Option<u64>,
    status: AgentState,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    steps: Vec<AgentCallOutput>,
    /// None from an older server, which did not say.
    #[serde(default)]
    dropped: usize,
}

#[derive(Deserialize)]
struct AgentCallOutput {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    output: String,
    state: String,
}

/// The agent a `spawn_agent` result shows, or `None` for any other tool and
/// for a result from before agents showed their calls.
fn spawned_agent(name: &str, output: &str) -> Option<Box<SpawnedAgent>> {
    if name != SPAWN_AGENT {
        return None;
    }

    let shown = serde_json::from_str::<AgentOutput>(output)
        .ok()
        .filter(|shown| shown.kind == "agent")?;
    let steps = shown
        .steps
        .into_iter()
        .map(|call| {
            let mut step = tool_step(&call.name, "", &call.output, call.state == "done");
            step.label = Some(call.description).filter(|label| !label.is_empty());
            step
        })
        .collect();
    Some(Box::new(SpawnedAgent {
        task: shown.task,
        title: shown.title.filter(|title| !title.is_empty()),
        model: shown.model.filter(|model| !model.is_empty()),
        ms: shown.ms,
        state: shown.status,
        summary: shown.summary,
        steps,
        dropped: shown.dropped,
    }))
}

/// A file Thingy sent in the chat, fetched with `GetFile` when opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    #[serde(default)]
    pub size: u64,
    /// Whether it is a web page Thingy wrote, which opens beside the chat by itself.
    #[serde(default)]
    pub opens: bool,
}

/// How an `image_gen` or `image_edit` call named an input picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageInputRef {
    Attached(usize),
    FileId(String),
}

/// Prompt, model and input lineage of a picture `image_gen` or `image_edit` made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedImage {
    #[serde(default)]
    pub cost_usd: Option<String>,
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    #[serde(default)]
    pub total_tokens: Option<u64>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub locked_pixels: bool,
    #[serde(default)]
    pub crop_edit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edit_boxes: Vec<ImageEditBox>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edit_polygons: Vec<ImageEditPolygon>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expand_padding: Option<ImageExpandPadding>,
    #[serde(default)]
    pub sources: Vec<ImageInputRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_files: Vec<SentFile>,
}

/// A picture Thingy sent with `send_image` or made with `image_gen`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentImage {
    #[serde(flatten)]
    pub source: ImageSource,
    #[serde(default)]
    pub caption: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated: Option<GeneratedImage>,
}

/// Where a sent picture comes from.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSource {
    /// An https image on the web.
    Url(String),
    /// An image kept with the chat, fetched like a sent file.
    File(SentFile),
}

/// The pictures a chat's messages carried, by the message they came with:
/// the user entry's timestamp in a session.
pub struct Pictures(HashMap<i64, Vec<ImageRef>>);

impl Pictures {
    /// The pictures listed in `reply`. A server too old to keep pictures
    /// fails the call, which only means there are none.
    pub fn new(reply: Result<Vec<SentImages>>) -> Self {
        let sent = reply.unwrap_or_else(|e| {
            log::info!("listing pictures: {e}");
            Vec::new()
        });
        Self(sent.into_iter().map(|s| (s.message, s.images)).collect())
    }

    /// The pictures `message` carried, if any.
    pub fn take(&mut self, message: i64) -> Vec<ImageRef> {
        self.0.remove(&message).unwrap_or_default()
    }
}

impl Thingy {
    /// Chat `id`'s turns. The copy shows at once, with the tool details kept
    /// from before; newer ones are fetched behind it and announced.
    pub async fn history(self: &Arc<Self>, id: String) -> Result<Vec<Turn>> {
        let session_id = Uuid::parse_str(&id).ok();

        if let Some(id) = session_id
            && let Some(turns) = self.chats().session(id)
        {
            // A server that sends slim steps sent their details with them.
            if !self.chats().lacks_tool_details(id) {
                return Ok(turns);
            }

            let ToolDetails { labels, arguments } = self.chats().tool_details(id);
            let thingy = Arc::clone(self);
            tokio::spawn(async move { thingy.refresh_tool_details(id).await });
            return Ok(with_arguments(with_labels(turns, labels), arguments));
        }

        let (entries, images, labels, arguments, whose) = join!(
            self.call(GetSession {
                id: id.clone(),
                slim: false,
            }),
            self.call(GetSessionImages { session_id: id }),
            self.tool_labels(session_id),
            self.tool_arguments(session_id),
            self.whose(session_id),
        );
        let mut pictures = Pictures::new(images);
        // Not knowing whose text this is, the chat does not open.
        let whose = whose?;
        let turns = entries?
            .into_iter()
            .map(|entry| turn(entry, &mut pictures, &whose))
            .collect();
        Ok(with_arguments(with_labels(turns, labels), arguments))
    }

    /// Whether another person shared chat `id` with the user.
    async fn is_shared(&self, id: Uuid) -> Result<bool> {
        // A server from before this request does not share either.
        let listed = known(self.call(ListChats {}).await)?.unwrap_or_default();
        Ok(listed
            .iter()
            .any(|chat| chat.id == id.to_string() && chat.shared_from.is_some()))
    }

    /// Whose text the messages of chat `id` hold, which `GetSession` does not say.
    /// Copied messages come first, so in a chat that was shared the search goes
    /// back from the newest page to the first copied turn. In any other it goes
    /// back to an answered turn with no mark, as the server marks each turn that
    /// follows a marked one.
    async fn whose(&self, id: Option<Uuid>) -> Result<Whose> {
        let mut whose = Whose::default();
        let Some(id) = id else {
            return Ok(whose);
        };
        let shared = self.is_shared(id).await?;
        let mut before = None;

        loop {
            let page = SyncSession {
                id,
                before,
                known: Vec::new(),
                turns: None,
            };
            let page = match known(self.call(page).await) {
                Ok(Some(page)) => page,
                // A server from before this request.
                Ok(None) => return Ok(whose),
                Err(e) if shared => return Err(e),
                Err(e) => {
                    log::info!("a chat's replies are held, as nothing says what they hold: {e}");
                    whose.unknown = true;
                    return Ok(whose);
                }
            };
            let next = page.turns.first().map(|turn| turn.revision.id);
            whose.add(&page.turns);

            let found = match shared {
                true => whose.copied_until.is_some(),
                false => page
                    .turns
                    .iter()
                    .any(|turn| !turn.read_shared && answered(turn)),
            };

            if found || !page.more {
                return Ok(whose);
            }

            // A page that goes no further back would be asked for again without end.
            if next.is_none() || before.is_some_and(|before| next >= Some(before)) {
                if shared {
                    return Err(DesktopError::Other(anyhow::anyhow!(
                        "the server did not say who wrote this chat"
                    )));
                }

                whose.unknown = true;
                return Ok(whose);
            }

            before = next;
        }
    }

    /// Fetches chat `id`'s tool details, and says so when they hold more
    /// than the copy was shown with.
    async fn refresh_tool_details(&self, id: Uuid) {
        let (labels, arguments) = join!(self.tool_labels(Some(id)), self.tool_arguments(Some(id)));

        if self
            .chats()
            .keep_tool_details(id, ToolDetails { labels, arguments })
        {
            self.events().send(CoreEvent::ChatDetails(id));
        }
    }

    /// What each tool call of chat `session_id` was called with, by call
    /// id, as `detail` shows it. Empty from a server that does not keep them.
    pub async fn tool_arguments(&self, session_id: Option<Uuid>) -> HashMap<String, String> {
        let Some(session_id) = session_id else {
            return HashMap::new();
        };

        match self
            .call(GetToolArguments {
                session_id,
                slim: true,
            })
            .await
        {
            Ok(calls) => calls
                .into_iter()
                .map(|call| (call.call_id, arguments_detail(&call.arguments)))
                .collect(),
            Err(e) => {
                log::debug!("tool arguments of {session_id}: {e}");
                HashMap::new()
            }
        }
    }

    /// What the tool call of message `message_id` returned, as `detail` shows it.
    pub async fn tool_output(&self, message_id: i64) -> Result<String> {
        let output = self.call(GetToolOutput { message_id }).await?.output;
        Ok(detail(&output))
    }

    /// What each tool step of chat `session_id` showed while it ran, by
    /// call id. Empty from a server that does not keep them, and then the
    /// steps keep the labels read from their results.
    async fn tool_labels(&self, session_id: Option<Uuid>) -> HashMap<String, String> {
        let Some(session_id) = session_id else {
            return HashMap::new();
        };

        match self.call(GetToolLabels { session_id }).await {
            Ok(labels) => labels
                .into_iter()
                .map(|label| (label.call_id, label.description))
                .collect(),
            Err(e) => {
                log::debug!("tool labels of {session_id}: {e}");
                HashMap::new()
            }
        }
    }
}

#[derive(Deserialize)]
struct Suggestions {
    replies: Vec<String>,
}

/// The replies in a `suggest_replies` result, or `None` when it has none.
pub fn suggested_replies(output: &str) -> Option<Vec<String>> {
    let suggestions: Suggestions = serde_json::from_str(output).ok()?;
    let replies: Vec<String> = suggestions
        .replies
        .into_iter()
        .filter(|reply| !reply.trim().is_empty())
        .collect();
    (!replies.is_empty()).then_some(replies)
}

/// A tool result as a step of a reply.
pub fn tool_step(name: &str, call_id: &str, output: &str, success: bool) -> ToolStep {
    ToolStep {
        route: (name == GET_ROUTE && success && !call_id.is_empty()).then(|| call_id.to_owned()),
        shown: (name == SHOW && success && !call_id.is_empty()).then(|| call_id.to_owned()),
        name: name.to_owned(),
        label: tool_labels::action_label(name, output).map(str::to_owned),
        call_id: call_id.to_owned(),
        success,
        images: sent_images(name, output),
        file: sent_file(name, output),
        products: (name == SHOW_PRODUCTS)
            .then(|| products::shown(output))
            .flatten(),
        cards: (name == SHOW_CARDS).then(|| cards::shown(output)).flatten(),
        chart: shown_chart(name, output),
        map: (name == OPEN_MAPS && success)
            .then(|| shown_map(output))
            .flatten(),
        trip: (name == SHOW_ROUTE && success)
            .then(|| serde_json::from_str(output).ok())
            .flatten(),
        choice: (name == ASK_USER && success)
            .then(|| answered_choice(output))
            .flatten(),
        // The text of a `code_agent` call that went through.
        code_agent: (name == CODE_AGENT && success).then(|| output.to_owned()),
        agent: spawned_agent(name, output),
        output: detail(output),
        unloaded: None,
        arguments: None,
    }
}

/// The `MessageBody::ToolStep` of message `message` as a step of a reply.
pub fn slim_step(
    message: i64,
    name: &str,
    call_id: &str,
    success: bool,
    label: &str,
    arguments: &str,
    output: Option<&str>,
) -> ToolStep {
    let mut step = tool_step(name, call_id, output.unwrap_or_default(), success);

    if !arguments.is_empty() {
        fill_image_gen_arguments(&mut step, arguments);
    }

    ToolStep {
        label: (!label.is_empty()).then(|| label.to_owned()).or(step.label),
        unloaded: output.is_none().then_some(message),
        arguments: (!arguments.is_empty()).then(|| arguments_detail(arguments)),
        ..step
    }
}

/// A call's arguments as a step's details show them. Empty when the
/// secrets could not be checked.
pub fn arguments_detail(arguments: &str) -> String {
    shown(thingy_report::arguments_detail(arguments))
}

/// `text` as a step's details show it. Empty when the secrets could not be
/// checked.
pub fn detail(text: &str) -> String {
    shown(thingy_report::detail(text))
}

fn shown(detail: std::result::Result<String, RedactError>) -> String {
    detail.unwrap_or_else(|e| {
        log::warn!("a tool step's details were left out: {e}");
        String::new()
    })
}

/// The map of an `open_maps` result, or `None` when it names no places, as
/// those from before the server looked them up.
fn shown_map(output: &str) -> Option<MapCard> {
    serde_json::from_str::<MapCard>(output)
        .ok()
        .filter(|map| !map.pins.is_empty())
}

#[derive(Deserialize)]
struct FileOutput {
    file: SentFile,
}

/// Whether `name` is one of Meshy's tools for 3D models, whose results can hold a file.
fn is_meshy(name: &str) -> bool {
    name.ends_with("_3d") || name.starts_with("meshy_")
}

/// The file a `send_file`, a [`MADE_FILES`] or a Meshy result names, or `None`
/// for any other tool and for a result that lists pictures, which show as
/// pictures instead.
fn sent_file(name: &str, output: &str) -> Option<SentFile> {
    if name != SEND_FILE && name != ATTACH_FILE && !MADE_FILES.contains(&name) && !is_meshy(name) {
        return None;
    }

    if !sent_images(name, output).is_empty() {
        return None;
    }

    serde_json::from_str::<FileOutput>(output)
        .ok()
        .map(|o| o.file)
}

#[derive(Deserialize)]
struct ImagesOutput {
    #[serde(default)]
    cost_usd: Option<String>,
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    total_tokens: Option<u64>,
    images: Vec<SentImage>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    locked_pixels: bool,
    #[serde(default)]
    crop_edit: bool,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    edit_boxes: Vec<ImageEditBox>,
    #[serde(default)]
    edit_polygons: Vec<ImageEditPolygon>,
    #[serde(default)]
    expand_padding: Option<ImageExpandPadding>,
    #[serde(default)]
    sources: Vec<ImageInputRef>,
    #[serde(default)]
    source_files: Vec<SentFile>,
}

#[derive(Deserialize)]
struct ImageGenArgs {
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    image: Option<ImageInputRef>,
    #[serde(default)]
    images: Vec<ImageInputRef>,
    #[serde(default)]
    crop_edit: bool,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    edit_boxes: Vec<ImageEditBox>,
    #[serde(default)]
    edit_polygons: Vec<ImageEditPolygon>,
    #[serde(default)]
    expand_padding: Option<ImageExpandPadding>,
}

fn is_image_gen(name: &str) -> bool {
    name == IMAGE_GEN || name == IMAGE_EDIT
}

/// The pictures a `send_image`, `image_gen`, `image_edit`, `send_file`, `attach_file`
/// or a Meshy result lists, or none for any other tool.
fn sent_images(name: &str, output: &str) -> Vec<SentImage> {
    if ![SEND_IMAGE, IMAGE_GEN, IMAGE_EDIT, SEND_FILE, ATTACH_FILE].contains(&name)
        && !is_meshy(name)
    {
        return Vec::new();
    }

    let Ok(parsed) = serde_json::from_str::<ImagesOutput>(output) else {
        return Vec::new();
    };

    if !is_image_gen(name) {
        return parsed.images;
    }

    let generated = GeneratedImage {
        cost_usd: parsed.cost_usd,
        input_tokens: parsed.input_tokens,
        output_tokens: parsed.output_tokens,
        total_tokens: parsed.total_tokens,
        prompt: parsed.prompt.unwrap_or_default(),
        model: parsed.model.unwrap_or_default(),
        locked_pixels: parsed.locked_pixels,
        crop_edit: parsed.crop_edit,
        size: parsed.size,
        edit_boxes: parsed.edit_boxes,
        edit_polygons: parsed.edit_polygons,
        expand_padding: parsed.expand_padding,
        sources: parsed.sources,
        source_files: parsed.source_files,
    };
    parsed
        .images
        .into_iter()
        .map(|mut image| {
            image.generated = Some(generated.clone());
            image
        })
        .collect()
}

/// Fills missing `image_gen` or `image_edit` lineage fields from the saved tool call
/// arguments for turns recorded before the output echoed every edit parameter.
fn fill_image_gen_arguments(step: &mut ToolStep, arguments: &str) {
    if !is_image_gen(&step.name) || step.images.is_empty() {
        return;
    }

    let Ok(args) = serde_json::from_str::<ImageGenArgs>(arguments) else {
        return;
    };

    for image in &mut step.images {
        let generated = image.generated.get_or_insert_with(GeneratedImage::default);

        if generated.prompt.is_empty() && !args.prompt.is_empty() {
            generated.prompt.clone_from(&args.prompt);
        }

        if generated.model.is_empty() && !args.model.is_empty() {
            generated.model.clone_from(&args.model);
        }

        if generated.sources.is_empty() {
            if !args.images.is_empty() {
                generated.sources.clone_from(&args.images);
            } else if let Some(single) = &args.image {
                generated.sources.push(single.clone());
            }
        }

        if !generated.crop_edit && args.crop_edit {
            generated.crop_edit = true;
        }

        if generated.size.is_none() && args.size.is_some() {
            generated.size.clone_from(&args.size);
        }

        if generated.edit_boxes.is_empty() && !args.edit_boxes.is_empty() {
            generated.edit_boxes.clone_from(&args.edit_boxes);
        }

        if generated.edit_polygons.is_empty() && !args.edit_polygons.is_empty() {
            generated.edit_polygons.clone_from(&args.edit_polygons);
        }

        if generated.expand_padding.is_none() && args.expand_padding.is_some() {
            generated.expand_padding.clone_from(&args.expand_padding);
        }
    }
}

/// A choice card and its answer, as an `ask_user` result keeps them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnsweredChoice {
    pub question: String,
    pub options: Vec<AnsweredOption>,
    pub multi_select: bool,
    /// The labels the user picked; empty when they typed an answer.
    pub picked: Vec<String>,
    /// What the user typed instead, `None` when they picked.
    pub typed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnsweredOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

/// The answered card of an `ask_user` result, `None` for one that is not a
/// card, such as the note to an app that shows none.
fn answered_choice(output: &str) -> Option<AnsweredChoice> {
    #[derive(Deserialize)]
    struct Output {
        #[serde(rename = "type")]
        card: String,
        #[serde(flatten)]
        choice: AnsweredChoice,
    }

    serde_json::from_str::<Output>(output)
        .ok()
        .filter(|output| output.card == "choice")
        .map(|output| output.choice)
}

#[derive(Deserialize)]
struct ChartOutput {
    chart: Chart,
}

/// The chart a `show_chart` or `show_stock_chart` result draws, or `None`
/// for any other tool.
fn shown_chart(name: &str, output: &str) -> Option<Chart> {
    if name != SHOW_CHART && name != SHOW_STOCK_CHART {
        return None;
    }

    serde_json::from_str::<ChartOutput>(output)
        .ok()
        .map(|o| o.chart)
        .filter(|chart| chart.series.iter().any(|s| !s.points.is_empty()))
}

/// `turns` with each tool step labelled as it showed while it ran, where
/// `labels` has its call.
fn with_labels(mut turns: Vec<Turn>, labels: HashMap<String, String>) -> Vec<Turn> {
    if labels.is_empty() {
        return turns;
    }

    for turn in &mut turns {
        let Turn::Assistant { steps, .. } = turn else {
            continue;
        };

        for step in steps {
            if let ReplyStep::Tool(step) = step
                && let Some(label) = labels.get(&step.call_id)
            {
                step.label = Some(label.clone());
            }
        }
    }

    turns
}

/// `turns` with each tool step's arguments, where `arguments` has its call.
fn with_arguments(mut turns: Vec<Turn>, mut arguments: HashMap<String, String>) -> Vec<Turn> {
    if arguments.is_empty() {
        return turns;
    }

    for turn in &mut turns {
        let Turn::Assistant { steps, .. } = turn else {
            continue;
        };

        for step in steps {
            if let ReplyStep::Tool(step) = step
                && let Some(raw) = arguments.remove(&step.call_id)
            {
                fill_image_gen_arguments(step, &raw);
                step.arguments = Some(raw);
            }
        }
    }

    turns
}

/// Whether a run answered `turn`: it has an opener, of the user or a routine, and a reply.
fn answered(turn: &SyncedTurn) -> bool {
    let has = |wanted: fn(&HistoryEntry) -> bool| turn.entries.iter().flatten().any(wanted);
    has(|entry| matches!(entry, HistoryEntry::Assistant { .. }))
        && has(|entry| {
            matches!(
                entry,
                HistoryEntry::User { .. } | HistoryEntry::Scheduled { .. }
            )
        })
}

/// What `SyncSession` says of a chat's turns, by their times.
#[derive(Debug, Default)]
struct Whose {
    /// The time of the last message another person wrote.
    copied_until: Option<i64>,
    /// When each turn began, and whether it read a chat that another person
    /// shared.
    turns: BTreeMap<i64, bool>,
    /// The time of the newest entry it knows.
    newest: Option<i64>,
    /// The server could not be asked: any reply can hold such text.
    unknown: bool,
}

impl Whose {
    fn add(&mut self, turns: &[SyncedTurn]) {
        for turn in turns {
            let times = || turn.entries.iter().flatten().filter_map(sent_at);

            if let Some(began) = times().min() {
                self.turns.insert(began, turn.read_shared);
            }

            self.newest = self.newest.max(times().max());

            if turn.copied {
                self.copied_until = self.copied_until.max(times().max());
            }
        }
    }

    /// Whether the message sent at `at` is another person's.
    fn copied(&self, at: Option<i64>) -> bool {
        at.is_some_and(|at| self.copied_until.is_some_and(|until| at <= until))
    }

    /// Whether the turn going on at `at` read a chat that another person shared,
    /// or can have: one saved after `newest` is not known.
    fn read_shared(&self, at: i64) -> bool {
        self.unknown
            || self.newest.is_some_and(|newest| at > newest)
            || self
                .turns
                .range(..=at)
                .next_back()
                .is_some_and(|(_, read)| *read)
    }
}

/// When `entry` was sent, in milliseconds.
fn sent_at(entry: &HistoryEntry) -> Option<i64> {
    match entry {
        HistoryEntry::User { timestamp, .. }
        | HistoryEntry::Assistant { timestamp, .. }
        | HistoryEntry::Scheduled { timestamp, .. } => Some(*timestamp),
        HistoryEntry::Approval { .. } => None,
    }
}

fn turn(entry: HistoryEntry, pictures: &mut Pictures, whose: &Whose) -> Turn {
    let copied = whose.copied(sent_at(&entry));

    match entry {
        HistoryEntry::User {
            content,
            timestamp,
            auto,
        } => Turn::User {
            html: markdown::prompt_html(&content),
            text: content,
            at: timestamp,
            images: pictures.take(timestamp),
            model: auto
                .as_ref()
                .map(|pick| pick.model.clone())
                .unwrap_or_default(),
            thinking: auto
                .map(|pick| pick.thinking.to_string())
                .unwrap_or_default(),
            copied,
            mentions: Vec::new(),
        },
        HistoryEntry::Assistant {
            content,
            timestamp,
            tools,
            model,
            reasoning,
            ..
        } => {
            let (suggest, tools): (Vec<_>, Vec<_>) =
                tools.into_iter().partition(|t| t.name == SUGGEST_REPLIES);
            // This history keeps no order: the thinking, then the tools,
            // then the text.
            let thinking =
                (!reasoning.trim().is_empty()).then_some(ReplyStep::Thinking { text: reasoning });
            let text = (!content.trim().is_empty()).then(|| ReplyStep::Text {
                html: reply_html(&content, copied),
                text: content.clone(),
            });
            let steps: Vec<ReplyStep> = thinking
                .into_iter()
                .chain(tools.iter().map(|t| {
                    ReplyStep::Tool(Box::new(tool_step(
                        &t.name, &t.call_id, &t.output, t.success,
                    )))
                }))
                .chain(text)
                .collect();
            let cut_short = !copied && cut_short(&steps);
            let mut steps = steps;
            // Another person's text can end as such a note does.
            let stopped = if copied {
                None
            } else {
                take_stopped(&mut steps)
            };
            Turn::Assistant {
                at: (!content.trim().is_empty()).then_some(timestamp),
                cut_short,
                stopped,
                steps,
                replies: suggest
                    .iter()
                    .find_map(|t| suggested_replies(&t.output))
                    .unwrap_or_default(),
                model,
                copied,
                posted: false,
                read_shared: whose.read_shared(timestamp),
            }
        }
        HistoryEntry::Scheduled { label, .. } => Turn::Scheduled { label },
        HistoryEntry::Approval { query_id, approval } => Turn::Approval {
            query_id,
            app: approval.app,
            action: approval.action,
            fields: approval.fields.into_iter().map(Field::from).collect(),
            arguments: approval.arguments,
        },
    }
}

#[cfg(test)]
#[path = "../tests/chat_history.rs"]
mod tests;
