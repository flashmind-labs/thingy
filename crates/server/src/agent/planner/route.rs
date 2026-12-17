//! Where a live request goes before the planner touches the screen: to the
//! full assistant, whose connected apps and tools can do it, or to the Mac.
//! Words that ask for the tools route at once; anything else is a judgment
//! of the live model that runs beside the planner's first reply.

use super::decide::{Decider, Judged};
use std::{fmt::Write, future::Future, pin::Pin, time::Duration};
use tokio::time::timeout;

/// The judgment's key.
const APPS: &str = "apps";
const APPS_QUESTION: &str = "Can the assistant do this request with the user's connected apps \
or its own tools, without operating the screen? Its tools cover mail (finding, reading, moving, \
filing, labelling, archiving, deleting, sending), calendar, contacts, messages, files on its \
server, reminders, notes, memory and web research, and every connected app listed. Yes even when \
that app is open on the screen, and always when the user says to use the tools, MCP, an API or a \
connected app. No when they ask about or for the screen itself, such as opening, showing, \
switching to, closing, scrolling, clicking or typing in something on it, or what it shows.";
/// From this chance on, the request goes to the full assistant.
const APPS_LEAST: f64 = 0.6;
/// How long the first line that would touch the Mac waits for a judgment
/// still on its way, before it runs as if the screen were meant.
pub(super) const ROUTE_WAIT: Duration = Duration::from_secs(2);

/// Words that send a request to the tools however they are placed.
const TOOL_WORDS: &[&str] = &["mcp"];
/// Words that do when a verb of using comes shortly before them, as in
/// "use the tools" or "through the API", unlike "open the tools menu".
const USED_WORDS: &[&str] = &["tool", "tools", "api", "apis", "connector", "connectors"];
const USING: &[&str] = &["use", "using", "through", "via"];
/// How many words before a used word the verb may come.
const USING_REACH: usize = 3;

/// Where a request goes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Route {
    /// The user named the tools: the word that did it.
    Named(&'static str),
    /// The live model judged the connected apps or tools can do it.
    Apps { chance: f64, why: String },
    /// The live model judged it is about the screen.
    Screen { chance: f64, why: String },
    /// The judgment failed; the planner goes on as if the screen were meant.
    Unknown(String),
}

impl Route {
    /// Why the request goes to the full assistant, when it does.
    pub(crate) fn apps_why(&self) -> Option<String> {
        match self {
            Self::Named(word) => Some(format!("the user asked for the tools (\"{word}\")")),
            Self::Apps { why, .. } if why.is_empty() => {
                Some("the connected apps can do it".to_owned())
            }
            Self::Apps { why, .. } => Some(why.clone()),
            Self::Screen { .. } | Self::Unknown(_) => None,
        }
    }
}

impl From<Judged> for Route {
    fn from(judged: Judged) -> Self {
        let chance = judged.chance(APPS);

        if chance >= APPS_LEAST {
            Self::Apps {
                chance,
                why: judged.why,
            }
        } else {
            Self::Screen {
                chance,
                why: judged.why,
            }
        }
    }
}

impl std::fmt::Display for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(word) => write!(f, "apps, the user said \"{word}\""),
            Self::Apps { chance, why } => write!(f, "apps {chance:.2} ({why})"),
            Self::Screen { chance, why } => write!(f, "screen, apps {chance:.2} ({why})"),
            Self::Unknown(reason) => write!(f, "screen, the judgment failed: {reason}"),
        }
    }
}

/// The word in `message` that asks for the tools, such as "use the MCP
/// tools" or "do it through the API".
pub(crate) fn names_tools(message: &str) -> Option<&'static str> {
    // Speech to text may spell a short name out, as in "M.C.P.".
    let message = message.to_lowercase().replace('.', "");
    let words: Vec<&str> = message
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();

    for (at, word) in words.iter().enumerate() {
        if let Some(named) = TOOL_WORDS.iter().find(|named| *named == word) {
            return Some(named);
        }

        let Some(named) = USED_WORDS.iter().find(|named| *named == word) else {
            continue;
        };
        let before = &words[at.saturating_sub(USING_REACH)..at];

        if before.iter().any(|word| USING.contains(word)) {
            return Some(named);
        }
    }

    None
}

