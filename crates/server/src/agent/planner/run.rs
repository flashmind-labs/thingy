//! One planner turn: the model writes command lines, each runs on the Mac
//! once whole while the model keeps writing, and the results go back to it
//! only when it asked to see the screen or a line failed.

use super::{
    decide::Decider,
    fast::{self, PICK_WAIT, PickModel},
    guard::{self, Closing},
    instant::{Instant as Shortcut, instant},
    lines::{Line, LineReader, MAX_WAIT, Piece, Spot},
    route::{self, ROUTE_WAIT, Route, Routing},
    screen::{self, Action, Retry, Screens, Seen},
    table,
};
use crate::{
    agent::images::Describer,
    app::desktop::{MacError, MacSession},
    apps::permissions::safety::{self, Risk},
    protocol::desktop::{
        ElementRef, Frame, KeyPress, MouseButton, Page, Reply, Request, Target, Tree, Work,
    },
    tools::mac::{MacTool, PAGE_CHARS},
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    core::CancellationToken,
    types::{
        CompletionRequest, ContentPart, LlmProvider, Message, Model, ProviderPreferences,
        ReasoningLevel, SamplingParams, StreamEvent,
    },
};
use futures::StreamExt;
use serde_json::{Value, json};
use std::{
    fmt::Write,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

/// The planner's instructions.
const PROMPT: &str = include_str!("../../../prompts/live-planner.md");
/// How long a live command may run: within the Mac session's reply wait.
const COMMAND_SECS: u64 = 45;
/// The longest one reply may be.
const MAX_REPLY_TOKENS: u32 = 600;
/// How long the model may go without writing anything.
const MODEL_IDLE: Duration = Duration::from_secs(30);
/// Elements listed for the model.
const MAX_ELEMENTS: u32 = 150;
/// How long reading the screen may take before the turn starts without it.
const TREE_WAIT: Duration = Duration::from_secs(3);
/// How long an app or page gets to open before its elements are read, on
/// a Mac that cannot wait for the screen to change itself.
const OPEN_SETTLE: Duration = Duration::from_millis(800);
/// The longest an action waits for the screen to change, by kind, on a Mac
/// that keeps element tables: it answers as soon as the screen changed.
const SETTLE_OPEN_MS: u32 = 2500;
const SETTLE_CLICK_MS: u32 = 1000;
const SETTLE_KEY_MS: u32 = 800;
const SETTLE_TYPE_MS: u32 = 200;
const SETTLE_SCROLL_MS: u32 = 300;
/// The longer side of a screenshot, in pixels: a routine look, and one
/// that needs detail, as finding a point to click or a named thing on it.
/// Each step picks by what it does, never by the screen, so the same step
/// sends the same size and the prompt cache holds.
const ROUTINE_SIDE: u32 = 1024;
const DETAIL_SIDE: u32 = 1280;
/// Most matches `find` lists.
const MAX_FOUND: usize = 12;
/// Elements `find` lists after each match: a post's own controls follow it.
const FOLLOWING: usize = 6;
/// How alike a heard name and a name on the screen must be, by Jaro-Winkler.
const SOUNDS_LIKE: f64 = 0.82;

/// The longer side of a screenshot that needs `detail`, such as one that
/// looks for something in particular.
fn screenshot_side(detail: bool) -> u32 {
    match detail {
        true => DETAIL_SIDE,
        false => ROUTINE_SIDE,
    }
}

/// A command's result when the user does not let the assistant run them.
const NO_COMMANDS: &str = "the command did not run: the user does not let Thingy run commands \
     on their Mac. Tell them it needs Run commands and use files, in Thingy's Settings";

/// What runs the planner's requests on the Mac.
#[async_trait]
pub(crate) trait Hands: Send + Sync {
    async fn ask(&self, request: &Request) -> Result<Reply, MacError>;

    /// Where the task works on the Mac from now on.
    async fn work(&self, work: Work) -> Result<(), MacError> {
        let _ = work;
        Ok(())
    }

    /// What the Mac pushes of its screen as it changes, when it does.
    fn screens(&self) -> Option<&Screens> {
        None
    }

    /// Whether the user lets the assistant run commands on the Mac.
    fn runs_commands(&self) -> bool {
        true
    }
}

#[async_trait]
impl Hands for MacSession {
    async fn ask(&self, request: &Request) -> Result<Reply, MacError> {
        MacSession::ask(self, request).await
    }

    async fn work(&self, work: Work) -> Result<(), MacError> {
        MacSession::set_work(self, work).await
    }

    fn screens(&self) -> Option<&Screens> {
        MacSession::screens(self)
    }

    fn runs_commands(&self) -> bool {
        MacSession::runs_commands(self)
    }
}

/// Where the turn shows what it does as it does it.
pub(crate) trait Show: Send + Sync {
    /// Words for the user, as they come.
    fn said(&self, words: &str);
    /// A step on the Mac started.
    fn started(&self, step: &Started);
    /// That step ended.
    fn ended(&self, step: &Step);
    /// Whether the user said something into the turn that it has not
    /// taken yet, such as a correction in live mode.
    fn steered(&self) -> bool {
        false
    }
    /// Takes what the user said into the turn, oldest first: the turn
    /// reads it before its next step.
    fn take_steers(&self) -> Vec<String> {
        Vec::new()
    }
}

/// A step as it starts.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Started {
    pub id: String,
    pub tool: MacTool,
    pub args: Value,
    /// The step in a few words, such as `click "Save"`.
    pub description: String,
}

/// A step that ran, saved as a call of `tool`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    pub id: String,
    pub tool: MacTool,
    pub args: Value,
    pub output: String,
    pub success: bool,
}

/// How a planner turn ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    Done,
    /// The model handed the request to the full assistant.
    Task(String),
    /// The turn was cancelled.
    Cancelled,
    /// The user pressed Stop on the Mac.
    MacStopped,
    /// The link to the Mac broke; the reason is for the logs.
    Failed(String),
    /// The model's request failed or it stopped writing; the reason is
    /// for the logs.
    ModelFailed(String),
}

/// What a planner turn did.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub end: End,
    /// Everything shown to the user.
    pub said: String,
    pub steps: Vec<Step>,
    /// Why the request went to the full assistant before the planner used
    /// the screen, when it was routed to the connected apps.
    pub routed: Option<String>,
    /// What the user said into the turn while it ran, in order.
    pub steered: Vec<String>,
}

/// The model a planner turn runs on.
pub(crate) struct Brain<'a> {
    pub provider: &'a dyn LlmProvider,
    pub model: Model,
    pub reasoning: ReasoningLevel,
    pub user: String,
    pub routing: Option<ProviderPreferences>,
    /// The small fast model that picks a one-step request's element before
    /// the planner's model writes; `None` leaves it to the planner's.
    pub pick: Option<PickModel>,
    /// Whether the model reads pictures, so `see` shows it the screen
    /// rather than a description of it.
    pub sees_images: bool,
}

/// One planner turn's request and context.
pub(crate) struct Ask<'a> {
    pub message: &'a str,
    /// The last few lines of the chat, oldest first, for "again" and "that".
    pub earlier: &'a [String],
    /// The user's languages line, when known.
    pub languages: Option<&'a str>,
    /// What the Mac showed when the message was sent, when it came with it.
    pub screen: Option<&'a Tree>,
    /// Whether the turn before closed a tab, so a bare "close it" asks.
    pub closed_before: bool,
    /// The names of the user's connected apps, such as Fastmail.
    pub apps: &'a [String],
}

