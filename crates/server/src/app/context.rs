//! The developer message each turn starts with.

use super::{App, Message};
use crate::{
    account::user::User,
    apps::shelf::Shelf,
    memory::skills::{self, INDEX_HEADER},
    protocol::{AppIntegration, DeviceKind},
    routines::cron::{self, Sees},
    routines::wake,
    store::{BotRow, BotTool, Location},
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use flashmind::core::{Conversation, ConversationEntry, EntryKind};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write};

/// Metadata key storing per-section Blake3 hashes on turn developer entries.
pub(crate) const CTX_METADATA_KEY: &str = "ctx";

/// Inputs for building a turn's developer context message.
pub(super) struct ContextInput<'a> {
    pub(super) message: &'a Message,
    pub(super) apps: &'a [AppIntegration],
    pub(super) shelf: &'a Shelf,
    /// Whether the turn has the Mac's screen tools.
    pub(super) mac: bool,
    /// Whether the user's computer is connected and reachable in this turn.
    pub(super) desktop: bool,
    pub(super) bot: Option<&'a BotRow>,
    pub(super) include_profile: bool,
    /// What a routine's run sees; other turns do not read it.
    pub(super) sees: Sees,
}

/// The rendered developer message and its section-hash snapshot for next-turn deduplication.
pub(super) struct TurnContext {
    pub(super) content: String,
    pub(super) metadata: Value,
}

impl TurnContext {
    /// Converts this turn context into an untagged developer entry with hash metadata.
    pub(super) fn into_entry(self) -> ConversationEntry {
        ConversationEntry {
            kind: EntryKind::Developer {
                content: self.content,
                tag: None,
                metadata: Some(self.metadata),
            },
            timestamp: Utc::now(),
        }
    }
}

/// Whether the last turn of `conversation` was about what the user showed
/// live, so a turn that carries it on uses nothing of their Mac either.
pub(super) fn was_live(conversation: &Conversation) -> bool {
    conversation
        .entries()
        .iter()
        .rev()
        .find_map(|entry| match &entry.kind {
            EntryKind::Developer {
                content,
                metadata: Some(metadata),
                ..
            } if metadata.get(CTX_METADATA_KEY).is_some() => Some(content.contains(WATCH.trim())),
            _ => None,
        })
        .unwrap_or(false)
}

/// Stateful sections that are emitted once per chat (or after compaction) and only re-emitted
/// when their content changes.
#[derive(Default)]
struct StatefulSections {
    client: Option<String>,
    languages: Option<String>,
    instructions: Option<String>,
    apps: Option<String>,
    bots: Option<String>,
    shelf: Option<String>,
    mcp_notes: Option<String>,
    skills: Option<String>,
    profile: Option<String>,
}

