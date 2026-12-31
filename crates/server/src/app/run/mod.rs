//! Runs one turn of the agent and saves it.

mod attached;
mod direct_edit;
mod eval;
mod linked;
mod mentions;
pub(crate) use eval::History;
mod plan;
mod prompt;
pub(in crate::app) use prompt::user_instructions;
mod recover;
mod steer;
mod turn;

use crate::agent::provider::{
    CHATGPT_NOT_CONNECTED, GROK_REFUSALS, MEMBER_NEEDS_CHATGPT, OPENROUTER_CHAT_OFF,
    OPENROUTER_NOT_CONNECTED, OPENROUTER_NOT_SHARED, Plan,
};
use crate::agent::{direct::DirectService, venice};
use crate::apps::permissions;
use crate::store::RunStatus;
use crate::tools::{self, blocked};
use flashmind::{
    core::{Conversation, ConversationEntry},
    tools::{
        firecrawl::{WebCrawlTool, WebExtractTool, WebMapTool, WebScrapeTool},
        search_cache::{SearchCacheRef, SearchResultCache},
        search_read::WebSearchReadTool,
    },
    types::{LlmError, LlmErrorKind, Model, ToolRegistry, tool::Tool},
};
use std::{sync::Arc, time::Duration};
use tokio::sync::RwLock;

/// How long a run may go without a single event from the model or a tool.
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
/// The idle limit while a tool runs: crawls poll quietly for up to two minutes.
const TOOL_IDLE_TIMEOUT: Duration = Duration::from_secs(150);
/// What the user is told when the server gives up on a turn.
pub(super) const STALLED: &str = "The model stopped responding.";
pub(super) const TIMED_OUT: &str = "The run timed out.";
/// Runs saved as looped before repeats stopped being cut off.
pub(super) const LOOPED: &str = "The model got stuck repeating itself and was stopped.";
/// A slow embedding must not hold up the conversation indefinitely.
const MEMORY_RECALL_TIMEOUT: Duration = Duration::from_secs(5);

/// How much of a scheduled task the reply checks read.
const SCHEDULED_TASK_CHARS: usize = 160;

/// What the user saw of a run they stopped, kept in `conversation` so the
/// chat shows it and the model reads it next turn: each call still running
/// answered as stopped, then the text and reasoning streamed since the last
/// tool calls, ending in a note that the user stopped it, or that a server
/// restart did (`restarted`). Returns the stopped calls.
pub(super) fn keep_stopped(
    conversation: &mut Conversation,
    said: String,
    thought: String,
    restarted: bool,
) -> Vec<String> {
    let open: Vec<String> = permissions::open_calls(conversation)
        .into_iter()
        .map(|call| call.id)
        .collect();
    let (call_note, note) = if restarted {
        (RESTARTED_CALL, RESTARTED)
    } else {
        (STOPPED_CALL, STOPPED)
    };
    permissions::close_open_calls(conversation, call_note);
    let said = said.trim_end();
    let content = if said.is_empty() {
        note.to_owned()
    } else {
        format!("{said}\n\n{note}")
    };
    let thought = Some(thought).filter(|thought| !thought.trim().is_empty());
    conversation.add(ConversationEntry::assistant_with_reasoning(
        content, thought,
    ));
    open
}

/// A call's result when the user stopped the run while it ran.
const STOPPED_CALL: &str = "Stopped by the user before it finished.";
/// The note a stopped turn ends with.
pub(super) const STOPPED: &str = "_Stopped_";
/// A call's result, and the note its turn ends with, when the server
/// restarted while it ran.
const RESTARTED_CALL: &str = "Cut off by a server restart before it finished; it may have \
                              partly run.";
const RESTARTED: &str = "_Cut off by a server restart_";
/// What a turn picked up after a restart is told, after the saved history
/// of the turn the restart cut off.
pub(super) const RESUMED: &str = "The server restarted while you were working on the user's \
                                  last request and has picked it up again. Carry on from where \
                                  you stopped. Calls that returned a result already ran: do not \
                                  run them again. A call cut off by the restart may have partly \
                                  run, so check what it did before you repeat it. The \
                                  last steps before the restart may be missing here, so \
                                  before you send, create or delete something, check that it \
                                  is not already done.";

/// Firecrawl's page tools, with a per-run cache so `web_search_read` only reaches this run's pages.
/// `chrome` says whether the user's Chrome can read a site that blocks them.
pub(super) fn register_web_tools(registry: &mut ToolRegistry, key: &str, chrome: bool) {
    for tool in web_tools(key, chrome) {
        registry.register(tool);
    }
}

/// Firecrawl's page tools, sharing one cache. Those that reach a site say plainly when it
/// blocks automated reading.
pub(super) fn web_tools(key: &str, chrome: bool) -> Vec<Arc<dyn Tool>> {
    let cache: SearchCacheRef = Arc::new(RwLock::new(SearchResultCache::new()));
    // Flashmind's own texts for these two point at Firecrawl tools Thingy does not offer.
    let reaching: [Arc<dyn Tool>; 4] = [
        tools::described(Arc::new(WebScrapeTool::new(key.to_owned())), WEB_SCRAPE),
        Arc::new(WebMapTool::new(key.to_owned())),
        Arc::new(WebCrawlTool::new(key.to_owned(), cache.clone())),
        tools::described(Arc::new(WebExtractTool::new(key.to_owned())), WEB_EXTRACT),
    ];
    reaching
        .into_iter()
        .map(|tool| blocked::guard(tool, chrome))
        .chain([Arc::new(WebSearchReadTool::new(cache)) as Arc<dyn Tool>])
        .collect()
}