/// Runs one planner turn.
pub(crate) async fn plan(
    brain: &Brain<'_>,
    hands: &dyn Hands,
    describer: Option<&Describer>,
    show: &dyn Show,
    ask: &Ask<'_>,
    cancel: &CancellationToken,
) -> Outcome {
    let shown = Shown::new(show);
    let mut state = State {
        hands,
        cancel: cancel.clone(),
        describer,
        sees_images: brain.sees_images,
        picture: None,
        shown: &shown,
        goal: ask.message,
        tree: None,
        latest: None,
        page: None,
        acted: false,
        actions: 0,
        checked: 0,
        decider: Some(Decider {
            provider: brain.provider,
            model: brain.model.clone(),
            routing: brain.routing.clone(),
            user: brain.user.clone(),
            sees_images: brain.sees_images,
        }),
        done: None,
        unseen: false,
        pushed: 0,
        steps: Vec::new(),
        routed: None,
        tabs: Tabs::Checked {
            closed: 0,
            closed_before: ask.closed_before,
        },
        steered: Vec::new(),
    };
    // A request for the tools goes to them at once; anything else is judged
    // beside the screen read and the first reply, before a line uses the Mac.
    if let Some(word) = route::names_tools(ask.message) {
        let route = Route::Named(word);
        log::info!("planner route: {route}");
        state.routed = route.apps_why();
        return state.outcome(End::Task(ask.message.to_owned()));
    }

    let judge = Decider {
        provider: brain.provider,
        model: brain.model.clone(),
        routing: brain.routing.clone(),
        user: brain.user.clone(),
        sees_images: false,
    };
    let mut routing = Routing::new(route::judge(
        judge,
        route::state(ask.message, ask.earlier, ask.apps),
    ));
    let reading = Instant::now();
    // The screen the Mac pushed last is the freshest; the one sent with the
    // message saves reading it before the first reply.
    let pushed = hands.screens().and_then(Screens::newest);
    let (first, source) = match (pushed, ask.screen) {
        (Some(seen), _) => {
            state.pushed = seen.version;
            state.tree = Some(seen.update.tree);
            (Some(Ok(Ok(()))), "pushed by the Mac")
        }
        (None, Some(screen)) => {
            state.tree = Some(screen.clone());
            (Some(Ok(Ok(()))), "sent with the message")
        }
        (None, None) => {
            let read = routing
                .beside(cancel.run_until_cancelled(timeout(TREE_WAIT, state.read_tree())))
                .await;
            (read, "read")
        }
    };
    log::info!(
        "planner screen: {source} in {} ms",
        reading.elapsed().as_millis()
    );
    let mut screen = match first {
        None => return state.outcome(End::Cancelled),
        Some(Ok(Ok(()))) => state.tree_text(),
        Some(Ok(Err(MacError::Stopped))) => return state.outcome(End::MacStopped),
        Some(Ok(Err(MacError::Lost(reason)))) => format!("The screen could not be read: {reason}"),
        Some(Err(_)) => "The screen took too long to read; write look to try again.".to_owned(),
    };

    if let Some(why) = routing.landed().and_then(Route::apps_why) {
        state.routed = Some(why);
        return state.outcome(End::Task(ask.message.to_owned()));
    }

    // Common requests run with no model; one that does not work goes to it
    // with what happened.
    if !earlier_turn_open(ask)
        && let Some(shortcut) = instant(ask.message, state.tree.as_ref())
    {
        let started = Instant::now();
        let took = state.shortcut(shortcut).await;
        log::info!(
            "planner instant: {} in {} ms",
            if matches!(took, Took::Finished(_)) {
                "done"
            } else {
                "handed to the model"
            },
            started.elapsed().as_millis()
        );

        match took {
            Took::Finished(end) => return state.outcome(end),
            Took::Tried(results) => {
                routing.close();
                let now = state.seen_screen().unwrap_or_else(|| state.tree_text());
                screen = format!("{results}\n\n{now}");
            }
        }
    }

    // A request one step does picks its element first, with no screenshot;
    // when unsure or late, the model below decides.
    if !earlier_turn_open(ask) && !routing.is_closed() {
        match state.fast(brain, &mut routing).await {
            Fast::Finished(end) => return state.outcome(end),
            Fast::Apps(why) => {
                state.routed = Some(why);
                return state.outcome(End::Task(ask.message.to_owned()));
            }
            Fast::Tried(results) => {
                let now = state.seen_screen().unwrap_or_else(|| state.tree_text());
                screen = format!("{results}\n\n{now}");
            }
            Fast::Passed => {}
        }
    }

    let first = state.with_screen(first_message(ask, &screen));
    let mut messages = vec![Message::system(PROMPT), first];

    // The turn goes on until the model is done or the user stops it: no
    // count of replies ends it.
    loop {
        // What the user said into the turn goes in before the next reply.
        state.take_steers(&mut messages);
        // A cancel stops the turn between steps, never inside one, so what
        // it did is kept whole.
        let pass = state.pass(brain, &messages, &mut routing).await;

        if cancel.is_cancelled() {
            return state.outcome(End::Cancelled);
        }

        // The user spoke while the reply ran: what it had not run yet is
        // dropped, and the model hears them before it goes on, even when
        // it thought it was done.
        if state.shown.show.steered() && matches!(pass.end, None | Some(End::Done)) {
            state.done = None;
            messages.push(Message::assistant(pass.written));
            strip_pictures(&mut messages);
            let results = match pass.feedback.is_empty() {
                true => "Results: what ran is above.".to_owned(),
                false => pass.feedback,
            };
            messages.push(state.with_screen(results));
            continue;
        }

        if let Some(end) = pass.end {
            let not_done = match end {
                End::Done => state.not_done().await,
                _ => None,
            };
            let Some(why) = not_done else {
                return state.outcome(end);
            };

            // The screen says otherwise: the model hears why and goes on.
            state.done = None;
            messages.push(Message::assistant(pass.written));
            strip_pictures(&mut messages);
            let told = format!(
                "A check of the screen says the request is not done yet: {why}. Carry on, or \
                 write done again if it is."
            );
            messages.push(state.with_screen(told));
            continue;
        }

        // Only words and no step: the model answered.
        if pass.feedback.is_empty() && pass.ran == 0 {
            return state.outcome(End::Done);
        }

        messages.push(Message::assistant(pass.written));
        let results = if pass.feedback.is_empty() {
            "Results: all ran. Carry on, or write done.".to_owned()
        } else {
            pass.feedback
        };

        strip_pictures(&mut messages);
        messages.push(state.with_screen(results));
    }
}

/// A picture is sent once: the model saw it, and the screen moves on.
fn strip_pictures(messages: &mut [Message]) {
    for message in messages {
        if message.parts.is_some() {
            *message = message.strip_binary_data();
        }
    }
}

/// Whether the request may follow up the chat's last one, as in "again" or
/// "the other one": shortcuts only take requests that stand alone, which
/// they always do, so this only keeps them off when the last turn was
/// stopped mid-way.
fn earlier_turn_open(ask: &Ask<'_>) -> bool {
    ask.earlier
        .last()
        .is_some_and(|line| line.starts_with("Note: the user stopped"))
}

fn first_message(ask: &Ask<'_>, screen: &str) -> String {
    let mut text = String::new();

    if let Some(languages) = ask.languages {
        let _ = writeln!(text, "{languages}");
    }

    if let Some(apps) = route::apps_line(ask.apps) {
        let _ = writeln!(text, "{apps}");
    }

    if !ask.earlier.is_empty() {
        let _ = writeln!(text, "Earlier in this chat:");

        for line in ask.earlier {
            let _ = writeln!(text, "{line}");
        }
    }

    let _ = write!(
        text,
        "The user said: {}\n\n{screen}\n\nReply with command lines only.",
        ask.message
    );
    text
}

/// Words shown so far, kept to save the turn.
pub(crate) struct Shown<'a> {
    show: &'a dyn Show,
    said: Mutex<String>,
    /// The latest `say` line, held back: the user reads one short result,
    /// not every step's line run together.
    held: Mutex<Option<String>>,
    /// Words the model wrote this reply outside any command. They are a
    /// draft of the result: a later reply's words or `done` replace them.
    draft: Mutex<String>,
}

impl<'a> Shown<'a> {
    pub(crate) fn new(show: &'a dyn Show) -> Self {
        Self {
            show,
            said: Mutex::new(String::new()),
            held: Mutex::new(None),
            draft: Mutex::new(String::new()),
        }
    }
}

