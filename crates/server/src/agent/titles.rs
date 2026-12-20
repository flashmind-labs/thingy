//! Names each session from its first message, then from the whole chat once quiet. Typed titles are kept.

use crate::{
    agent::metering::{Charge, charged_to},
    app::App,
    memory::starters::Generator,
    store::{SessionRef, Store, StoredBody, StoredMessage},
};
use anyhow::{Result, bail};
use flashmind::types::{AgentLlmConfig, LlmProvider};
use std::{sync::Arc, time::Duration};

/// A session is retitled once nobody has used it for this long, and no run is going in it.
pub const IDLE_BEFORE_RETITLE: Duration = Duration::from_secs(10 * 60);
const SWEEP_EVERY: Duration = Duration::from_secs(30);
const MAX_TITLE_CHARS: usize = 60;
/// How much of a chat the retitle reads, and of each message in it.
const MAX_CHAT_CHARS: usize = 6_000;
const MAX_MESSAGE_CHARS: usize = 600;

/// Fewer of the user's words than this keep the chat titled by what they said.
const MIN_TITLE_WORDS: usize = 3;

const SYSTEM: &str = "You name chats in Thingy, a personal assistant app, for the user's chat list. \
Reply with only a title of 2 to 6 words that says what the chat is about. \
Write it in the language and script of the user's own messages, never Thingy's replies: \
do not translate or transliterate it into another language or alphabet. \
When the user only greeted or said a few words, give a short neutral title such as a greeting \
in their language, and do not invent a topic. \
Sentence case, no quotes, no trailing punctuation, no emoji, and never words like \"chat\" or \"conversation\".";

/// Checks for sessions to retitle every 30 seconds.
pub fn start(app: Arc<App>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(SWEEP_EVERY);

        loop {
            interval.tick().await;
            app.retitle_idle_sessions().await;
        }
    });
}

/// Titles a session from its first message. Returns whether it got one.
pub async fn name_first(
    store: &Store,
    generator: Generator<'_>,
    session: &SessionRef,
    message: &str,
) -> bool {
    // A greeting says nothing to name: the list shows it as said, in the
    // user's own words, until the chat is retitled as a whole.
    if words(message) < MIN_TITLE_WORDS {
        return false;
    }

    let prompt = format!("First message:\n{}", clip(message, MAX_MESSAGE_CHARS));

    match charged_to(Charge::background(session.id), ask(&generator, prompt)).await {
        Ok(title) => match store.set_generated_title(session, &title).await {
            Ok(titled) => titled,
            Err(error) => {
                log::warn!("unable to save title: {error}; session={}", session.id);
                false
            }
        },
        Err(error) => {
            log::warn!("first title failed: {error}; session={}", session.id);
            false
        }
    }
}

/// Retitles every session that changed and went quiet; returns the retitled ones.
pub async fn retitle_idle(
    store: &Store,
    provider: &dyn LlmProvider,
    llm: &AgentLlmConfig,
) -> Vec<SessionRef> {
    let sessions = match store.sessions_to_title(IDLE_BEFORE_RETITLE).await {
        Ok(sessions) => sessions,
        Err(error) => {
            log::warn!("unable to list sessions to title: {error}");
            return Vec::new();
        }
    };
    let mut retitled = Vec::new();

    for session in sessions {
        let generator = Generator {
            provider,
            llm,
            user: &session.user,
            reasoning: llm.reasoning,
        };

        match retitle(store, generator, &session).await {
            Ok(true) => retitled.push(session),
            Ok(false) => {}
            Err(error) => log::warn!("retitle failed: {error}; session={}", session.id),
        }
    }

    retitled
}

/// Returns whether the session got the new title.
async fn retitle(store: &Store, generator: Generator<'_>, session: &SessionRef) -> Result<bool> {
    let chat = store.chat_messages(session.id).await?;
    let said: usize = chat
        .iter()
        .map(|message| match &message.body {
            StoredBody::User { content, .. } => words(content),
            _ => 0,
        })
        .sum();

    if said < MIN_TITLE_WORDS {
        return Ok(false);
    }

    let text = render(&chat);

    let title = charged_to(
        Charge::background(session.id),
        ask(&generator, format!("Chat:\n{text}")),
    )
    .await?;
    store.set_generated_title(session, &title).await
}

async fn ask(generator: &Generator<'_>, prompt: String) -> Result<String> {
    match clean(&generator.text(SYSTEM, prompt).await?) {
        Some(title) => Ok(title),
        None => bail!("model wrote no usable title"),
    }
}

/// The chat's user messages and replies, oldest first, cut to fit.
fn render(chat: &[StoredMessage]) -> String {
    let mut text = String::new();

    for message in chat {
        let (speaker, said) = match &message.body {
            StoredBody::User { content, .. } => ("User", content),
            StoredBody::Assistant { content } => ("Thingy", content),
            _ => continue,
        };
        let line = format!("{speaker}: {}\n", clip(said, MAX_MESSAGE_CHARS));

        if text.len() + line.len() > MAX_CHAT_CHARS {
            break;
        }

        text.push_str(&line);
    }

    text
}

/// The first line of the answer without quotes, Markdown or a trailing period.
fn clean(answer: &str) -> Option<String> {
    let line = answer
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let decoration =
        |c: char| c == '"' || c == '\'' || c == '*' || c == '#' || c == '`' || c.is_whitespace();
    let line = line.trim_start_matches(decoration);
    let line = line.strip_prefix("Title:").unwrap_or(line);
    let line = line.trim_matches(decoration).trim_end_matches(['.', '!']);
    let title = clip(line, MAX_TITLE_CHARS);
    (!title.is_empty()).then_some(title)
}

/// How many words `text` holds, leaving out sound tags a transcript marks
/// such as "(music)" or "[silence]". Text without spaces between words, as
/// in Chinese or Japanese, counts a word for every two characters.
fn words(text: &str) -> usize {
    let mut spoken = String::with_capacity(text.len());
    let mut depth = 0usize;

    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if depth == 0 => spoken.push(c),
            _ => {}
        }
    }

    spoken
        .split_whitespace()
        .map(|token| {
            let unspaced = token.chars().filter(|c| unspaced_script(*c)).count();

            if unspaced > 0 {
                unspaced.div_ceil(2)
            } else {
                usize::from(token.chars().any(char::is_alphanumeric))
            }
        })
        .sum()
}

/// Whether `c` is of a script written without spaces between words.
fn unspaced_script(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30ff}' // Hiragana and Katakana
        | '\u{3400}'..='\u{4dbf}' // CJK Extension A
        | '\u{4e00}'..='\u{9fff}' // CJK Unified Ideographs
        | '\u{f900}'..='\u{faff}' // CJK Compatibility Ideographs
        | '\u{0e00}'..='\u{0e7f}' // Thai
    )
}

fn clip(text: &str, chars: usize) -> String {
    text.chars()
        .take(chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
#[path = "../tests/agent_titles.rs"]
mod tests;