/// `web_scrape`, as offered here.
const WEB_SCRAPE: &str = "Scrape a single URL using Firecrawl v2. Supports markdown, html, \
     rawHtml, links, linksWithText, screenshot, summary, highlights, json, question, branding, \
     changeTracking, and browser actions.";
/// `web_extract`, as offered here.
const WEB_EXTRACT: &str = "Extract structured JSON data from up to 10 pages using a JSON schema \
     or natural language prompt.";

/// What the user is told when the server gave up on a turn itself.
fn gave_up(status: RunStatus) -> Option<&'static str> {
    match status {
        RunStatus::Stalled => Some(STALLED),
        RunStatus::TimedOut => Some(TIMED_OUT),
        RunStatus::Looped => Some(LOOPED),
        _ => None,
    }
}

/// Where the model of a turn was picked, so its failure says where to change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickedIn {
    /// The chat's own model menu.
    Chat,
    /// The owner's Settings, Models.
    Settings,
}

/// `failure_message`, naming `model` and where it was picked, so a model that does not
/// work here is plain to see. The provider's refusals of the key or the credits, and a
/// provider that is off, are not the model's fault.
fn failure_on(error: &str, model: &Model, picked: Option<PickedIn>) -> String {
    let said = failure_message(error);

    if provider_off(error).is_some() || matches!(provider_status(error), Some(401..=403 | 429)) {
        return said.to_owned();
    }

    let name = model.name();
    match picked {
        Some(PickedIn::Chat) => format!(
            "{said} It ran on {name}, picked in this chat's model menu: pick another there if this keeps happening."
        ),
        Some(PickedIn::Settings) => format!(
            "{said} It ran on {name}, picked in Settings, Models: pick another there if this keeps happening."
        ),
        None => said.to_owned(),
    }
}

/// What the user is told when the chat's model cannot see what they show live.
pub(super) const LIVE_BLIND: &str = "The model of this chat cannot see pictures, which live mode \
                                     needs. Pick one that can in Settings, Models.";

/// The server's own refusal to start a completion, when `error` is one.
fn provider_off(error: &str) -> Option<&'static str> {
    [
        OPENROUTER_CHAT_OFF,
        OPENROUTER_NOT_CONNECTED,
        CHATGPT_NOT_CONNECTED,
        MEMBER_NEEDS_CHATGPT,
        OPENROUTER_NOT_SHARED,
        venice::NOT_PRIVATE,
    ]
    .into_iter()
    .chain(DirectService::ALL.into_iter().flat_map(|service| {
        [
            service.not_connected(),
            service.not_shared(),
            service.turned_off(),
        ]
    }))
    .chain(GROK_REFUSALS)
    .chain([Plan::Grok.not_connected()])
    .find(|refusal| error.contains(refusal))
}

/// What the user is told about a failed model request, by its cause. The
/// provider's own refusals come first: they say what the owner has to fix.
pub(super) fn failure_message(error: &str) -> &'static str {
    if let Some(refusal) = provider_off(error) {
        return refusal;
    }

    let lower = error.to_ascii_lowercase();
    let openrouter = lower.contains("openrouter");

    if lower.contains("subscription_sharing_usage_limit_exceeded") {
        return "Your ChatGPT plan usage limit was reached. Manage usage at https://chatgpt.com/settings/usage.";
    }

    if lower.contains("chatgpt sign-in expired") {
        return "ChatGPT sign-in expired. Reconnect ChatGPT in Settings, Models.";
    }

    if lower.contains("grok sign-in expired") {
        return "Grok sign-in expired. Reconnect Grok in Settings, Models.";
    }

    match provider_status(error) {
        Some(402) if openrouter => return "Out of model credits. Add credits at OpenRouter.",
        Some(402) => return "Out of model credits. Add credits with the model provider.",
        Some(401 | 403) => {
            return "The model provider turned down the server's API key. Check the key on the server.";
        }
        Some(429) => return "The model provider is rate limiting requests. Try again in a minute.",
        _ => {}
    }

    match LlmError::classify(error).kind {
        LlmErrorKind::Configuration => {
            "The model request failed. Check server provider configuration."
        }
        LlmErrorKind::ContextLengthExceeded => {
            "This chat is too long for the model, even after summarizing it."
        }
        LlmErrorKind::InvalidRequest | LlmErrorKind::MalformedToolCall => {
            "The model rejected something in this chat, such as a file it cannot read."
        }
        LlmErrorKind::StreamError | LlmErrorKind::RateLimited => {
            "The model provider is busy or unreachable. Try again in a moment."
        }
        LlmErrorKind::ContentFiltered => "The model refused to answer this.",
        _ => "The model request failed.",
    }
}

/// The HTTP status in a provider error, which providers write as
/// `API error 402: ...` or `stream error (429)`.
pub(super) fn provider_status(error: &str) -> Option<u16> {
    error.match_indices("error").find_map(|(at, word)| {
        let rest = error[at + word.len()..].trim_start_matches([' ', '(']);
        let digits = rest.get(..3)?;
        let more = rest[3..].starts_with(|c: char| c.is_ascii_digit());

        if more || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }

        digits
            .parse()
            .ok()
            .filter(|status| (400..600).contains(status))
    })
}

pub(in crate::app) fn languages_line(languages: &str) -> String {
    format!(
        "Languages: {languages} Reply in the language of the user's message, never in the \
         language of the screen, a page, a picture or a tool's result. When it mixes \
         languages, or a stray word or a misspelling makes it look like one they do not \
         speak, reply in English if they speak it, else in the first language they speak."
    )
}

#[cfg(test)]
#[path = "../../tests/app_run.rs"]
mod tests;