impl Shown<'_> {
    /// A `say` line: it replaces the one held before it.
    fn say(&self, line: &str) {
        let line = line.trim();

        if !line.is_empty() {
            lock(&self.draft).clear();
            *lock(&self.held) = Some(line.to_owned());
        }
    }

    /// Words the model wrote outside a command, as they come.
    fn draft(&self, words: &str) {
        lock(&self.draft).push_str(words);
    }

    /// The reply ended: its words, if any, are the line held for the
    /// result, in place of an earlier reply's.
    fn end_draft(&self) {
        let draft = std::mem::take(&mut *lock(&self.draft));

        if !draft.trim().is_empty() {
            *lock(&self.held) = Some(draft.trim().to_owned());
        }
    }

    /// The result: `words` when given, else the last words or `say` line.
    fn finish(&self, words: Option<&str>) {
        self.end_draft();
        let held = lock(&self.held).take();

        if let Some(line) = words
            .filter(|w| !w.trim().is_empty())
            .map(str::to_owned)
            .or(held)
        {
            self.line(&line);
        }
    }

    fn words(&self, words: &str) {
        self.said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_str(words);
        self.show.said(words);
    }

    /// A line of its own, after the words before it.
    fn line(&self, line: &str) {
        let line = plain_dashes(line.trim());
        let line = line.as_str();

        if line.is_empty() {
            return;
        }

        let empty = self
            .said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty();
        self.words(&if empty {
            line.to_owned()
        } else {
            format!(" {line}")
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What one reply of the model did.
struct Pass {
    /// What it wrote, for the next reply's history.
    written: String,
    /// Steps that ran.
    ran: usize,
    /// What goes back to it; empty when nothing needs saying.
    feedback: String,
    end: Option<End>,
}

/// The turn so far.
struct State<'a> {
    hands: &'a dyn Hands,
    /// Stops the turn at the next line.
    cancel: CancellationToken,
    describer: Option<&'a Describer>,
    /// Whether the model reads pictures itself.
    sees_images: bool,
    /// A picture of the screen `see` took, for the model's next reply.
    picture: Option<ContentPart>,
    shown: &'a Shown<'a>,
    goal: &'a str,
    /// The element list the model saw last, which its numbers name.
    tree: Option<Tree>,
    /// The screen after the last action, which the model sees once the
    /// reply's lines ran.
    latest: Option<Tree>,
    /// The Chrome page the model read last, whose numbers `page` lines use.
    page: Option<Page>,
    /// Whether a step changed something on the Mac this turn.
    acted: bool,
    /// How many steps changed something on the Mac this turn, and how many
    /// had when done was last checked.
    actions: usize,
    checked: usize,
    /// Asks the live model whether the turn is done and whether a line
    /// still fits the screen; `None` where nothing judges.
    decider: Option<Decider<'a>>,
    /// The words of the done line, shown once the turn ends done.
    done: Option<String>,
    /// Whether `tree` is a screen an open left that the model has not
    /// seen, so its numbers mean nothing to it yet.
    unseen: bool,
    /// The newest pushed screen the model was shown, by its version.
    pushed: u64,
    steps: Vec<Step>,
    /// Why the request was routed to the connected apps, when it was.
    routed: Option<String>,
    /// How `cmd+w` is checked against the user's words.
    tabs: Tabs,
    /// What the user said into the turn, taken so far.
    steered: Vec<String>,
}

/// Whether a turn checks the tabs it closes against the user's words.
enum Tabs {
    /// `goal` is what the user said.
    Checked { closed: usize, closed_before: bool },
    /// `goal` is not the user's words, as in live talk, whose model hears
    /// them: only keys that close more than a tab are refused.
    Unchecked,
}

/// What a shortcut came to.
enum Took {
    /// It did the request, or the turn ended while it ran.
    Finished(End),
    /// What it did, for the model to go on from.
    Tried(String),
}

/// What the fast path came to.
enum Fast {
    /// Its step did the request, or the turn ended while it ran.
    Finished(End),
    /// The request goes to the connected apps, judged while it picked.
    Apps(String),
    /// Its step ran and did not do it: what happened, for the model.
    Tried(String),
    /// It picked nothing it was sure of, in time.
    Passed,
}

/// What a line did, for the results.
enum Ran {
    /// A step that worked, with what it did.
    Worked(String),
    /// It failed: the rest of the reply is skipped.
    Failed(String),
    /// It read the screen, which goes back to the model.
    Saw(String),
    /// A click that left the screen as it was: the rest of the reply is
    /// skipped, since it counted on a change.
    Unchanged(String),
    End(End),
    /// Nothing to report.
    Quiet,
}

impl<'a> State<'a> {
    fn mark_acted(&mut self) {
        self.acted = true;
        self.actions += 1;
    }

    fn outcome(self, end: End) -> Outcome {
        // A turn that ends without done still shows its last line; one
        // handed on leaves the reply to the full assistant.
        match end {
            End::Task(_) => {}
            End::Done => self.shown.finish(self.done.as_deref()),
            _ => self.shown.finish(None),
        }

        let said = self
            .shown
            .said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Outcome {
            end,
            said,
            steps: self.steps,
            routed: self.routed,
            steered: self.steered,
        }
    }

    /// Adds what the user said into the turn to the last message, for the
    /// model's next reply. False when they said nothing.
    fn take_steers(&mut self, messages: &mut [Message]) -> bool {
        let said = self.shown.show.take_steers();
        let Some(last) = messages.last_mut() else {
            return false;
        };

        if said.is_empty() {
            return false;
        }

        log::info!("planner turn: the user said {} more", said.len());

        for words in &said {
            let _ = write!(
                last.content,
                "\n\nThe user just said, while you worked: {words}\nIt comes after the \
                 request and may correct or change it: follow it from here. Lines you wrote \
                 before it that did not run were dropped."
            );
        }

        self.steered.extend(said);
        true
    }

    /// Streams one reply, running each line as it completes.
    async fn pass(
        &mut self,
        brain: &Brain<'_>,
        messages: &[Message],
        routing: &mut Routing<'_>,
    ) -> Pass {
        let request = CompletionRequest {
            model: brain.model.clone(),
            messages: messages.to_vec(),
            tools: Vec::new(),
            max_tokens: Some(MAX_REPLY_TOKENS),
            reasoning: brain.reasoning,
            reasoning_summary: None,
            sampling: SamplingParams::default(),
            modalities: Vec::new(),
            audio_config: None,
            image_config: None,
            user: Some(brain.user.clone()),
            provider_preferences: brain.routing.clone(),
            session_id: None,
        };
        let (lines, mut queue) = mpsc::unbounded_channel::<(String, Result<Line, String>)>();
        // Cut once a line ends the reply, so the model stops writing.
        let cut = CancellationToken::new();
        let shown = self.shown;
        let asked = Instant::now();
        let prompt_chars: usize = messages.iter().map(|m| m.content.len()).sum();
        let pictured = messages.last().is_some_and(|m| m.parts.is_some());
        let cancel = self.cancel.clone();
        let reading = async {
            let mut stream = brain.provider.complete(request);
            let mut first = true;
            let mut reader = LineReader::default();
            let mut failure = None;
            let handle = |pieces: Vec<Piece>| {
                for piece in pieces {
                    match piece {
                        Piece::Said(words) => shown.draft(&words),
                        Piece::Line { raw, line } => {
                            let _ = lines.send((raw, line));
                        }
                    }
                }
            };

            loop {
                let event = tokio::select! {
                    biased;
                    _ = cut.cancelled() => break,
                    _ = cancel.cancelled() => break,
                    event = timeout(MODEL_IDLE, stream.next()) => event,
                };

                match event {
                    Ok(Some(Ok(StreamEvent::ContentDelta(delta)))) => {
                        if first {
                            first = false;
                            log::info!(
                                "planner model: first words after {} ms, prompt {prompt_chars} chars{}",
                                asked.elapsed().as_millis(),
                                if pictured { " and a picture" } else { "" }
                            );
                        }

                        handle(reader.push(&delta));
                    }
                    Ok(Some(Ok(StreamEvent::Finished(_)))) | Ok(None) => {
                        handle(reader.finish());
                        break;
                    }
                    Ok(Some(Ok(_))) => {}
                    // Provider errors can echo upstream bodies; only the fact is kept.
                    Ok(Some(Err(_))) => {
                        failure = Some("the model request failed".to_owned());
                        break;
                    }
                    Err(_) => {
                        failure = Some("the model stopped writing".to_owned());
                        break;
                    }
                }
            }

            drop(lines);
            // Its history holds the lines as read, without any markup it wrote.
            (reader.written().to_owned(), failure)
        };
        let running = async {
            let mut ran = 0;
            let mut feedback = String::new();
            let mut end = None;

            loop {
                // Until a line uses the Mac, a judgment that lands on the
                // apps hands the request on without waiting for one.
                let next = match routing.until_apps(queue.recv()).await {
                    Ok(next) => next,
                    Err(why) => {
                        self.routed = Some(why);
                        end = Some(End::Task(self.goal.to_owned()));
                        cut.cancel();
                        break;
                    }
                };
                let Some((raw, line)) = next else {
                    break;
                };
                let line = match line {
                    Ok(line) => line,
                    Err(reason) => {
                        let _ = writeln!(feedback, "- {raw}: not run, {reason}");
                        cut.cancel();
                        break;
                    }
                };
                let ends_pass =
                    line.ends_pass() && !(matches!(line, Line::Open(_)) && self.tables());

                if cancel.is_cancelled() {
                    cut.cancel();
                    break;
                }

                // The user said something new: lines written before it are
                // for the old request, and are dropped.
                if shown.show.steered() {
                    let _ = writeln!(feedback, "- {raw}: not run, the user spoke first");
                    cut.cancel();
                    break;
                }

                // The first line that would use the Mac waits for the route.
                if !matches!(
                    line,
                    Line::Say(_) | Line::Task(_) | Line::Done(_) | Line::Wait(_)
                ) && let Some(why) = routing
                    .settle(ROUTE_WAIT)
                    .await
                    .as_ref()
                    .and_then(Route::apps_why)
                {
                    self.routed = Some(why);
                    end = Some(End::Task(self.goal.to_owned()));
                    cut.cancel();
                    break;
                }

                // A screen that moved on since the line was written may
                // not be the one it was meant for: the model looks again.
                if acts(&line)
                    && let Some(why) = self.stale(&raw).await
                {
                    cut.cancel();
                    let _ = writeln!(
                        feedback,
                        "- {raw}: not run, the screen changed since it was written ({why}). \
                         The lines after it did not run."
                    );
                    break;
                }

                let written_at = asked.elapsed().as_millis();
                let running = Instant::now();
                let result = self.run(line).await;
                log::info!(
                    "planner line {raw:?}: written at {written_at} ms, ran in {} ms",
                    running.elapsed().as_millis()
                );

                match result {
                    Ran::Worked(detail) => {
                        ran += 1;
                        let _ = writeln!(feedback, "- {raw}: {detail}");
                    }
                    Ran::Failed(reason) => {
                        cut.cancel();
                        let _ = writeln!(
                            feedback,
                            "- {raw}: failed, {reason}. The lines after it did not run."
                        );
                        let _ = write!(feedback, "\n{}\n", self.fresh_tree().await);
                        break;
                    }
                    Ran::Saw(screen) => {
                        ran += 1;
                        let _ = write!(feedback, "- {raw}:\n{screen}\n");
                    }
                    // The plan expected a change it did not see: the model
                    // looks again before going on.
                    Ran::Unchanged(detail) => {
                        ran += 1;
                        cut.cancel();
                        let _ = writeln!(
                            feedback,
                            "- {raw}: {detail}. The lines after it did not run."
                        );
                        break;
                    }
                    Ran::End(found) => {
                        end = Some(found);
                        cut.cancel();
                        break;
                    }
                    Ran::Quiet => {}
                }

                if ends_pass {
                    cut.cancel();
                    break;
                }
            }

            // Lines written after the reply was cut never run.
            queue.close();

            // The screen as the last action left it, so no reply is spent on look.
            if end.is_none()
                && let Some(screen) = self.seen_screen()
            {
                let _ = write!(feedback, "\nThe screen now:\n{screen}\n");
            }

            (ran, feedback, end)
        };
        let ((written, failure), (ran, feedback, end)) = tokio::join!(reading, running);

        // After done the result is shown: words written past it are dropped.
        if end == Some(End::Done) {
            lock(&self.shown.draft).clear();
        } else {
            self.shown.end_draft();
        }

        log::info!("planner pass: {} ms", asked.elapsed().as_millis());
        let end = end.or_else(|| failure.map(End::ModelFailed));
        // Only results the model needs go back; plain successes stay short.
        let feedback = if feedback.is_empty() {
            feedback
        } else {
            format!("Results:\n{feedback}")
        };
        Pass {
            written,
            ran,
            feedback,
            end,
        }
    }

    /// Runs a request that needs no model.
    async fn shortcut(&mut self, shortcut: Shortcut) -> Took {
        let (lines, done) = match shortcut {
            Shortcut::Run { lines, done } => (lines, done),
            Shortcut::ReadPage => {
                return match self.read_page().await {
                    Ran::Saw(page) => Took::Tried(format!("Already read with page:\n{page}")),
                    Ran::End(end) => Took::Finished(end),
                    _ => Took::Tried(String::new()),
                };
            }
        };
        // A key press that changed nothing, such as cmd+w where no tab
        // closed, did not do it.
        let verify = lines.iter().any(|line| matches!(line, Line::Press(_)));
        let mut results = String::new();

        for line in lines {
            let raw = line_text(&line);

            match self.run(line).await {
                Ran::Worked(detail) | Ran::Saw(detail) => {
                    let _ = writeln!(results, "- {raw}: {}", first_line(&detail));
                }
                Ran::Quiet => {}
                Ran::End(end) => return Took::Finished(end),
                Ran::Unchanged(detail) | Ran::Failed(detail) => {
                    let _ = writeln!(results, "- {raw}: {detail}");
                    return Took::Tried(format!(
                        "Already tried for this request, without the model:\n{results}"
                    ));
                }
            }
        }

        // A shortcut that changed nothing on the screen did not do it.
        if verify && self.unchanged_after_shortcut() {
            return Took::Tried(format!(
                "Already tried for this request, without the model, and the screen did not \
                 change:\n{results}"
            ));
        }

        self.shown.finish(Some(&done));
        Took::Finished(End::Done)
    }

    /// The fast path: the one step the request is, picked from the element
    /// list by name or by the pick model within `PICK_WAIT`, runs at once.
    /// The route judgment goes on beside the pick; one that lands on the
    /// apps first wins.
    async fn fast(&mut self, brain: &Brain<'_>, routing: &mut Routing<'_>) -> Fast {
        let started = Instant::now();
        let screen = self.tree_text();
        let (line, source) = match fast::by_name(self.goal, &screen) {
            Some(line) => (line, "by name"),
            None => {
                let Some(model) = &brain.pick else {
                    return Fast::Passed;
                };
                // A pick made while the user paused, on this same screen,
                // is taken rather than asked again.
                let ahead = self
                    .hands
                    .screens()
                    .filter(|_| self.pushed > 0)
                    .and_then(|screens| screens.expected(self.goal, self.pushed));
                let reused = ahead.is_some();
                let picking = async {
                    match ahead {
                        Some(ahead) => ahead
                            .pick()
                            .await
                            .ok_or_else(|| anyhow::anyhow!("the pick made ahead failed")),
                        None => {
                            fast::pick(brain.provider, model, &brain.user, self.goal, &screen).await
                        }
                    }
                };
                let picked = routing.until_apps(timeout(PICK_WAIT, picking)).await;

                if reused {
                    log::info!(
                        "planner fast: took the pick made ahead after {} ms",
                        started.elapsed().as_millis()
                    );
                }
                let took = started.elapsed().as_millis();
                let pick = match picked {
                    Err(why) => return Fast::Apps(why),
                    Ok(Err(_)) => {
                        log::info!("planner fast: no pick within {took} ms; the model goes on");
                        return Fast::Passed;
                    }
                    Ok(Ok(Err(error))) => {
                        log::info!("planner fast: the pick failed in {took} ms: {error:#}");
                        return Fast::Passed;
                    }
                    Ok(Ok(Ok(pick))) => pick,
                };
                let sure = pick.sure;
                let Some(line) = pick.sure_line() else {
                    log::info!("planner fast: unsure ({sure:.2}) in {took} ms; the model goes on");
                    return Fast::Passed;
                };
                // A request the connected apps can do goes to them even with
                // a button for it on the screen: the route judgment gets what
                // is left of the pick's time to say so.
                let left = PICK_WAIT.saturating_sub(started.elapsed());

                if let Some(why) = routing
                    .settle(left)
                    .await
                    .as_ref()
                    .and_then(Route::apps_why)
                {
                    return Fast::Apps(why);
                }

                (line, "by the pick model")
            }
        };
        let picked = started.elapsed().as_millis();
        let done = match &line {
            Line::Click { at, .. } => match self.resolve(at) {
                Ok(index) => format!("Clicked {}.", self.name_of(index).trim_matches('"')),
                Err(_) => return Fast::Passed,
            },
            Line::Press(press) => format!("Pressed {press}."),
            _ => return Fast::Passed,
        };
        let raw = line_text(&line);
        // A line runs on the Mac: the route no longer counts.
        routing.close();
        let acting = Instant::now();
        let ran = self.run(line).await;
        log::info!(
            "planner fast: {raw} picked {source} in {picked} ms, ran in {} ms",
            acting.elapsed().as_millis()
        );

        match ran {
            Ran::Worked(_) | Ran::Saw(_) | Ran::Quiet => {
                self.shown.finish(Some(&done));
                Fast::Finished(End::Done)
            }
            Ran::End(end) => Fast::Finished(end),
            Ran::Unchanged(detail) | Ran::Failed(detail) => Fast::Tried(format!(
                "Already tried for this request, without the model:\n- {raw}: {detail}"
            )),
        }
    }

    /// Whether the last step reported that the screen stayed as it was.
    fn unchanged_after_shortcut(&self) -> bool {
        self.steps
            .last()
            .is_some_and(|step| step.output.ends_with("(the screen did not change)"))
    }

    /// Runs one line.
    async fn run(&mut self, line: Line) -> Ran {
        if let Some(refused) = self.safety(&line) {
            return refused;
        }

        match line {
            Line::Say(words) => {
                self.shown.say(&words);
                Ran::Quiet
            }
            Line::Done(words) => {
                self.done = words;
                Ran::End(End::Done)
            }
            Line::Task(goal) => Ran::End(End::Task(goal)),
            Line::Run(command) => self.run_command(command).await,
            Line::Server(command) => self.server_command(command).await,
            Line::Work(work) => match self.hands.work(work).await {
                Ok(()) => Ran::Worked(format!("Working in the {work} from now on.")),
                Err(MacError::Stopped) => Ran::End(End::MacStopped),
                Err(e) => Ran::Failed(format!("Could not work in the {work}: {e}")),
            },
            Line::Wait(wait) => {
                let _ = self
                    .cancel
                    .run_until_cancelled(tokio::time::sleep(wait.min(MAX_WAIT)))
                    .await;
                Ran::Quiet
            }
            Line::Look => self.look(MacTool::Look, json!({}), None).await,
            Line::LookMore => match self.look(MacTool::Look, json!({ "all": true }), None).await {
                Ran::Saw(_) => Ran::Saw(self.tree_text_all()),
                ran => ran,
            },
            Line::Find(words) => {
                let args = json!({ "find": words });
                self.look(MacTool::Look, args, Some(words)).await
            }
            Line::Screenshot(focus) => match self.screenshot_refused() {
                Some(reason) => Ran::Failed(reason),
                None => self.screenshot(focus).await,
            },
            // A model that cannot see gets the screen described instead.
            Line::See(focus) if !self.sees_images => self.screenshot(focus).await,
            Line::See(focus) => self.see(focus).await,
            Line::Page => self.read_page().await,
            Line::PageClick(at) => {
                let element = match self.resolve_on_page(&at) {
                    Ok(element) => element,
                    Err(reason) => return Ran::Failed(reason),
                };
                let request = Request::BrowserClick { tab: None, element };
                let description = format!("click {} on the page", self.page_name_of(element));
                let args = json!({ "element": element.0 });
                self.act(MacTool::ChromeClick, args, description, request, None)
                    .await
            }
            Line::PageType { at, text, submit } => {
                let element = match self.resolve_on_page(&at) {
                    Ok(element) => element,
                    Err(reason) => return Ran::Failed(reason),
                };
                let description = format!(
                    "type \"{}\" on the page",
                    crate::apps::permissions::shorten(&text, 40)
                );
                let args = json!({ "element": element.0, "text": text, "submit": submit });
                let request = Request::BrowserType {
                    tab: None,
                    element,
                    text,
                    submit,
                };
                self.act(MacTool::ChromeType, args, description, request, None)
                    .await
            }
            Line::Click { at, button, count } => {
                let index = match self.resolve(&at) {
                    Ok(index) => index,
                    Err(reason) => {
                        return match at {
                            Spot::Named(name) => {
                                self.grounded_click(&name, button, count, reason).await
                            }
                            Spot::Element(_) => Ran::Failed(reason),
                        };
                    }
                };
                let args = json!({
                    "element": index,
                    "button": if button == MouseButton::Right { "right" } else { "left" },
                    "double": count == 2,
                });
                let request = Request::Click {
                    target: self.target(index),
                    button,
                    count,
                };
                let description = format!("{} {}", click_word(button, count), self.name_of(index));
                log::info!("planner click: {at:?} is element {index}, {description}");
                self.act(
                    MacTool::Click,
                    args,
                    description,
                    request,
                    Some(SETTLE_CLICK_MS),
                )
                .await
            }
            Line::Type { into, text } => {
                if let Some(at) = into {
                    let index = match self.resolve(&at) {
                        Ok(index) => index,
                        Err(reason) => return Ran::Failed(reason),
                    };
                    let request = Request::Click {
                        target: self.target(index),
                        button: MouseButton::Left,
                        count: 1,
                    };
                    let description = format!("click {}", self.name_of(index));
                    let args = json!({ "element": index });

                    // Typing follows at once: nothing to wait for.
                    if let ran @ (Ran::Failed(_) | Ran::End(_)) = self
                        .act(MacTool::Click, args, description, request, None)
                        .await
                    {
                        return ran;
                    }
                }

                let description =
                    format!("type \"{}\"", crate::apps::permissions::shorten(&text, 40));
                let args = json!({ "text": text });
                let request = Request::Type { text };
                self.act(
                    MacTool::Type,
                    args,
                    description,
                    request,
                    Some(SETTLE_TYPE_MS),
                )
                .await
            }
            Line::Press(press) => {
                if let Some(reason) = self.refusal(&press) {
                    log::info!("planner refused {press}: {reason}");
                    return Ran::Failed(reason);
                }

                let closes_tab = guard::closes_tab(&press);
                let args = json!({ "keys": press.to_string() });
                let description = format!("press {press}");
                let request = Request::Key { press };
                let ran = self
                    .act(
                        MacTool::Key,
                        args,
                        description,
                        request,
                        Some(SETTLE_KEY_MS),
                    )
                    .await;

                if closes_tab
                    && matches!(ran, Ran::Worked(_))
                    && let Tabs::Checked { closed, .. } = &mut self.tabs
                {
                    *closed += 1;
                }

                ran
            }
            Line::Scroll { at, dx, dy } => {
                let index = match at.as_ref().map(|at| self.resolve(at)).transpose() {
                    Ok(index) => index,
                    Err(reason) => return Ran::Failed(reason),
                };
                let (direction, lines) = match (dx.signum(), dy.signum()) {
                    (_, 1) => ("down", dy),
                    (_, -1) => ("up", -dy),
                    (1, _) => ("right", dx),
                    _ => ("left", -dx),
                };
                let args = json!({ "direction": direction, "lines": lines, "element": index });
                let request = Request::Scroll {
                    at: index.map(|index| self.target(index)),
                    dx,
                    dy,
                };
                let description = format!("scroll {direction}");
                self.act(
                    MacTool::Scroll,
                    args,
                    description,
                    request,
                    Some(SETTLE_SCROLL_MS),
                )
                .await
            }
            Line::Open(target) => {
                let args = json!({ "target": target });
                let description = format!("open {target}");
                let request = Request::Open { target };
                let ran = self
                    .act(
                        MacTool::Open,
                        args,
                        description,
                        request,
                        Some(SETTLE_OPEN_MS),
                    )
                    .await;

                let detail = match ran {
                    Ran::Worked(detail) | Ran::Unchanged(detail) => detail,
                    ran => return ran,
                };

                // A Mac that waited for the screen sent it back with the
                // step: later lines name its elements, and the model sees
                // it once the reply ran.
                if let Some(screen) = self.latest.take() {
                    self.tree = Some(screen);
                    self.unseen = true;
                    return Ran::Worked(detail);
                }

                tokio::time::sleep(OPEN_SETTLE).await;
                Ran::Saw(format!("{detail}\n{}", self.fresh_tree().await))
            }
        }
    }

    /// Runs an acting request as a step. On a Mac that pushes its screen,
    /// it runs plain and then waits for the push that shows what it did. On
    /// one that keeps element tables it runs as an `Act` that waits up to
    /// `settle_ms` for the screen to change and sends it back; `None` sends
    /// it plain and waits for nothing.
    async fn act(
        &mut self,
        tool: MacTool,
        args: Value,
        description: String,
        request: Request,
        settle_ms: Option<u32>,
    ) -> Ran {
        let id = step_id();
        self.shown.show.started(&Started {
            id: id.clone(),
            tool,
            args: args.clone(),
            description,
        });
        let hands = self.hands;
        let watched = settle_ms
            .and(hands.screens())
            .and_then(|screens| Some((screens, screens.newest()?)));
        let (ran, output, success) = match watched {
            Some((screens, before)) => self.act_watched(tool, request, screens, before).await,
            None => self.act_asked(tool, request, settle_ms).await,
        };
        self.record(id, tool, args, output, success);
        ran
    }

    async fn act_asked(
        &mut self,
        tool: MacTool,
        request: Request,
        settle_ms: Option<u32>,
    ) -> (Ran, String, bool) {
        let request = match settle_ms {
            Some(settle_ms) if self.tables() => Request::Act {
                action: Box::new(request),
                settle_ms,
                max_elements: MAX_ELEMENTS,
            },
            _ => request,
        };
        let started = Instant::now();
        let reply = self.hands.ask(&request).await;
        log::info!(
            "planner step: {} in {} ms",
            Into::<&'static str>::into(tool),
            started.elapsed().as_millis()
        );
        self.answered(tool, reply)
    }

    /// Runs `request` plain, then waits for the screen the Mac pushes after
    /// it, from `before`, and says what changed. Return in a browser's
    /// address bar that opened nothing is pressed again, then the address
    /// is opened.
    async fn act_watched(
        &mut self,
        tool: MacTool,
        request: Request,
        screens: &Screens,
        before: Seen,
    ) -> (Ran, String, bool) {
        let action = match &request {
            Request::Click { .. } => Action::Click,
            Request::Type { .. } => Action::Type,
            Request::Key { press } => Action::key(press),
            Request::Scroll { .. } => Action::Scroll,
            Request::Open { .. } => Action::Open,
            _ => return self.act_asked(tool, request, None).await,
        };
        let started = Instant::now();
        let reply = self.hands.ask(&request).await;
        let acting = started.elapsed();
        let (ran, output, success) = self.answered(tool, reply);

        let Ran::Worked(mut detail) = ran else {
            return (ran, output, success);
        };
        // What follows joins it with semicolons.
        detail.truncate(detail.trim_end_matches('.').len());

        let mut waited = screens
            .after(Some(&before), action.wait(Some(&before.update)))
            .await;
        let mut tries = 0;

        while action == Action::Return
            && let Some(retry) = screen::retry(Some(&before), &waited, tries)
        {
            tries += 1;
            let (request, again, note) = match retry {
                Retry::Return => (
                    Request::Key {
                        press: KeyPress {
                            key: "return".to_owned(),
                            modifiers: Vec::new(),
                        },
                    },
                    Action::Return,
                    "no page opened, so pressed Return again".to_owned(),
                ),
                Retry::Open(url) => (
                    Request::Open {
                        target: url.clone(),
                    },
                    Action::Open,
                    format!("still no page, so opened {url}"),
                ),
            };
            let mark = screens.newest();

            match self.hands.ask(&request).await {
                Ok(Reply::Done { .. } | Reply::Acted(_)) => {}
                Err(MacError::Stopped) => {
                    return (
                        Ran::End(End::MacStopped),
                        "The user pressed Stop on their Mac.".to_owned(),
                        false,
                    );
                }
                Ok(_) | Err(MacError::Lost(_)) => break,
            }

            let _ = write!(detail, "; {note}");
            waited = screens
                .after(mark.as_ref(), again.wait(Some(&before.update)))
                .await;
        }

        let feedback = screen::feedback(action, Some(&before), &waited);
        log::info!(
            "planner screen: {} acted in {} ms, {} after {} ms{}: {feedback}",
            Into::<&'static str>::into(tool),
            acting.as_millis(),
            waited.how,
            waited.took.as_millis(),
            if tries > 0 {
                format!(" ({tries} retries)")
            } else {
                String::new()
            }
        );

        if let Some(seen) = waited.after {
            self.pushed = seen.version;
            self.latest = Some(seen.update.tree);
        }

        let _ = write!(detail, "; {feedback}");
        // A click, Return or scroll that changed nothing skips the lines
        // that counted on it.
        let ran = if screen::unchanged(action, waited.how) {
            Ran::Unchanged(detail.clone())
        } else {
            Ran::Worked(detail.clone())
        };
        (ran, detail, true)
    }

    /// What an acting request's reply means for the turn.
    fn answered(&mut self, tool: MacTool, reply: Result<Reply, MacError>) -> (Ran, String, bool) {
        match reply {
            Ok(Reply::Acted(acted)) => {
                self.mark_acted();
                log::info!(
                    "planner act: {} ms acting, {} ms until the screen {}, {} ms reading it",
                    acted.timing.act_ms,
                    acted.timing.settle_ms,
                    if acted.changed { "changed" } else { "stayed" },
                    acted.timing.read_ms
                );
                let mut detail = if acted.detail.trim().is_empty() {
                    "done".to_owned()
                } else {
                    acted.detail
                };

                if !acted.changed {
                    detail.push_str(" (the screen did not change)");
                }

                // The Mac only glances at the top of the window, so a click
                // deep in a page counts as changing nothing only when the
                // screen it sent back reads the same as before.
                let before = self.latest.as_ref().or(self.tree.as_ref());
                let same = acted
                    .screen
                    .as_ref()
                    .is_some_and(|after| before.is_some_and(|before| before.text == after.text));

                if let Some(screen) = acted.screen {
                    self.latest = Some(screen);
                }

                let ran = if !acted.changed && same && tool == MacTool::Click {
                    Ran::Unchanged(detail.clone())
                } else {
                    Ran::Worked(detail.clone())
                };
                (ran, detail, true)
            }
            Ok(Reply::Done { detail }) => {
                self.mark_acted();
                let detail = if detail.trim().is_empty() {
                    "done".to_owned()
                } else {
                    detail
                };
                (Ran::Worked(detail.clone()), detail, true)
            }
            Ok(reply) => {
                let reason = failure(reply);
                (Ran::Failed(reason.clone()), reason, false)
            }
            Err(MacError::Stopped) => (
                Ran::End(End::MacStopped),
                "The user pressed Stop on their Mac.".to_owned(),
                false,
            ),
            Err(MacError::Lost(reason)) => (
                Ran::End(End::Failed(reason.clone())),
                format!("Could not use the user's Mac: {reason}"),
                false,
            ),
        }
    }

    fn record(&mut self, id: String, tool: MacTool, args: Value, output: String, success: bool) {
        let step = Step {
            id,
            tool,
            args,
            output,
            success,
        };
        self.shown.show.ended(&step);
        self.steps.push(step);
    }

    /// Reads the screen as a step; `find` keeps only matching elements.
    async fn look(&mut self, tool: MacTool, args: Value, find: Option<String>) -> Ran {
        let id = step_id();
        let description = match &find {
            Some(words) => format!("find \"{words}\""),
            None => "look at the screen".to_owned(),
        };
        self.shown.show.started(&Started {
            id: id.clone(),
            tool,
            args: args.clone(),
            description,
        });

        let read = self.ask_tree().await;
        let (ran, success) = match read {
            Ok(Ok(())) => match &find {
                Some(words) => (Ran::Saw(self.found(words)), true),
                None => (Ran::Saw(self.tree_text()), true),
            },
            Ok(Err(reason)) => (Ran::Failed(reason), false),
            Err(MacError::Stopped) => (Ran::End(End::MacStopped), false),
            // The link broke: nothing more can be done or checked, so the
            // turn ends rather than claim a result it cannot see.
            Err(MacError::Lost(reason)) => (Ran::End(End::Failed(reason)), false),
        };
        let output = match &ran {
            Ran::Saw(text) | Ran::Failed(text) => text.clone(),
            Ran::End(End::Failed(reason)) => format!("Could not use the user's Mac: {reason}"),
            _ => "The user pressed Stop on their Mac.".to_owned(),
        };
        self.record(id, tool, args, output, success);
        ran
    }

    async fn screenshot(&mut self, focus: String) -> Ran {
        let Some(describer) = self.describer else {
            return Ran::Failed("no model here reads screenshots; use look".to_owned());
        };
        let id = step_id();
        let args = json!({ "looking_for": focus });
        self.shown.show.started(&Started {
            id: id.clone(),
            tool: MacTool::Screenshot,
            args: args.clone(),
            description: "take a screenshot".to_owned(),
        });
        let shot = match self
            .hands
            .ask(&Request::Screenshot {
                max_side: screenshot_side(!focus.is_empty()),
            })
            .await
        {
            Ok(Reply::Screenshot(shot)) => Ok(shot),
            Ok(reply) => Err(Ran::Failed(failure(reply))),
            Err(MacError::Stopped) => Err(Ran::End(End::MacStopped)),
            Err(MacError::Lost(reason)) => Err(Ran::Failed(reason)),
        };
        let ran = match shot {
            Ok(shot) => {
                let focus = (!focus.is_empty()).then_some(focus.as_str());
                match describer
                    .describe_screen(&shot.jpeg, (shot.width, shot.height), self.goal, focus)
                    .await
                {
                    // Points in it cannot be clicked from here: the lines click elements.
                    Ok(description) => Ran::Saw(format!(
                        "{description}\nClick listed elements by number or name; write look \
                         for the list."
                    )),
                    Err(_) => Ran::Failed("the screenshot could not be read".to_owned()),
                }
            }
            Err(ran) => ran,
        };
        let (output, success) = match &ran {
            Ran::Saw(text) => (text.clone(), true),
            Ran::Failed(text) => (text.clone(), false),
            _ => ("The user pressed Stop on their Mac.".to_owned(), false),
        };
        self.record(id, MacTool::Screenshot, args, output, success);
        ran
    }

    /// Takes a picture of the screen for the model's next reply. A Mac that
    /// pushes pictures has one already, which the next reply carries.
    async fn see(&mut self, focus: String) -> Ran {
        if self.pushed_frame().is_some() {
            return Ran::Saw(
                "The newest picture of the screen comes with the next message.".to_owned(),
            );
        }

        let id = step_id();
        let args = json!({ "looking_for": focus });
        self.shown.show.started(&Started {
            id: id.clone(),
            tool: MacTool::Screenshot,
            args: args.clone(),
            description: "look at the screen".to_owned(),
        });
        let taking = Instant::now();
        let reply = self
            .hands
            .ask(&Request::Screenshot {
                max_side: ROUTINE_SIDE,
            })
            .await;
        let ran = match reply {
            Ok(Reply::Screenshot(shot)) => {
                log::info!(
                    "planner see: {}x{} picture, {} bytes in {} ms",
                    shot.width,
                    shot.height,
                    shot.jpeg.len(),
                    taking.elapsed().as_millis()
                );
                self.picture = Some(ContentPart::Image {
                    media_type: "image/jpeg".to_owned(),
                    data: STANDARD.encode(&shot.jpeg),
                });
                Ran::Saw(format!(
                    "A picture of the screen, {} by {} pixels, is attached. Click by number or \
                     name from the list.",
                    shot.width, shot.height
                ))
            }
            Ok(reply) => Ran::Failed(failure(reply)),
            Err(MacError::Stopped) => Ran::End(End::MacStopped),
            Err(MacError::Lost(reason)) => Ran::Failed(reason),
        };
        let (output, success) = match &ran {
            Ran::Saw(text) => (text.clone(), true),
            Ran::Failed(text) => (text.clone(), false),
            _ => ("The user pressed Stop on their Mac.".to_owned(), false),
        };
        self.record(id, MacTool::Screenshot, args, output, success);
        ran
    }

    /// Why the turn is not done though the model wrote done, when the live
    /// model judges so from the screen. Only asked again once more steps
    /// changed something since it was last asked, and never for a turn
    /// that only answered.
    async fn not_done(&mut self) -> Option<String> {
        let decider = self.decider.as_ref()?;

        if self.actions == self.checked {
            return None;
        }

        self.checked = self.actions;
        let newest = self.hands.screens().and_then(Screens::newest);
        let screen = match &newest {
            Some(seen) => listed(&seen.update.tree),
            None => self
                .latest
                .as_ref()
                .or(self.tree.as_ref())
                .map_or_else(String::new, listed),
        };
        let mut state = format!("The user asked: {}\nWhat Thingy did:\n", self.goal);

        for step in &self.steps {
            let _ = writeln!(
                state,
                "- {}: {}",
                Into::<&'static str>::into(step.tool),
                first_line(&step.output)
            );
        }

        let _ = write!(state, "The screen now:\n{screen}");

        if let Some(words) = &self.done {
            let _ = write!(state, "\nThingy is about to tell the user: {words}");
        }

        let started = Instant::now();
        let judged = decider
            .judge(
                &state,
                &[(
                    "done",
                    "Is what the user asked for done, as the steps and the screen now show?",
                )],
                newest.as_ref().and_then(|seen| seen.frame.as_deref()),
            )
            .await;
        log::info!(
            "planner done check: {} in {} ms",
            match &judged {
                Ok(judged) => format!("{:.2}", judged.chance("done")),
                Err(error) => format!("failed, {error}"),
            },
            started.elapsed().as_millis()
        );
        let judged = judged.ok()?;
        (judged.chance("done") < 0.5).then(|| {
            Some(judged.why)
                .filter(|why| !why.is_empty())
                .unwrap_or_else(|| "it does not look done".to_owned())
        })
    }

    /// Why `raw`, an acting line, no longer fits the screen, when the Mac
    /// pushed one that shows another app or window than the model saw and
    /// the live model judges the line written for what was there before.
    async fn stale(&mut self, raw: &str) -> Option<String> {
        let decider = self.decider.as_ref()?;
        let newest = self.hands.screens()?.newest()?;
        let known = self.latest.as_ref().or(self.tree.as_ref())?;

        if newest.version <= self.pushed
            || (newest.update.tree.app == known.app && newest.update.tree.window == known.window)
        {
            return None;
        }

        let state = format!(
            "The user asked: {}\nThingy wrote this line for the screen it saw then:\n{raw}\n\
             The screen then: {}\nThe screen now:\n{}",
            self.goal,
            place_of(known),
            listed(&newest.update.tree)
        );
        let started = Instant::now();
        let judged = decider
            .judge(
                &state,
                &[(
                    "stale",
                    "Has the screen moved on so that running the line now would act on \
                     something other than what it was written for?",
                )],
                newest.frame.as_deref(),
            )
            .await;
        log::info!(
            "planner stale check: {} in {} ms",
            match &judged {
                Ok(judged) => format!("{:.2}", judged.chance("stale")),
                Err(error) => format!("failed, {error}"),
            },
            started.elapsed().as_millis()
        );
        let judged = judged.ok()?;

        if judged.chance("stale") < 0.5 {
            return None;
        }

        // The model sees the screen it moved on to.
        self.pushed = newest.version;
        self.latest = Some(newest.update.tree);
        Some(
            Some(judged.why)
                .filter(|why| !why.is_empty())
                .unwrap_or_else(|| "another app or window is in front".to_owned()),
        )
    }

    /// The newest picture the Mac pushed, when the model reads pictures.
    fn pushed_frame(&self) -> Option<Arc<Frame>> {
        if !self.sees_images {
            return None;
        }

        self.hands.screens()?.newest()?.frame
    }

    /// A message for the model with the newest picture of the screen, when
    /// it reads pictures and there is one: the one the Mac pushed last, else
    /// the one `see` took.
    fn with_screen(&mut self, text: String) -> Message {
        let taken = self.picture.take();

        if let Some(frame) = self.pushed_frame() {
            let text = format!("{text}\n\n{}", caption(&frame));
            let picture = ContentPart::Image {
                media_type: "image/jpeg".to_owned(),
                data: STANDARD.encode(&frame.jpeg),
            };
            return Message::user_with_parts(text, vec![picture]);
        }

        match taken {
            Some(picture) => Message::user_with_parts(text, vec![picture]),
            None => Message::user(text),
        }
    }

    /// Why `press` may not run now: see `guard`.
    fn refusal(&self, press: &KeyPress) -> Option<String> {
        let (closed, closed_before) = match self.tabs {
            Tabs::Checked {
                closed,
                closed_before,
            } => (closed, closed_before),
            Tabs::Unchecked => {
                let closes = press.closes_more()?;
                return Some(format!(
                    "refused: {press} {closes}; close one tab with press cmd+w"
                ));
            }
        };
        let closing = Closing {
            words: self.goal,
            front: self.latest.as_ref().or(self.tree.as_ref()),
            closed,
            closed_before,
        };
        guard::refusal(press, &closing)
    }

    /// Whether the Mac keeps element tables, so actions name elements by
    /// `Target::Ref` and can wait for the screen with `Act`.
    fn tables(&self) -> bool {
        self.tree.as_ref().is_some_and(|tree| tree.table.is_some())
    }

    /// Element `index` of the list the model saw: by its table when the Mac
    /// keeps them, so the Mac refuses it once it went stale.
    fn target(&self, index: u32) -> Target {
        match self.tree.as_ref().and_then(|tree| tree.table) {
            Some(table) => Target::Ref { table, index },
            None => Target::Element { index },
        }
    }

    /// The screen the last action left, as the list the model sees next,
    /// when it has not seen it: a newer one the Mac pushed since, when it
    /// pushes.
    fn seen_screen(&mut self) -> Option<String> {
        match self.latest.take() {
            Some(mut screen) => {
                if let Some(seen) = self.hands.screens().and_then(Screens::newest)
                    && seen.version > self.pushed
                {
                    self.pushed = seen.version;
                    screen = seen.update.tree;
                }

                self.tree = Some(screen);
            }
            None if self.unseen => {}
            None => return None,
        }

        self.unseen = false;
        Some(self.tree_text())
    }

    /// Clicks what `name` describes when no listed element holds it: a
    /// vision model finds it on a screenshot, and the click lands on that
    /// point. `missing` is why the list did not do.
    async fn grounded_click(
        &mut self,
        name: &str,
        button: MouseButton,
        count: u8,
        missing: String,
    ) -> Ran {
        let Some(describer) = self.describer else {
            return Ran::Failed(missing);
        };
        let looking = Instant::now();
        let shot = match self
            .hands
            .ask(&Request::Screenshot {
                max_side: DETAIL_SIDE,
            })
            .await
        {
            Ok(Reply::Screenshot(shot)) => shot,
            Ok(reply) => return Ran::Failed(format!("{missing}, and {}", failure(reply))),
            Err(MacError::Stopped) => return Ran::End(End::MacStopped),
            Err(MacError::Lost(reason)) => return Ran::Failed(reason),
        };
        let found = describer
            .locate(&shot.jpeg, (shot.width, shot.height), name)
            .await;
        log::info!(
            "planner grounding: {} in {} ms",
            if matches!(found, Ok(Some(_))) {
                "found"
            } else {
                "not found"
            },
            looking.elapsed().as_millis()
        );
        let Ok(Some((x, y))) = found else {
            return Ran::Failed(format!("{missing}, nor is it on the screen"));
        };
        let args = json!({
            "x": x,
            "y": y,
            "button": if button == MouseButton::Right { "right" } else { "left" },
            "double": count == 2,
        });
        let request = Request::Click {
            target: Target::Point { x, y },
            button,
            count,
        };
        let description = format!("{} \"{name}\"", click_word(button, count));
        self.act(
            MacTool::Click,
            args,
            description,
            request,
            Some(SETTLE_CLICK_MS),
        )
        .await
    }

    /// Why a screenshot may not run yet: one is never a first or routine
    /// step. It waits until something was done and the list still lacks
    /// the target, unless the list holds nothing at all.
    fn screenshot_refused(&self) -> Option<String> {
        let listed = self.tree.as_ref().is_some_and(|tree| tree.elements > 0);

        (listed && !self.acted).then(|| {
            "not run: act first on the list (open the app or address, click, press a \
             shortcut, or find a name), or write page for a web page in Chrome; take a \
             screenshot only when the list has no usable target"
                .to_owned()
        })
    }

    /// Reads the page in Chrome's front tab as a step.
    async fn read_page(&mut self) -> Ran {
        let id = step_id();
        let args = json!({});
        self.shown.show.started(&Started {
            id: id.clone(),
            tool: MacTool::ChromeRead,
            args: args.clone(),
            description: "read the page".to_owned(),
        });
        let started = Instant::now();
        let reply = self
            .hands
            .ask(&Request::BrowserRead {
                tab: None,
                max_chars: PAGE_CHARS,
            })
            .await;
        log::info!(
            "planner step: chrome_read in {} ms",
            started.elapsed().as_millis()
        );
        let ran = match reply {
            Ok(Reply::Page(page)) => {
                let mut text = format!(
                    "Page in Chrome: \"{}\" {}\n{}",
                    page.title,
                    page.url,
                    page.text.trim_end()
                );

                if page.truncated {
                    text.push_str("\n(The rest of the page was left out.)");
                }

                self.page = Some(page);
                Ran::Saw(text)
            }
            Ok(reply) => Ran::Failed(failure(reply)),
            Err(MacError::Stopped) => Ran::End(End::MacStopped),
            // Apps released before Chrome's pages drop the request.
            Err(MacError::Lost(reason)) => Ran::Failed(format!(
                "Chrome's page could not be read ({reason}); use look instead"
            )),
        };
        let (output, success) = match &ran {
            Ran::Saw(text) => (text.clone(), true),
            Ran::Failed(text) => (text.clone(), false),
            _ => ("The user pressed Stop on their Mac.".to_owned(), false),
        };
        self.record(id, MacTool::ChromeRead, args, output, success);
        ran
    }

    /// Runs a shell command on the Mac, without asking (`tools::shell`), and
    /// gives the model how it ended.
    async fn run_command(&mut self, command: String) -> Ran {
        if !self.hands.runs_commands() {
            return Ran::Failed(NO_COMMANDS.to_owned());
        }

        let request = Request::RunCommand {
            command,
            cwd: None,
            timeout_secs: COMMAND_SECS,
        };
        self.mark_acted();

        match self.hands.ask(&request).await {
            Ok(Reply::Ran(run)) => Ran::Saw(crate::tools::shell::report(&run)),
            Ok(reply) => Ran::Failed(failure(reply)),
            Err(MacError::Stopped) => Ran::End(End::MacStopped),
            // Apps released before commands drop the request.
            Err(MacError::Lost(reason)) => Ran::Failed(format!(
                "the command did not run ({reason}); Thingy on the Mac may need an update. \
                 Never type it into Terminal instead"
            )),
        }
    }

    /// Runs a shell command on Thingy's own server, without asking
    /// (`tools::server_shell`), and gives the model how it ended.
    async fn server_command(&mut self, command: String) -> Ran {
        use crate::tools::server_shell::{self, Stopped};

        if !server_shell::available() {
            return Ran::Failed("this server cannot run commands".to_owned());
        }

        match server_shell::run(&command, None, COMMAND_SECS, &[], &self.cancel).await {
            Ok(run) => Ran::Saw(crate::tools::shell::report(&run)),
            Err(Stopped::Cancelled) => Ran::Failed("the command was stopped".to_owned()),
            Err(Stopped::Failed(reason)) => Ran::Failed(reason),
        }
    }

    /// The page element a spot names in the last page read.
    fn resolve_on_page(&self, at: &Spot) -> Result<ElementRef, String> {
        let Some(page) = &self.page else {
            return Err("no page has been read; write page".to_owned());
        };

        match at {
            Spot::Element(index) => Ok(ElementRef(*index)),
            Spot::Named(name) => page_named(&page.text, name)
                .map(ElementRef)
                .ok_or_else(|| format!("no element named \"{name}\" is on the page")),
        }
    }

    /// A page element as the user reads it: its name, else its number.
    fn page_name_of(&self, element: ElementRef) -> String {
        self.page
            .as_ref()
            .and_then(|page| {
                page.text
                    .lines()
                    .flat_map(page_elements)
                    .find(|(number, _, _)| *number == element.0)
            })
            .filter(|(_, _, name)| !name.is_empty())
            .map_or_else(
                || format!("element {element}"),
                |(_, _, name)| format!("\"{name}\""),
            )
    }

    /// Reads the frontmost app's elements, which later numbers name.
    async fn read_tree(&mut self) -> Result<(), MacError> {
        self.ask_tree().await?.map_err(MacError::Lost)
    }

    /// Reads the elements: the outer error is the link to the Mac failing,
    /// the inner one the Mac answering without them.
    async fn ask_tree(&mut self) -> Result<Result<(), String>, MacError> {
        let reply = self
            .hands
            .ask(&Request::Tree {
                max_elements: MAX_ELEMENTS,
            })
            .await?;

        Ok(match reply {
            Reply::Tree(tree) => {
                self.tree = Some(tree);
                self.latest = None;
                self.unseen = false;
                Ok(())
            }
            reply => Err(failure(reply)),
        })
    }

    /// The elements again, or why they could not be read.
    async fn fresh_tree(&mut self) -> String {
        match self.read_tree().await {
            Ok(()) => self.tree_text(),
            Err(MacError::Stopped) => "The user pressed Stop on their Mac.".to_owned(),
            Err(MacError::Lost(reason)) => format!("The screen could not be read: {reason}"),
        }
    }

    /// The elements as the model reads them: the part that matters for
    /// the request when the list is long.
    fn tree_text(&self) -> String {
        self.tree_text_cut(true)
    }

    /// Every element, for `look more`.
    fn tree_text_all(&self) -> String {
        self.tree_text_cut(false)
    }

    fn tree_text_cut(&self, cut: bool) -> String {
        match &self.tree {
            Some(tree) => screen_text(tree, self.goal, cut),
            None => "The screen has not been read.".to_owned(),
        }
    }

    /// The listed elements whose names hold `words`, each with the few
    /// listed after it, which in a feed are its post's own controls. With
    /// none, the names closest to them: spoken names come through speech to
    /// text, so "Marla" may be "Marlowe" on the screen.
    fn found(&self, words: &str) -> String {
        let Some(tree) = &self.tree else {
            return "The screen has not been read.".to_owned();
        };
        let words = words.to_lowercase();
        let lines: Vec<&str> = tree
            .text
            .lines()
            .filter(|line| element(line).is_some())
            .collect();
        let holding: Vec<usize> = (0..lines.len())
            .filter(|&at| lines[at].to_lowercase().contains(&words))
            .collect();

        if !holding.is_empty() {
            return format!(
                "In {}:\n{}",
                tree.app,
                with_following(&lines, &holding).join("\n")
            );
        }

        let close: Vec<usize> = (0..lines.len())
            .filter(|&at| element(lines[at]).is_some_and(|(_, _, name)| sounds_like(&name, &words)))
            .collect();

        if !close.is_empty() {
            return format!(
                "No element in {} holds \"{words}\". These names are close to it, as speech \
                 may have misheard them:\n{}",
                tree.app,
                with_following(&lines, &close).join("\n")
            );
        }

        format!(
            "No element in {} holds \"{words}\". {}",
            tree.app,
            self.tree_text()
        )
    }

    /// The element number a spot names in the last list.
    fn resolve(&self, at: &Spot) -> Result<u32, String> {
        let Some(tree) = &self.tree else {
            return Err("the screen has not been read; write look".to_owned());
        };

        match at {
            Spot::Element(_) if self.unseen => Err(
                "the screen changed after open, so its numbers are not known yet; click by \
                 quoted name or write look"
                    .to_owned(),
            ),
            Spot::Element(index) if *index >= 1 && *index <= tree.elements => Ok(*index),
            Spot::Element(index) => Err(format!("there is no element #{index} in the list")),
            Spot::Named(name) => named(&tree.text, name)
                .or_else(|| fuzzy(&tree.text, name))
                .ok_or_else(|| format!("no element named \"{name}\" is in the list")),
        }
    }

    /// What `line` risks, as the safety rules say: a step that touches the
    /// user's secrets is refused; one that deletes or pays goes to the full
    /// assistant, which asks the user first on the approval card.
    fn safety(&self, line: &Line) -> Option<Ran> {
        let app = self.tree.as_ref().map(|tree| tree.app.as_str());
        // Judged on the element the click picks, as it picks it; one that
        // matches nothing fails on its own, touching nothing.
        let named = |at: &Spot, page: bool| match (at, page) {
            (Spot::Named(name), true) => self
                .page
                .as_ref()
                .and_then(|page| page_named(&page.text, name))
                .map(|index| self.page_name_of(ElementRef(index)))
                .unwrap_or_default(),
            (Spot::Element(index), true) => self.page_name_of(ElementRef(*index)),
            (at, false) => self
                .resolve(at)
                .map(|index| self.name_of(index))
                .unwrap_or_default(),
        };
        let risk = match line {
            Line::Run(command) => safety::command(command),
            Line::Type { text, .. } | Line::PageType { text, .. } => safety::typing(text, app),
            Line::Press(press) => safety::key(press, app),
            Line::Click { at, .. } => safety::click(&named(at, false)),
            Line::PageClick(at) => safety::click(&named(at, true)),
            _ => None,
        }?;

        Some(match risk {
            Risk::Blocked(why) => {
                log::info!("planner refused a line: {why}");
                Ran::Failed(format!(
                    "not done: {why}. Thingy never does this; tell the user, and do not try \
                     another way"
                ))
            }
            Risk::Confirm(why) => {
                log::info!("planner hands on a line that needs the user's OK: {why}");
                Ran::End(End::Task(format!(
                    "{} (the next step, {why}, needs the user's OK first)",
                    self.goal
                )))
            }
        })
    }

    /// An element as the user reads it: its name, else its number.
    fn name_of(&self, index: u32) -> String {
        self.tree
            .as_ref()
            .and_then(|tree| {
                tree.text
                    .lines()
                    .filter_map(element)
                    .find(|(number, _, _)| *number == index)
            })
            .filter(|(_, _, name)| !name.is_empty())
            .map_or_else(
                || format!("element {index}"),
                |(_, _, name)| format!("\"{name}\""),
            )
    }
}

/// Runs a live engine's tool calls as planner lines, on one Mac session.
pub(crate) struct Driver<'a> {
    state: State<'a>,
}

impl<'a> Driver<'a> {
    pub(crate) fn new(
        hands: &'a dyn Hands,
        describer: Option<&'a Describer>,
        shown: &'a Shown<'a>,
        goal: &'a str,
    ) -> Self {
        Self {
            state: State {
                hands,
                // A live engine's calls run whole; the engine stops itself.
                cancel: CancellationToken::new(),
                describer,
                // A live engine's results go back as text.
                sees_images: false,
                picture: None,
                shown,
                goal,
                tree: None,
                latest: None,
                page: None,
                acted: false,
                actions: 0,
                checked: 0,
                // A live engine's model judges its own turn.
                decider: None,
                done: None,
                unseen: false,
                pushed: 0,
                steps: Vec::new(),
                routed: None,
                tabs: Tabs::Unchecked,
                steered: Vec::new(),
            },
        }
    }

    /// Runs command lines in order, stopping at one that fails or that
    /// changes what the screen shows. Returns what happened, for the model,
    /// and how the session ended when the Mac stopped it.
    pub(crate) async fn lines(&mut self, text: &str) -> (String, Option<End>) {
        let mut out = String::new();
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();

        for (at, raw) in lines.iter().enumerate() {
            let rest = lines.len() - at - 1;
            let skipped = if rest > 0 {
                format!(" The {rest} lines after it did not run.")
            } else {
                String::new()
            };
            let line = match raw.parse::<Line>() {
                Ok(line) => line,
                Err(reason) => {
                    let _ = writeln!(out, "- {raw}: not run, {reason}.{skipped}");
                    break;
                }
            };
            let ends_pass = line.ends_pass();

            match self.state.run(line).await {
                Ran::Worked(detail) | Ran::Unchanged(detail) => {
                    let _ = writeln!(out, "- {raw}: {detail}");
                }
                Ran::Failed(reason) => {
                    let _ = writeln!(out, "- {raw}: failed, {reason}.{skipped}");
                    let _ = writeln!(out, "{}", self.state.fresh_tree().await);
                    break;
                }
                Ran::Saw(screen) => {
                    let _ = writeln!(out, "- {raw}:\n{screen}");
                }
                Ran::End(End::Task(_)) => {
                    let _ = writeln!(out, "- {raw}: not run; call the task tool for that.");
                }
                Ran::End(End::Done | End::Cancelled) | Ran::Quiet => {}
                Ran::End(end) => return (out, Some(end)),
            }

            if ends_pass && rest > 0 {
                let _ = writeln!(
                    out,
                    "The {rest} lines after it did not run: the screen changed."
                );
                break;
            }
        }

        let done = self.state.done.take();
        self.state.shown.finish(done.as_deref());

        if let Some(screen) = self.state.seen_screen() {
            let _ = writeln!(out, "The screen now:\n{screen}");
        }

        if out.is_empty() {
            out.push_str("Done.");
        }

        (out, None)
    }

    /// The frontmost app's elements.
    pub(crate) async fn look(&mut self) -> (String, Option<End>) {
        self.screen(Line::Look).await
    }

    /// The listed elements whose names hold `words`.
    pub(crate) async fn find(&mut self, words: String) -> (String, Option<End>) {
        self.screen(Line::Find(words)).await
    }

    async fn screen(&mut self, line: Line) -> (String, Option<End>) {
        match self.state.run(line).await {
            Ran::Saw(screen) => (screen, None),
            Ran::Failed(reason) => (format!("The screen could not be read: {reason}"), None),
            Ran::End(End::Failed(reason)) => (
                format!("Could not use the user's Mac: {reason}"),
                Some(End::Failed(reason)),
            ),
            Ran::End(end) => ("The user pressed Stop on their Mac.".to_owned(), Some(end)),
            Ran::Worked(detail) | Ran::Unchanged(detail) => (detail, None),
            Ran::Quiet => (String::new(), None),
        }
    }
}

/// Lines `at` of `lines`, the first `MAX_FOUND`, each with up to
/// `FOLLOWING` lines after it, in list order.
/// `tree` as the model reads it: its app, window and elements, only those
/// that fit `goal` when `cut`.
pub(super) fn screen_text(tree: &Tree, goal: &str, cut: bool) -> String {
    let mut text = format!("Frontmost app: {}", tree.app);

    if let Some(window) = tree.window.as_deref().filter(|w| !w.is_empty()) {
        let _ = write!(text, ", window \"{window}\"");
    }

    let elements = cut
        .then(|| table::relevant(&tree.text, goal))
        .flatten()
        .unwrap_or_else(|| tree.text.trim_end().to_owned());
    let _ = write!(text, "\nElements:\n{elements}");

    if tree.truncated {
        let _ = write!(text, "\n(More elements were left out; use find.)");
    }

    text
}

fn with_following<'a>(lines: &[&'a str], at: &[usize]) -> Vec<&'a str> {
    let kept: std::collections::BTreeSet<usize> = at
        .iter()
        .take(MAX_FOUND)
        .flat_map(|&at| at..lines.len().min(at + 1 + FOLLOWING))
        .collect();
    kept.into_iter().map(|at| lines[at].trim()).collect()
}

