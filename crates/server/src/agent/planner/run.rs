//! One planner turn: the model writes command lines, each runs on the Mac
//! once whole while the model keeps writing, and the results go back to it
//! only when it asked to see the screen or a line failed.

use super::lines::{Line, LineReader, MAX_WAIT, Piece, Spot};
use crate::{
    agent::images::Describer,
    app::desktop::{MacError, MacSession},
    protocol::desktop::{MouseButton, Reply, Request, Target, Tree},
    tools::mac::MacTool,
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::{
        CompletionRequest, LlmProvider, Message, Model, ProviderPreferences, ReasoningLevel,
        SamplingParams, StreamEvent,
    },
};
use futures::StreamExt;
use serde_json::{Value, json};
use std::{fmt::Write, sync::Mutex, time::Duration};
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

/// The planner's instructions.
const PROMPT: &str = include_str!("../../../prompts/live-planner.md");
/// Replies the model writes before the turn gives up.
const MAX_PASSES: usize = 8;
/// The longest one reply may be.
const MAX_REPLY_TOKENS: u32 = 600;
/// How long the model may go without writing anything.
const MODEL_IDLE: Duration = Duration::from_secs(30);
/// Elements listed for the model.
const MAX_ELEMENTS: u32 = 150;
/// How long reading the screen may take before the turn starts without it.
const TREE_WAIT: Duration = Duration::from_secs(3);
/// How long an app or page gets to open before its elements are read.
const OPEN_SETTLE: Duration = Duration::from_millis(800);
/// The longer side of a screenshot, in pixels.
const SCREENSHOT_SIDE: u32 = 1280;
/// Most matches `find` lists.
const MAX_FOUND: usize = 12;

/// What runs the planner's requests on the Mac.
#[async_trait]
pub(crate) trait Hands: Send + Sync {
    async fn ask(&self, request: &Request) -> Result<Reply, MacError>;
}

#[async_trait]
impl Hands for MacSession {
    async fn ask(&self, request: &Request) -> Result<Reply, MacError> {
        MacSession::ask(self, request).await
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
    /// The model or the Mac failed; the reason is for the logs.
    Failed(String),
}

/// What a planner turn did.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub end: End,
    /// Everything shown to the user.
    pub said: String,
    pub steps: Vec<Step>,
}

/// The model a planner turn runs on.
pub(crate) struct Brain<'a> {
    pub provider: &'a dyn LlmProvider,
    pub model: Model,
    pub reasoning: ReasoningLevel,
    pub user: String,
    pub routing: Option<ProviderPreferences>,
}

/// One planner turn's request and context.
pub(crate) struct Ask<'a> {
    pub message: &'a str,
    /// The last few lines of the chat, oldest first, for "again" and "that".
    pub earlier: &'a [String],
    /// The user's languages line, when known.
    pub languages: Option<&'a str>,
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
        describer,
        shown: &shown,
        goal: ask.message,
        tree: None,
        steps: Vec::new(),
    };
    let first = cancel
        .run_until_cancelled(timeout(TREE_WAIT, state.read_tree()))
        .await;
    let screen = match first {
        None => return state.outcome(End::Cancelled),
        Some(Ok(Ok(()))) => state.tree_text(),
        Some(Ok(Err(MacError::Stopped))) => return state.outcome(End::MacStopped),
        Some(Ok(Err(MacError::Lost(reason)))) => format!("The screen could not be read: {reason}"),
        Some(Err(_)) => "The screen took too long to read; write look to try again.".to_owned(),
    };
    let mut messages = vec![
        Message::system(PROMPT),
        Message::user(first_message(ask, &screen)),
    ];

    for _ in 0..MAX_PASSES {
        let Some(pass) = cancel
            .run_until_cancelled(state.pass(brain, &messages))
            .await
        else {
            return state.outcome(End::Cancelled);
        };

        if let Some(end) = pass.end {
            return state.outcome(end);
        }

        // Only words and no step: the model answered.
        if pass.feedback.is_empty() && pass.ran == 0 {
            return state.outcome(End::Done);
        }

        messages.push(Message::assistant(pass.written));
        messages.push(Message::user(if pass.feedback.is_empty() {
            "Results: all ran. Carry on, or write done.".to_owned()
        } else {
            pass.feedback
        }));
    }

    state.outcome(End::Failed("too many replies".to_owned()))
}