/// The connected apps line the planner and the judgment read, `None` with
/// no app connected.
pub(crate) fn apps_line(apps: &[String]) -> Option<String> {
    (!apps.is_empty()).then(|| {
        format!(
            "Connected apps: {}. Anything they can do goes to task, even when that app is open on \
             the screen.",
            apps.join(", ")
        )
    })
}

/// What the judgment reads: the connected apps, the chat's last lines, for
/// a follow-up such as "just use the tools", and the request.
pub(crate) fn state(message: &str, earlier: &[String], apps: &[String]) -> String {
    let mut state = String::new();
    let _ = writeln!(
        state,
        "Connected apps: {}.",
        if apps.is_empty() {
            "none".to_owned()
        } else {
            apps.join(", ")
        }
    );

    if !earlier.is_empty() {
        let _ = writeln!(state, "Earlier in this chat:");

        for line in earlier {
            let _ = writeln!(state, "{line}");
        }
    }

    let _ = write!(state, "The user said now: {message}");
    state
}

/// Asks the live model where the request goes.
pub(crate) async fn judge(decider: Decider<'_>, state: String) -> Route {
    match decider.judge(&state, &[(APPS, APPS_QUESTION)], None).await {
        Ok(judged) => judged.into(),
        Err(error) => Route::Unknown(format!("{error:#}")),
    }
}

/// A judgment on its way, polled beside the planner's work until it lands
/// or the first line that touches the Mac has run.
pub(crate) struct Routing<'a> {
    pending: Option<Pin<Box<dyn Future<Output = Route> + Send + 'a>>>,
    /// What it came to, once it landed.
    landed: Option<Route>,
    /// Whether a line already ran on the Mac, so the route no longer counts.
    closed: bool,
}

impl<'a> Routing<'a> {
    pub(crate) fn new(judgment: impl Future<Output = Route> + Send + 'a) -> Self {
        Self {
            pending: Some(Box::pin(judgment)),
            landed: None,
            closed: false,
        }
    }

    /// The route, when it landed and still counts.
    pub(crate) fn landed(&self) -> Option<&Route> {
        self.landed.as_ref().filter(|_| !self.closed)
    }

    /// Runs `work` while the judgment goes on. `work` is never dropped part
    /// way: only the judgment is polled beside it.
    pub(crate) async fn beside<T>(&mut self, work: impl Future<Output = T>) -> T {
        tokio::pin!(work);

        loop {
            let Some(pending) = self.pending.as_mut() else {
                return work.await;
            };

            tokio::select! {
                biased;
                out = &mut work => return out,
                route = pending => self.land(route),
            }
        }
    }

    /// Runs `work` while the judgment goes on, unless it lands on the apps
    /// first: then `work` is dropped and why it goes to them comes back.
    /// Only for work that may be dropped, such as waiting for a line.
    pub(crate) async fn until_apps<T>(
        &mut self,
        work: impl Future<Output = T>,
    ) -> Result<T, String> {
        tokio::pin!(work);

        loop {
            if let Some(why) = self.landed().and_then(Route::apps_why) {
                return Err(why);
            }

            if self.closed {
                return Ok(work.await);
            }

            let Some(pending) = self.pending.as_mut() else {
                return Ok(work.await);
            };

            tokio::select! {
                biased;
                route = pending => self.land(route),
                out = &mut work => return Ok(out),
            }
        }
    }

    /// Whether a line already ran on the Mac, so the route no longer counts.
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// A line ran on the Mac without the route, as a shortcut's: it no
    /// longer counts.
    pub(crate) fn close(&mut self) {
        self.closed = true;
    }

    /// The route before the first line that touches the Mac runs: waits up
    /// to `wait` for one still on its way, then closes, so later lines run
    /// as written.
    pub(crate) async fn settle(&mut self, wait: Duration) -> Option<Route> {
        if self.closed {
            return None;
        }

        if let Some(pending) = self.pending.as_mut() {
            match timeout(wait, pending).await {
                Ok(route) => self.land(route),
                Err(_) => log::info!("planner route: no judgment yet, the screen goes first"),
            }
        }

        let route = self.landed.clone();
        self.closed = true;
        route
    }

    fn land(&mut self, route: Route) {
        self.pending = None;

        if self.closed {
            log::info!("planner route: came after a line ran on the Mac, so unused: {route}");
        } else {
            log::info!("planner route: {route}");
        }

        self.landed = Some(route);
    }
}

#[cfg(test)]
#[path = "../../tests/agent_planner_route.rs"]
mod tests;