/// Whether a word of `name` sounds like each word of `heard`, allowing
/// for speech to text: "marla" and "Marlowe".
fn sounds_like(name: &str, heard: &str) -> bool {
    let split = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.chars().count() >= 3)
            .map(str::to_owned)
            .collect()
    };
    let have = split(name);
    let heard = split(heard);

    !heard.is_empty()
        && heard.iter().all(|word| {
            have.iter()
                .any(|seen| strsim::jaro_winkler(word, seen) >= SOUNDS_LIKE)
        })
}

/// A list line's number, role and name: `  [12] text field "Search"`.
/// The role may be several words; the name is the first quoted string.
pub(crate) fn element(line: &str) -> Option<(u32, String, String)> {
    let line = line.trim_start().strip_prefix('[')?;
    let (number, rest) = line.split_once(']')?;
    let number = number.parse().ok()?;
    let rest = rest.trim_start();
    let (role, quoted) = match rest.find('"') {
        Some(start) => (&rest[..start], Some(&rest[start + 1..])),
        None => (rest, None),
    };
    let name = quoted
        .and_then(|rest| {
            let mut name = String::new();
            let mut chars = rest.chars();

            while let Some(c) = chars.next() {
                match c {
                    '\\' => name.extend(chars.next()),
                    '"' => return Some(name),
                    c => name.push(c),
                }
            }

            None
        })
        .unwrap_or_default();
    Some((number, role.trim().to_owned(), name))
}