impl App {
    /// Builds the turn's developer message: ephemeral turn data (time, location, voice, scheduled
    /// or webhook directives) plus stateful sections deduplicated against the chat's active window.
    pub(super) async fn build_context(
        &self,
        user: &User,
        chat: &Conversation,
        input: ContextInput<'_>,
    ) -> Option<TurnContext> {
        let mut ephemeral = Vec::new();

        if let Ok(tz_name) = user.get_timezone().await {
            let now = if let Ok(tz) = tz_name.parse::<Tz>() {
                Utc::now()
                    .with_timezone(&tz)
                    .format("%A %Y-%m-%d %H:%M %Z")
                    .to_string()
            } else {
                Utc::now().format("%A %Y-%m-%d %H:%M UTC").to_string()
            };
            ephemeral.push(format!("Time: {now}"));
        }

        if let Ok(Some(loc)) = user.get_location().await {
            ephemeral.push(location_line(&loc, Utc::now()));
        }

        if let Some(handed) = &input.message.handed {
            ephemeral.push(handed.clone());
        }

        for line in voice_lines(
            input.message.voice.is_some(),
            input.message.spoken,
            input.mac,
        ) {
            ephemeral.push(line.to_owned());
        }

        if input.message.sight.is_some() {
            ephemeral.push(WATCH.trim().to_owned());
        }

        if let Some(label) = input.message.scheduled.as_deref() {
            ephemeral.push(cron::scheduled_context(label, input.sees));
        }

        if let Some(woken) = &input.message.woken {
            ephemeral.push(wake::woken_context(woken));
        }

        let bots = if let Some(bot) = input.bot {
            Some(bot.memory_context())
        } else {
            user.list_bots()
                .await
                .ok()
                .and_then(|list| bots_block(&list))
        };

        let (spoken, custom) = tokio::join!(user.spoken_languages(), user.custom_instructions());
        let languages = match spoken {
            Ok(Some(languages)) => Some(super::run::languages_line(&languages)),
            Ok(None) => None,
            Err(error) => {
                log::warn!("unable to read the user's languages: {error}; user={user}");
                None
            }
        };
        let instructions = match custom {
            Ok(instructions) => super::run::user_instructions(&instructions),
            Err(error) => {
                log::warn!("unable to read the user's instructions: {error}; user={user}");
                None
            }
        };

        let desktop_ui = (input.message.origin == (DeviceKind::Desktop {}) || input.desktop)
            && input.message.scheduled.is_none()
            && !input.message.spoken
            && input.message.voice.is_none();

        let skills = match self.store.visible_skills(&user.skill_owner()).await {
            Ok(owned) => skills::index(INDEX_HEADER, &owned, desktop_ui),
            Err(error) => {
                log::warn!("unable to list skills: {error}; user={user}");
                skills::index(INDEX_HEADER, &[], desktop_ui)
            }
        };

        let use_memory = input.bot.is_none_or(|bot| bot.has_builtin(BotTool::Memory));
        let profile = if input.include_profile && use_memory {
            match user.memory_profile().await {
                Ok(profile) => profile,
                Err(error) => {
                    log::warn!("unable to build the memory profile: {error}; user={user}");
                    None
                }
            }
        } else {
            None
        };

        let openui = input.message.draws.openui
            && input.bot.is_none_or(|bot| bot.has_builtin(BotTool::Charts));
        let sections = StatefulSections {
            client: Some(client_block(input.message, openui, input.desktop)),
            languages,
            instructions,
            apps: apps_line(input.apps),
            bots,
            shelf: input.shelf.shelved_context(),
            mcp_notes: input.shelf.called_instructions(),
            skills,
            profile,
        };

        assemble_context(chat, ephemeral, sections)
    }
}

/// Assembles the developer message by combining ephemeral lines with any stateful sections whose
/// Blake3 hash differs from the latest turn context after the most recent compaction boundary.
fn assemble_context(
    chat: &Conversation,
    ephemeral: Vec<String>,
    sections: StatefulSections,
) -> Option<TurnContext> {
    let prev = last_ctx_hashes(chat);
    let mut next = BTreeMap::new();
    let mut blocks = Vec::new();

    if !ephemeral.is_empty() {
        blocks.push(ephemeral.join("\n"));
    }

    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "client",
        sections.client,
        None,
    );
    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "languages",
        sections.languages,
        Some("Languages: automatic. Reply in the language of the user's message."),
    );
    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "instructions",
        sections.instructions,
        Some("User instructions: none."),
    );
    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "apps",
        sections.apps,
        Some("Connected apps: none."),
    );
    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "bots",
        sections.bots,
        Some("Custom bots available via bot_call: none."),
    );
    emit_section(&prev, &mut next, &mut blocks, "shelf", sections.shelf, None);
    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "mcp_notes",
        sections.mcp_notes,
        None,
    );
    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "skills",
        sections.skills,
        None,
    );
    emit_section(
        &prev,
        &mut next,
        &mut blocks,
        "profile",
        sections.profile,
        None,
    );

    if blocks.is_empty() {
        return None;
    }

    Some(TurnContext {
        content: blocks.join("\n\n"),
        metadata: json!({ CTX_METADATA_KEY: next }),
    })
}

fn emit_section(
    prev: &BTreeMap<String, String>,
    next: &mut BTreeMap<String, String>,
    blocks: &mut Vec<String>,
    key: &str,
    value: Option<String>,
    cleared_note: Option<&str>,
) {
    let hash = hash_section(value.as_deref());
    let prev_hash = prev.get(key).map(String::as_str).unwrap_or("");
    next.insert(key.to_owned(), hash.clone());

    if hash == prev_hash {
        return;
    }

    if let Some(text) = value {
        blocks.push(text);
    } else if !prev_hash.is_empty()
        && let Some(note) = cleared_note
    {
        blocks.push(note.to_owned());
    }
}

fn hash_section(content: Option<&str>) -> String {
    match content {
        Some(text) => blake3::hash(text.as_bytes()).to_hex().to_string(),
        None => String::new(),
    }
}

