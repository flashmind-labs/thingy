//! Names each session from its first message, then once from the whole chat when it first goes quiet. That title and typed ones are kept.

use crate::{
    agent::{
        metering::{Charge, charged_to},
        shared_chat::holding_shared,
    },
    app::{App, TurnKind},
    memory::starters::Generator,
    store::{
        RoutineName, SessionRef, Store, StoredBody, StoredMessage, TitleSource, UnnamedRoutine,
    },
};
use crate::{
    protocol::{AgentAction, AgentName},
    store::Noted,
};
use anyhow::{Result, bail};
use std::{sync::Arc, time::Duration};

/// A session is retitled, one time, once nobody has used it for this long, and no run is going in it.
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

const ROUTINE_SYSTEM: &str = "You name routines in Thingy, a personal assistant app. A routine is a task \
Thingy does on a schedule, and its name is shown in the user's list of routines. \
Reply with only a name of 2 to 5 words that says what the routine does. \
Write it in the language and script of the task: do not translate or transliterate it. \
Sentence case, no quotes, no trailing punctuation, no emoji, and leave out the schedule and words like \"routine\" or \"reminder\".";
/// How much of a routine's task its naming reads.
const MAX_TASK_CHARS: usize = 2_000;
/// How long a routine whose naming failed waits for another try, doubling with each failure.
pub const ROUTINE_RETRY_AFTER: Duration = Duration::from_secs(10 * 60);

/// Checks for sessions to retitle and routines to name every 30 seconds; the first check,
/// at startup, names the routines that were waiting.
pub fn start(app: Arc<App>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(SWEEP_EVERY);

        loop {
            interval.tick().await;
            app.retitle_idle_sessions().await;
            app.name_routines().await;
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
        Ok(title) => match store
            .set_generated_title(session, &title, TitleSource::Provisional)
            .await
        {
            Ok(titled) => {
                if titled {
                    note_titled(store, session, &title).await;
                }
                titled
            }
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

/// Retitles every session that went quiet and has no title from the whole chat yet; returns the retitled ones.
pub async fn retitle_idle(app: &App) -> Vec<SessionRef> {
    let store = &app.store;
    let sessions = match store.sessions_to_title(IDLE_BEFORE_RETITLE).await {
        Ok(sessions) => sessions,
        Err(error) => {
            log::warn!("unable to list sessions to title: {error}");
            return Vec::new();
        }
    };
    let mut retitled = Vec::new();

    for session in sessions {
        // A person who lost access runs nothing more.
        if app.user(&session.user).is_none() {
            continue;
        }

        let llm = app.llm_for(&session.user, TurnKind::Helpers);
        let generator = app.generator_at(&session.user, &llm);

        match retitle(store, generator, &session).await {
            Ok(true) => retitled.push(session),
            Ok(false) => {}
            Err(error) => {
                log::warn!("retitle failed: {error}; session={}", session.id);

                if let Err(error) = store.title_failed(&session).await {
                    log::warn!(
                        "unable to count a failed title: {error}; session={}",
                        session.id
                    );
                }
            }
        }
    }

    retitled
}

/// Returns whether the session got the new title.
async fn retitle(store: &Store, generator: Generator<'_>, session: &SessionRef) -> Result<bool> {
    let mut chat = store.chat_messages(session.id).await?;
    // Another person's text does not name the user's chat, also not as the assistant repeats it:
    // other chats read its title.
    let shared = store.shared_from(session.id).await?.is_some();
    let mut holds_shared = holding_shared(&chat, shared).into_iter();
    chat.retain(|_| !holds_shared.next().unwrap_or_default());
    let messages: Vec<&str> = chat
        .iter()
        .filter_map(|message| match &message.body {
            StoredBody::User { content, .. } => Some(content.trim()),
            _ => None,
        })
        .collect();
    let said: usize = messages.iter().map(|content| words(content)).sum();
    // A chat of only pictures or files has no words to be listed by.
    let wordless = !messages.is_empty() && messages.iter().all(|content| content.is_empty());

    if said < MIN_TITLE_WORDS && !wordless {
        return Ok(false);
    }

    let text = render(&chat);

    let title = charged_to(
        Charge::background(session.id),
        ask(&generator, format!("Chat:\n{text}")),
    )
    .await?;
    let titled = store
        .set_generated_title(session, &title, TitleSource::WholeChat)
        .await?;

    if titled {
        note_titled(store, session, &title).await;
    }

    Ok(titled)
}

async fn note_titled(store: &Store, session: &SessionRef, title: &str) {
    let noted = Noted {
        agent: AgentName::ChatTitler,
        action: AgentAction::ChatTitled,
        chat: Some(session.id),
        detail: Some(title),
    };
    store.note(&session.user, noted).await;
}

/// A name for a routine that does `task`.
pub async fn name_routine(generator: &Generator<'_>, task: &str) -> Result<String> {
    let prompt = format!("Task:\n{}", clip(task, MAX_TASK_CHARS));

    match clean(&generator.text(ROUTINE_SYSTEM, prompt).await?) {
        Some(name) => Ok(name),
        None => bail!("model wrote no usable name"),
    }
}

/// Names every routine waiting for a name; one that fails keeps the start of its task
/// until the next try. Returns how many took a name.
pub async fn name_pending_routines(app: &App) -> usize {
    let store = &app.store;
    let routines = match store.routines_to_name(ROUTINE_RETRY_AFTER).await {
        Ok(routines) => routines,
        Err(error) => {
            log::warn!("unable to list routines to name: {error}");
            return 0;
        }
    };
    let mut named = 0;

    for routine in routines {
        if app.user(&routine.user).is_none() {
            continue;
        }

        let llm = app.llm_for(&routine.user, TurnKind::Helpers);
        let generator = app.generator_at(&routine.user, &llm);

        match name_one(store, generator, &routine).await {
            Ok(true) => named += 1,
            Ok(false) => {}
            Err(error) => log::warn!("routine naming failed: {error}; routine={}", routine.id),
        }
    }

    named
}

/// Names `routine`; returns whether it took the name.
async fn name_one(
    store: &Store,
    generator: Generator<'_>,
    routine: &UnnamedRoutine,
) -> Result<bool> {
    let target = || RoutineName {
        user: &routine.user,
        id: &routine.id,
        prompt: &routine.prompt,
    };
    let naming = name_routine(&generator, &routine.prompt);
    let name = match routine.chat {
        Some(chat) => charged_to(Charge::background(chat), naming).await,
        None => naming.await,
    };

    match name {
        Ok(name) => {
            let named = store.set_generated_routine_label(target(), &name).await?;

            if named {
                let noted = Noted {
                    agent: AgentName::ChatTitler,
                    action: AgentAction::RoutineNamed,
                    chat: routine.chat,
                    detail: Some(&name),
                };
                store.note(&routine.user, noted).await;
            }
            Ok(named)
        }
        Err(error) => {
            store.routine_label_failed(target()).await?;
            Err(error)
        }
    }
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
