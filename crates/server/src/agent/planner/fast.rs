//! The planner's fast path for a request one step does: the element to
//! click, or the keys to press, picked from the screen's element list
//! without a screenshot, before the planner's own model writes a line. A
//! name said that only one element has is picked with no model; otherwise
//! a small fast model picks, given `PICK_WAIT`. When it is unsure, late or
//! fails, the planner's model goes on as before. The step runs through the
//! planner's own checks, so one that needs the user's OK still asks.

use super::{
    lines::{Line, Spot},
    run::{element, screen_text},
    screen::Screens,
};
use crate::protocol::desktop::{KeyPress, MouseButton};
use anyhow::{Context, anyhow};
use flashmind::types::{
    CompletionRequest, LlmProvider, Message, Model, ProviderPreferences, ReasoningLevel,
    SamplingParams, StreamEvent,
};
use futures::StreamExt;
use serde::Deserialize;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::watch, time::timeout};

/// The picker's instructions.
const PROMPT: &str = include_str!("../../../prompts/live-pick.md");
/// How long the picker may take before the planner's model goes on.
pub(crate) const PICK_WAIT: Duration = Duration::from_millis(1500);
/// How sure the picker must be that its step does the whole request for it
/// to run; below that the planner's model decides.
const SURE: f64 = 0.8;
/// How long a pick made ahead may take before it is dropped.
const AHEAD_WAIT: Duration = Duration::from_secs(5);
/// The longest a pick's reply may be, its thinking included.
const MAX_TOKENS: u32 = 400;

/// Verbs that name one element to click, normalized, with the space after.
const CLICK_VERBS: &[&str] = &[
    "click on ",
    "click ",
    "tap on ",
    "tap ",
    "select ",
    "choose ",
    "open ",
    "go to ",
    "haz clic en ",
    "haz click en ",
    "pulsa en ",
    "pulsa ",
    "selecciona ",
    "abre ",
    "ve a ",
];
/// Words before a request that change nothing.
const POLITE: &[&str] = &["please ", "can you ", "could you ", "por favor "];
/// Words around a name that say what kind of element it is.
const KINDS: &[&str] = &[" button", " link", " tab", " botón", " boton", " enlace"];
/// The same, said before the name in Spanish: "el botón Ajustes".
const KINDS_BEFORE: &[&str] = &["botón ", "boton ", "enlace ", "pestaña "];
const ARTICLES: &[&str] = &["the ", "el ", "la ", "los ", "las "];

/// The model that picks, and how it is routed.
#[derive(Debug, Clone)]
pub(crate) struct PickModel {
    pub model: Model,
    pub routing: Option<ProviderPreferences>,
}

/// What a pick came to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pick {
    /// The one step, when the request is one.
    pub line: Option<Line>,
    /// How likely the step does the whole request, from 0 to 1.
    pub sure: f64,
}

impl Pick {
    /// The step to run, when the picker is sure enough of it.
    pub(crate) fn sure_line(self) -> Option<Line> {
        self.line.filter(|_| self.sure >= SURE)
    }
}

/// A pick asked for while the user paused, before the turn was sent: the
/// turn that follows with the same words on the same screen takes it
/// rather than asking again.
#[derive(Debug, Clone)]
pub(crate) struct Expected {
    /// The words, normalized.
    said: String,
    /// The pushed screen it was made on.
    version: u64,
    /// The pick once made; `None` while on its way or when it failed.
    pick: watch::Receiver<Option<Pick>>,
}

impl Expected {
    /// A pick for `said` on screen `version`, and where it goes once made.
    pub(crate) fn new(said: &str, version: u64) -> (Self, watch::Sender<Option<Pick>>) {
        let (made, pick) = watch::channel(None);
        let expected = Self {
            said: words(said),
            version,
            pick,
        };
        (expected, made)
    }

    /// Whether it is for `said` on screen `version`, and made or on its
    /// way: one that failed is asked again.
    pub(crate) fn fits(&self, said: &str, version: u64) -> bool {
        let failed = self.pick.borrow().is_none() && self.pick.has_changed().is_err();
        self.version == version && self.said == words(said) && !failed
    }

    /// The pick, waiting for it while it is on its way. `None` when it
    /// failed.
    pub(crate) async fn pick(mut self) -> Option<Pick> {
        let made = self.pick.wait_for(Option::is_some).await.ok()?;
        made.clone()
    }
}