/// The section-hash snapshot carried by the latest turn context entry since the last compaction.
fn last_ctx_hashes(chat: &Conversation) -> BTreeMap<String, String> {
    let entries = chat.entries();
    let since = entries
        .iter()
        .rposition(|entry| entry.is_summary() || entry.is_native_checkpoint())
        .map_or(0, |at| at + 1);

    entries[since..]
        .iter()
        .rev()
        .find_map(|entry| match &entry.kind {
            EntryKind::Developer {
                tag: None,
                metadata: Some(metadata),
                ..
            } => metadata.get(CTX_METADATA_KEY)?.as_object().map(|map| {
                map.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect()
            }),
            _ => None,
        })
        .unwrap_or_default()
}

/// How to draw charts and cards without loading the `openui` skill first.
const OPENUI: &str = "\
Their app draws charts and cards from a fenced `openui` block in your reply, on the computer and \
the phone. A block is seen, never read aloud, so a spoken reply may have one too: say the answer \
in words and leave out what the block shows.
Chart only numbers a tool or page gave you in this chat, when they read better so. For a stock, \
fund, index, currency or crypto price, get the numbers you write about with `stock_quote`, then \
draw the chart, which reads its own prices:
```openui
root = Stack([chart])
chart = StockChart([\"AAPL\"], \"1mo\")
```
For other numbers, the chart is one of these, the last argument `\"bar\"` for bars side by side:
`LineChart(\"Rain\", [Line(\"Porto\", [3, 8]), Line(\"Lisbon\", [1, 2])], \"mm\", [\"Mon\", \"Tue\"], \"bar\")`
`LineChart(\"Weight\", [Line(\"You\", [{time: \"2026-10-01\", value: 71.5}])], \"kg\")`
When the user is shopping, or you recommend places to eat, drink or visit, films, shows, books, \
events or anything else to pick from, search first, then show two to five as cards:
```openui
root = Stack([picks])
picks = Cards([a, b])
a = PlaceCard(\"Example Cafe\", \"https://example.com/cafe\", {subtitle: \"Coffee, Main Street\", facts: [\"€€\"], rating: 4.6, reviews: 812, note: \"Quiet in the morning\", address: \"Main Street 5\", lat: 41.4, lng: 2.17, hours: \"Open until 20:00\", open: true, booking: \"https://example.com/book\"})
b = PlaceCard(\"Example Bar\", \"https://example.com/bar\")
```
The other cards take a title, a url and their own details:
`ProductCard(title, url, {store, price: 45, was: 60, currency: \"EUR\", image, rating, reviews, note})`
`MediaCard(title, url, {subtitle, year: 2022, creator, watch: \"Filmin\", watchUrl, image, facts, rating, reviews, note})` for a film, show, book or podcast
`EventCard(title, url, {subtitle, start: \"2026-10-18T21:00:00+02:00\", venue, tickets: \"https://...\", image, facts, note})`
The url is the thing's own page. Give only what a tool or page gave you and leave out a detail you \
do not know; a missing picture is looked for. Keep the reply short: what you looked for and which \
one you would pick, without repeating the cards.";

/// Client platform and rendering capability instructions for the turn.
fn client_block(message: &Message, openui: bool, desktop: bool) -> String {
    let mut lines = Vec::new();

    if let Some(platform) = message.platform {
        lines.push(format!("The user is writing from {}.", platform.describe()));
    }

    if message.origin == (DeviceKind::Desktop {}) {
        lines.push(
            "The user is writing from their computer: phone actions such as alarms, \
             maps, contacts and opening apps are not available in this turn."
                .to_owned(),
        );
    } else if desktop {
        lines.push(
            "Their computer is connected too: your computer, browser, file and command tools \
             reach it in this turn."
                .to_owned(),
        );
    }

    if openui {
        lines.push(OPENUI.to_owned());

        if message.origin == (DeviceKind::Phone {}) {
            lines.push(
                "For a single place the user will go to, open_maps is still right.".to_owned(),
            );
        }
    }

    if message.draws.trips {
        lines.push(
            "Their app draws a trip on a map under your reply: when you say how to travel \
             between cities or countries, flights included, find the connections, then call \
             show_route."
                .to_owned(),
        );
    }

    lines.push(sources_line(message.draws.sources).to_owned());

    lines.join("\n")
}