/// The number of the element named `name` in list `text`: the same name
/// first, then one that starts with it, then one that holds it, the
/// shortest name winning each.
pub(crate) fn named(text: &str, name: &str) -> Option<u32> {
    best_named(text.lines().filter_map(element), name)
}

/// The elements a page writes in place within a line of its text, such as
/// `Sign in [3] link "Help" [4] button "Save"`.
fn page_elements(line: &str) -> Vec<(u32, String, String)> {
    let starts: Vec<usize> = line
        .match_indices('[')
        .map(|(at, _)| at)
        .filter(|at| {
            let rest = &line[at + 1..];
            let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
            digits > 0 && rest[digits..].starts_with(']')
        })
        .collect();

    starts
        .iter()
        .enumerate()
        .filter_map(|(i, start)| {
            let end = starts.get(i + 1).copied().unwrap_or(line.len());
            element(&line[*start..end])
        })
        .collect()
}

/// The number of the element named `name` on a page, as `named` picks it.
fn page_named(text: &str, name: &str) -> Option<u32> {
    best_named(text.lines().flat_map(page_elements), name)
}

fn best_named(elements: impl Iterator<Item = (u32, String, String)>, name: &str) -> Option<u32> {
    let wanted = name.trim().to_lowercase();
    let elements: Vec<(u32, String)> = elements
        .map(|(number, _, name)| (number, name.to_lowercase()))
        .filter(|(_, name)| !name.is_empty())
        .collect();
    let best = |matches: &dyn Fn(&str) -> bool| {
        elements
            .iter()
            .filter(|(_, name)| matches(name))
            .min_by_key(|(_, name)| name.len())
            .map(|(number, _)| *number)
    };

    best(&|name| name == wanted)
        .or_else(|| best(&|name| name.starts_with(&wanted)))
        .or_else(|| best(&|name| name.contains(&wanted)))
}