/// `said` lowercase, its words only.
fn words(said: &str) -> String {
    said.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The click `said` asks for when it names an element only one in `screen`
/// is called, case aside: "click Compose", "open the Settings tab".
pub(crate) fn by_name(said: &str, screen: &str) -> Option<Line> {
    let mut said = said
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .trim()
        .to_lowercase();

    for polite in POLITE {
        if let Some(rest) = said.strip_prefix(polite) {
            said = rest.to_owned();
        }
    }

    let name = CLICK_VERBS
        .iter()
        .find_map(|verb| said.strip_prefix(verb))?;
    let name = ARTICLES
        .iter()
        .find_map(|article| name.strip_prefix(article))
        .unwrap_or(name);
    let name = KINDS_BEFORE
        .iter()
        .find_map(|kind| name.strip_prefix(kind))
        .unwrap_or(name);
    let name = KINDS
        .iter()
        .find_map(|kind| name.strip_suffix(kind))
        .unwrap_or(name)
        .trim();

    if name.is_empty() {
        return None;
    }

    let mut named = screen
        .lines()
        .filter_map(element)
        .filter(|(_, _, element)| element.trim().to_lowercase() == name);
    let (number, _, _) = named.next()?;

    if named.next().is_some() {
        return None;
    }

    Some(Line::Click {
        at: Spot::Element(number),
        button: MouseButton::Left,
        count: 1,
    })
}

/// Picks the one step `said` is on the screen the Mac pushed last, while
/// the user pauses before the turn is sent, for the planner to take when
/// it comes. Nothing when the Mac pushes nothing, a name picks it with no
/// model, or the same pick is already made.
pub(crate) fn expect(
    provider: Arc<dyn LlmProvider>,
    model: PickModel,
    user: String,
    said: String,
    screens: &Screens,
) {
    let Some(seen) = screens.newest() else {
        return;
    };

    if screens.expected(&said, seen.version).is_some() {
        return;
    }

    let screen = screen_text(&seen.update.tree, &said, true);

    if by_name(&said, &screen).is_some() {
        return;
    }

    let (expected, made) = Expected::new(&said, seen.version);
    screens.expect(expected);
    tokio::spawn(async move {
        let started = Instant::now();
        let picking = pick(provider.as_ref(), &model, &user, &said, &screen);

        match timeout(AHEAD_WAIT, picking).await {
            Ok(Ok(pick)) => {
                log::info!(
                    "planner fast: picked ahead in {} ms (sure {:.2})",
                    started.elapsed().as_millis(),
                    pick.sure
                );
                made.send_replace(Some(pick));
            }
            Ok(Err(error)) => log::info!("planner fast: the pick ahead failed: {error:#}"),
            Err(_) => log::info!("planner fast: the pick ahead took too long"),
        }
    });
}

/// Asks the pick model for the one step `said` is on `screen`.
pub(crate) async fn pick(
    provider: &dyn LlmProvider,
    model: &PickModel,
    user: &str,
    said: &str,
    screen: &str,
) -> anyhow::Result<Pick> {
    let request = CompletionRequest {
        model: model.model.clone(),
        messages: vec![
            Message::system(PROMPT),
            Message::user(format!("Screen:\n{screen}\n\nThe user said: {said}")),
        ],
        tools: Vec::new(),
        max_tokens: Some(MAX_TOKENS),
        // The fast models think a little whatever is asked; least is fastest.
        reasoning: ReasoningLevel::Low,
        reasoning_summary: None,
        sampling: SamplingParams::default(),
        modalities: Vec::new(),
        audio_config: None,
        image_config: None,
        user: Some(user.to_owned()),
        provider_preferences: model.routing.clone(),
        session_id: None,
    };
    let mut stream = provider.complete(request);
    let mut written = String::new();

    while let Some(event) = stream.next().await {
        match event {
            Ok(StreamEvent::ContentDelta(delta)) => written.push_str(&delta),
            Ok(StreamEvent::Finished(_)) => break,
            Ok(_) => {}
            // Provider errors can echo upstream bodies; only the fact is kept.
            Err(_) => return Err(anyhow!("the pick's model request failed")),
        }
    }

    parse(&written)
}

/// The pick model's reply, as it is asked to write it.
#[derive(Debug, Deserialize)]
struct Written {
    #[serde(rename = "do")]
    act: String,
    #[serde(default)]
    element: Option<u32>,
    #[serde(default)]
    keys: Option<String>,
    #[serde(default)]
    sure: f64,
}

/// The pick in `written`, the model's reply: its first JSON object.
pub(crate) fn parse(written: &str) -> anyhow::Result<Pick> {
    let start = written.find('{').context("the pick wrote no JSON")?;
    let end = written.rfind('}').context("the pick wrote no JSON")?;
    let reply: Written = serde_json::from_str(written.get(start..=end).unwrap_or_default())
        .context("the pick's JSON did not read")?;
    let line = match reply.act.as_str() {
        "click" => reply.element.filter(|n| *n > 0).map(|n| Line::Click {
            at: Spot::Element(n),
            button: MouseButton::Left,
            count: 1,
        }),
        "press" => reply
            .keys
            .as_deref()
            .and_then(|keys| keys.parse::<KeyPress>().ok())
            .map(Line::Press),
        _ => None,
    };
    Ok(Pick {
        line,
        sure: reply.sure.clamp(0.0, 1.0),
    })
}

#[cfg(test)]
#[path = "../../tests/agent_planner_fast.rs"]
mod tests;