/// Enabled custom bots available for delegation via `bot_call`.
fn bots_block(bots: &[BotRow]) -> Option<String> {
    let enabled: Vec<_> = bots.iter().filter(|bot| bot.enabled).collect();

    if enabled.is_empty() {
        return None;
    }

    let mut out = String::from("Custom bots available via bot_call:");

    for item in enabled {
        let desc = item.description.trim();

        if desc.is_empty() {
            let _ = write!(out, "\n- {}", item.name);
        } else {
            let _ = write!(out, "\n- {}: {desc}", item.name);
        }
    }

    Some(out)
}

/// `Location: 35.6938 N, 139.7034 E (3 min ago)`. The reverse-geocoded name is left out: it is often wrong.
fn location_line(loc: &Location, now: DateTime<Utc>) -> String {
    let ns = if loc.latitude >= 0.0 { "N" } else { "S" };
    let ew = if loc.longitude >= 0.0 { "E" } else { "W" };
    let coords = format!(
        "{:.4} {ns}, {:.4} {ew}",
        loc.latitude.abs(),
        loc.longitude.abs()
    );
    let minutes = (now - loc.updated_at).num_minutes().max(0);
    let age = match minutes {
        0 => "just now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        60..2880 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    };
    format!("Location: {coords} ({age})")
}

/// Connected and connectable apps, so the model points at the Apps screen instead of guessing.
fn apps_line(apps: &[AppIntegration]) -> Option<String> {
    let names = |connected: bool| {
        apps.iter()
            .filter(|app| app.configured && app.connected == connected)
            .map(|app| app.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (connected, available) = (names(true), names(false));

    if connected.is_empty() && available.is_empty() {
        return None;
    }

    let mut line = format!(
        "Connected apps: {}.",
        if connected.is_empty() {
            "none"
        } else {
            &connected
        }
    );

    if !available.is_empty() {
        let _ = write!(line, " Not connected: {available}.");
    }

    Some(line)
}

/// How to credit the web pages a reply used: chips when the app shows them, else in the reply.
fn sources_line(shown: bool) -> &'static str {
    if shown {
        "Their app shows the web pages you searched and read as sources under your reply. \
         Do not list sources or URLs in your text, and do not end with a sources line, \
         unless the user asks for them."
    } else {
        "When you use web results, cite them as Markdown links beside the claims they support."
    }
}

/// What the context says about a message said aloud: `voice` for a held
/// reply's recording, `spoken` for live mode and voice drive, and `mac`
/// when the user's Mac is linked, so a spoken request acts on it.
fn voice_lines(voice: bool, spoken: bool, mac: bool) -> Vec<&'static str> {
    let mut lines = Vec::new();

    if voice || spoken {
        lines.push(SPOKEN);
    }

    if spoken {
        lines.push(LIVE);
    }

    if spoken && mac {
        lines.push(DRIVE);
    }

    lines
}

/// For any message said aloud and transcribed.
const SPOKEN: &str = "The user spoke this message and it was transcribed, so a word may be \
    misheard: read it for what they meant. Your reply shows as one short line beside the \
    assistant on their screen and may be read aloud. Answer in one line: at most two short \
    sentences, leading with the answer. No lists, tables, links, markdown, greetings or \
    offers of more help, unless they ask for them.";

/// For a spoken message while the user's Mac is linked: voice drive, where
/// the user holds Option in the bar (or, in older apps, a key
/// anywhere with no chat window open), says what to do and lets go.
const DRIVE: &str = "The user may be driving their Mac by voice, without looking at a chat \
    window. When they ask for something on the Mac, such as opening, clicking, finding, typing \
    or scrolling, do it right away with the mac tools instead of explaining how, and go on until \
    it is done. Mail, calendar, contacts and anything else a connected app's tools can do is done \
    with those tools, never on the screen, even when that app is open there. Work silently: write nothing before or between tool calls, and never say what \
    you are about to do, check or look at. Use as few steps as you can: open a web page with \
    mac_open and its address, and trust a step that says it was done instead of looking again. \
    When it is done, write one line of at most two short sentences saying what you did or \
    found. Before sending a message or email, posting, paying, buying or deleting anything, \
    stop and ask them first, naming what you are about to do.";

/// For a question about what the user shows in live mode.
const WATCH: &str = include_str!("../../prompts/live-watch.md");

/// For a message said in live mode, where everything written is read aloud.
const LIVE: &str = "This is a live conversation: your text streams to the user as you \
    write it, so write only the answer, in the user's language. Never narrate: no sentence \
    before or between tool calls, no \"Let me check\", no report of each step. Keep the \
    answer to one line, at most two short sentences.";