fn first_message(ask: &Ask<'_>, screen: &str) -> String {
    let mut text = String::new();

    if let Some(languages) = ask.languages {
        let _ = writeln!(text, "{languages}");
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
}

impl<'a> Shown<'a> {
    pub(crate) fn new(show: &'a dyn Show) -> Self {
        Self {
            show,
            said: Mutex::new(String::new()),
        }
    }
}

impl Shown<'_> {
    fn words(&self, words: &str) {
        self.said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_str(words);
        self.show.said(words);
    }

    /// A line of its own, after the words before it.
    fn line(&self, line: &str) {
        let line = line.trim();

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
    describer: Option<&'a Describer>,
    shown: &'a Shown<'a>,
    goal: &'a str,
    /// The element list the model saw last.
    tree: Option<Tree>,
    steps: Vec<Step>,
}

/// What a line did, for the results.
enum Ran {
    /// A step that worked, with what it did.
    Worked(String),
    /// It failed: the rest of the reply is skipped.
    Failed(String),
    /// It read the screen, which goes back to the model.
    Saw(String),
    End(End),
    /// Nothing to report.
    Quiet,
}

impl<'a> State<'a> {
    fn outcome(self, end: End) -> Outcome {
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
        }
    }

    /// Streams one reply, running each line as it completes.
    async fn pass(&mut self, brain: &Brain<'_>, messages: &[Message]) -> Pass {
        let request = CompletionRequest {
            model: brain.model.clone(),
            messages: messages.to_vec(),
            tools: Vec::new(),
            max_tokens: Some(MAX_REPLY_TOKENS),
            reasoning: brain.reasoning,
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
        let reading = async {
            let mut stream = brain.provider.complete(request);
            let mut reader = LineReader::default();
            let mut failure = None;
            let handle = |pieces: Vec<Piece>| {
                for piece in pieces {
                    match piece {
                        Piece::Said(words) => shown.words(&words),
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
                    event = timeout(MODEL_IDLE, stream.next()) => event,
                };

                match event {
                    Ok(Some(Ok(StreamEvent::ContentDelta(delta)))) => {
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

            while let Some((raw, line)) = queue.recv().await {
                let line = match line {
                    Ok(line) => line,
                    Err(reason) => {
                        let _ = writeln!(feedback, "- {raw}: not run, {reason}");
                        cut.cancel();
                        break;
                    }
                };
                let ends_pass = line.ends_pass();

                match self.run(line).await {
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
            (ran, feedback, end)
        };
        let ((written, failure), (ran, feedback, end)) = tokio::join!(reading, running);
        let end = end.or_else(|| failure.map(End::Failed));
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

    /// Runs one line.
    async fn run(&mut self, line: Line) -> Ran {
        match line {
            Line::Say(words) => {
                self.shown.line(&words);
                Ran::Quiet
            }
            Line::Done(words) => {
                if let Some(words) = words {
                    self.shown.line(&words);
                }
                Ran::End(End::Done)
            }
            Line::Task(goal) => Ran::End(End::Task(goal)),
            Line::Wait(wait) => {
                tokio::time::sleep(wait.min(MAX_WAIT)).await;
                Ran::Quiet
            }
            Line::Look => self.look(MacTool::Look, json!({}), None).await,
            Line::Find(words) => {
                let args = json!({ "find": words });
                self.look(MacTool::Look, args, Some(words)).await
            }
            Line::Screenshot(focus) => self.screenshot(focus).await,
            Line::Click { at, button, count } => {
                let index = match self.resolve(&at) {
                    Ok(index) => index,
                    Err(reason) => return Ran::Failed(reason),
                };
                let args = json!({
                    "element": index,
                    "button": if button == MouseButton::Right { "right" } else { "left" },
                    "double": count == 2,
                });
                let request = Request::Click {
                    target: Target::Element { index },
                    button,
                    count,
                };
                let what = match (button, count) {
                    (MouseButton::Right, _) => "right-click",
                    (_, 2) => "double-click",
                    _ => "click",
                };
                let description = format!("{what} {}", self.name_of(index));
                self.act(MacTool::Click, args, description, &request).await
            }
            Line::Type { into, text } => {
                if let Some(at) = into {
                    let index = match self.resolve(&at) {
                        Ok(index) => index,
                        Err(reason) => return Ran::Failed(reason),
                    };
                    let request = Request::Click {
                        target: Target::Element { index },
                        button: MouseButton::Left,
                        count: 1,
                    };
                    let description = format!("click {}", self.name_of(index));
                    let args = json!({ "element": index });

                    if let ran @ (Ran::Failed(_) | Ran::End(_)) =
                        self.act(MacTool::Click, args, description, &request).await
                    {
                        return ran;
                    }
                }

                let description =
                    format!("type \"{}\"", crate::apps::permissions::shorten(&text, 40));
                let args = json!({ "text": text });
                self.act(MacTool::Type, args, description, &Request::Type { text })
                    .await
            }
            Line::Press(press) => {
                let args = json!({ "keys": press.to_string() });
                let description = format!("press {press}");
                self.act(MacTool::Key, args, description, &Request::Key { press })
                    .await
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
                    at: index.map(|index| Target::Element { index }),
                    dx,
                    dy,
                };
                let description = format!("scroll {direction}");
                self.act(MacTool::Scroll, args, description, &request).await
            }
            Line::Open(target) => {
                let args = json!({ "target": target });
                let description = format!("open {target}");
                let ran = self
                    .act(MacTool::Open, args, description, &Request::Open { target })
                    .await;

                let Ran::Worked(detail) = ran else {
                    return ran;
                };

                tokio::time::sleep(OPEN_SETTLE).await;
                Ran::Saw(format!("{detail}\n{}", self.fresh_tree().await))
            }
        }
    }

    /// Runs an acting request as a step.
    async fn act(
        &mut self,
        tool: MacTool,
        args: Value,
        description: String,
        request: &Request,
    ) -> Ran {
        let id = step_id();
        self.shown.show.started(&Started {
            id: id.clone(),
            tool,
            args: args.clone(),
            description,
        });
        let (ran, output, success) = match self.hands.ask(request).await {
            Ok(Reply::Done { detail }) => {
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
        };
        self.record(id, tool, args, output, success);
        ran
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

        let read = self.read_tree().await;
        let (ran, success) = match read {
            Ok(()) => match &find {
                Some(words) => (Ran::Saw(self.found(words)), true),
                None => (Ran::Saw(self.tree_text()), true),
            },
            Err(MacError::Stopped) => (Ran::End(End::MacStopped), false),
            Err(MacError::Lost(reason)) => (Ran::Failed(reason), false),
        };
        let output = match &ran {
            Ran::Saw(text) | Ran::Failed(text) => text.clone(),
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
                max_side: SCREENSHOT_SIDE,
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

    /// Reads the frontmost app's elements, which later numbers name.
    async fn read_tree(&mut self) -> Result<(), MacError> {
        match self
            .hands
            .ask(&Request::Tree {
                max_elements: MAX_ELEMENTS,
            })
            .await?
        {
            Reply::Tree(tree) => {
                self.tree = Some(tree);
                Ok(())
            }
            reply => Err(MacError::Lost(failure(reply))),
        }
    }

    /// The elements again, or why they could not be read.
    async fn fresh_tree(&mut self) -> String {
        match self.read_tree().await {
            Ok(()) => self.tree_text(),
            Err(MacError::Stopped) => "The user pressed Stop on their Mac.".to_owned(),
            Err(MacError::Lost(reason)) => format!("The screen could not be read: {reason}"),
        }
    }

    fn tree_text(&self) -> String {
        let Some(tree) = &self.tree else {
            return "The screen has not been read.".to_owned();
        };
        let mut text = format!("Frontmost app: {}", tree.app);

        if let Some(window) = tree.window.as_deref().filter(|w| !w.is_empty()) {
            let _ = write!(text, ", window \"{window}\"");
        }

        let _ = write!(text, "\nElements:\n{}", tree.text.trim_end());

        if tree.truncated {
            let _ = write!(text, "\n(More elements were left out; use find.)");
        }

        text
    }

    /// The listed elements whose names hold `words`.
    fn found(&self, words: &str) -> String {
        let Some(tree) = &self.tree else {
            return "The screen has not been read.".to_owned();
        };
        let words = words.to_lowercase();
        let found: Vec<&str> = tree
            .text
            .lines()
            .filter(|line| element(line).is_some())
            .filter(|line| line.to_lowercase().contains(&words))
            .map(str::trim)
            .take(MAX_FOUND)
            .collect();

        if found.is_empty() {
            return format!(
                "No element in {} holds \"{words}\". Elements:\n{}",
                tree.app,
                tree.text.trim_end()
            );
        }

        format!("In {}:\n{}", tree.app, found.join("\n"))
    }

    /// The element number a spot names in the last list.
    fn resolve(&self, at: &Spot) -> Result<u32, String> {
        let Some(tree) = &self.tree else {
            return Err("the screen has not been read; write look".to_owned());
        };

        match at {
            Spot::Element(index) if *index >= 1 && *index <= tree.elements => Ok(*index),
            Spot::Element(index) => Err(format!("there is no element #{index} in the list")),
            Spot::Named(name) => named(&tree.text, name)
                .ok_or_else(|| format!("no element named \"{name}\" is in the list")),
        }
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
                describer,
                shown,
                goal,
                tree: None,
                steps: Vec::new(),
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
                Ran::Worked(detail) => {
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
            Ran::End(end) => ("The user pressed Stop on their Mac.".to_owned(), Some(end)),
            Ran::Worked(detail) => (detail, None),
            Ran::Quiet => (String::new(), None),
        }
    }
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
    let wanted = name.trim().to_lowercase();
    let elements: Vec<(u32, String)> = text
        .lines()
        .filter_map(element)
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

fn step_id() -> String {
    format!("live_{}", Uuid::new_v4().simple())
}

#[cfg(test)]
#[path = "../../tests/agent_planner_run.rs"]
mod tests;