/// Words that say what kind of element is meant, not its name.
const ROLE_WORDS: &[&str] = &[
    "button", "link", "field", "box", "menu", "item", "tab", "icon", "checkbox", "text", "image",
    "row", "cell",
];
/// Words a description carries that name nothing.
const FILLER: &[&str] = &[
    "the", "a", "an", "on", "in", "of", "to", "for", "with", "and",
];

/// The element a loose description such as `the blue send button` picks:
/// the share of its words that start a word of the element's name, role
/// words counting toward a matching role. At least half must match.
pub(crate) fn fuzzy(text: &str, wanted: &str) -> Option<u32> {
    let words: Vec<String> = wanted
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty() && !FILLER.contains(word))
        .map(str::to_owned)
        .collect();
    let (roles, names): (Vec<&String>, Vec<&String>) = words
        .iter()
        .partition(|word| ROLE_WORDS.contains(&word.as_str()));

    if names.is_empty() {
        return None;
    }

    let mut best: Option<(f64, usize, u32)> = None;

    for (number, role, name) in text.lines().filter_map(element) {
        let name = name.to_lowercase();
        let name_words: Vec<&str> = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();

        if name_words.is_empty() {
            continue;
        }

        let hits = names
            .iter()
            .filter(|word| {
                name_words
                    .iter()
                    .any(|have| have.starts_with(word.as_str()))
            })
            .count();
        let mut score = hits as f64 / names.len() as f64;
        let role = role.to_lowercase();

        if roles.iter().any(|word| role.contains(word.as_str())) {
            score += 0.3;
        }

        let better = match best {
            None => true,
            Some((top, length, _)) => score > top || (score == top && name.len() < length),
        };

        if score >= 0.5 && hits > 0 && better {
            best = Some((score, name.len(), number));
        }
    }

    best.map(|(_, _, number)| number)
}

/// A shortcut's line as the model would have written it.
fn line_text(line: &Line) -> String {
    match line {
        Line::Open(target) => format!("open \"{target}\""),
        Line::Press(press) => format!("press {press}"),
        Line::Scroll { dy, .. } if *dy > 0 => format!("scroll down {dy}"),
        Line::Scroll { dy, .. } => format!("scroll up {}", -dy),
        other => format!("{other:?}"),
    }
}

/// Whether `line` changes something on the Mac.
fn acts(line: &Line) -> bool {
    matches!(
        line,
        Line::Click { .. }
            | Line::Type { .. }
            | Line::Press(_)
            | Line::Scroll { .. }
            | Line::Open(_)
            | Line::PageClick(_)
            | Line::PageType { .. }
            | Line::Run(_)
    )
}

/// The app and window `tree` shows.
fn place_of(tree: &Tree) -> String {
    match tree.window.as_deref().filter(|window| !window.is_empty()) {
        Some(window) => format!("{}, window \"{window}\"", tree.app),
        None => tree.app.clone(),
    }
}

/// `tree` as a judgment reads it: where, then its elements.
fn listed(tree: &Tree) -> String {
    format!("{}\n{}", place_of(tree), tree.text.trim_end())
}

/// What the model is told of a picture of the screen: how its pixels map
/// to the screen points the element list's `@x,y` centres are in.
fn caption(frame: &Frame) -> String {
    let display = frame.display;
    let scale = if display.width > 0.0 {
        f64::from(frame.width) / display.width
    } else {
        1.0
    };
    let axis = |name: &str, from: f64| {
        if from == 0.0 {
            format!("{name} * {scale:.2}")
        } else {
            format!("({name} - {from:.0}) * {scale:.2}")
        }
    };
    format!(
        "The attached picture shows the screen as it is now: {} by {} pixels of a display of \
         {:.0} by {:.0} points. An element @x,y is at pixel {}, {}.",
        frame.width,
        frame.height,
        display.width,
        display.height,
        axis("x", display.x),
        axis("y", display.y)
    )
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

fn click_word(button: MouseButton, count: u8) -> &'static str {
    match (button, count) {
        (MouseButton::Right, _) => "right-click",
        (_, 2) => "double-click",
        _ => "click",
    }
}

/// Why a reply was not what the request wanted.
fn failure(reply: Reply) -> String {
    match reply {
        Reply::Failed {
            reason,
            missing: Some(missing),
        } => {
            let name: &'static str = missing.into();
            format!("{reason} (Thingy needs the {name} permission on the Mac)")
        }
        Reply::Failed { reason, .. } => reason,
        _ => "the Mac answered with something unexpected".to_owned(),
    }
}

/// `line` with its dashes made commas, as the user reads it.
fn plain_dashes(line: &str) -> String {
    line.replace(" \u{2014} ", ", ")
        .replace(" \u{2013} ", ", ")
        .replace('\u{2014}', ", ")
}

fn step_id() -> String {
    format!("live_{}", Uuid::new_v4().simple())
}

#[cfg(test)]
#[path = "../../tests/agent_planner_run.rs"]
mod tests;
