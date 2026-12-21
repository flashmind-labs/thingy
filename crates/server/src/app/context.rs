//! The developer message each turn starts with.

use super::{App, Message};
use crate::{
    account::user::User,
    memory::memories::PROFILE_HEADER,
    memory::skills::{self, INDEX_HEADER},
    protocol::{AppIntegration, DeviceKind},
    routines::cron,
    routines::wake,
    store::{BotRow, BotTool, Location},
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use flashmind::core::{Conversation, EntryKind};
use std::fmt::Write;

impl App {
    /// The turn's developer message: time, location, apps, routine or event instructions, skills and profile.
    /// `mac` says the user's Mac is linked for this turn.
    pub(super) async fn build_context(
        &self,
        user: &User,
        chat: &Conversation,
        message: &Message,
        apps: &[AppIntegration],
        mac: bool,
        bot: Option<&BotRow>,
    ) -> Option<String> {
        let mut ctx = String::new();

        if let Ok(tz_name) = user.get_timezone().await {
            let now = if let Ok(tz) = tz_name.parse::<Tz>() {
                Utc::now()
                    .with_timezone(&tz)
                    .format("%A %Y-%m-%d %H:%M %Z")
                    .to_string()
            } else {
                Utc::now().format("%A %Y-%m-%d %H:%M UTC").to_string()
            };
            let _ = writeln!(ctx, "Time: {now}");
        }

        if let Ok(Some(loc)) = user.get_location().await {
            let _ = writeln!(ctx, "{}", location_line(&loc, Utc::now()));
        }

        if let Some(platform) = message.platform {
            let _ = writeln!(ctx, "The user is writing from {}.", platform.describe());
        }

        if message.origin == (DeviceKind::Desktop {}) {
            let _ = writeln!(
                ctx,
                "The user is writing from their computer: phone actions such as alarms, \
                 maps, contacts and opening apps are not available in this turn."
            );
        }

        if let Some(handed) = &message.handed {
            let _ = writeln!(ctx, "{handed}");
        }

        for line in voice_lines(message.voice.is_some(), message.spoken, mac) {
            let _ = writeln!(ctx, "{line}");
        }

        if message.draws.charts {
            let _ = writeln!(
                ctx,
                "Their app draws charts under your reply: use show_stock_chart for a stock, \
                 index, currency or crypto price, and show_chart for numbers a tool or page \
                 gave you that read better as a chart."
            );
        }

        let _ = writeln!(ctx, "{}", sources_line(message.draws.sources));

        if message.draws.cards {
            let _ = writeln!(
                ctx,
                "Their app draws recommendation cards under your reply. When you recommend \
                 places to eat, drink or visit, films, shows, books, events or anything else \
                 to pick from, search first, then call show_cards with two to five, each with \
                 its real page URL and the part for its kind. Keep the reply short: what you \
                 looked for and which one you would pick, without repeating the cards' details. \
                 Products still go in show_products.{}",
                if message.origin == (DeviceKind::Phone {}) {
                    " For a single place the user will go to, open_maps is still right."
                } else {
                    ""
                }
            );
        }

        if let Some(line) = apps_line(apps) {
            let _ = writeln!(ctx, "{line}");
        }

        if bot.is_none()
            && let Ok(bots) = user.list_bots().await
        {
            let enabled: Vec<_> = bots.into_iter().filter(|b| b.enabled).collect();
            if !enabled.is_empty() {
                let _ = writeln!(ctx, "Custom bots available via call_bot:");
                for item in enabled {
                    let desc = item.description.trim();
                    if desc.is_empty() {
                        let _ = writeln!(ctx, "- {}", item.name);
                    } else {
                        let _ = writeln!(ctx, "- {}: {desc}", item.name);
                    }
                }
            }
        }

        if let Some(label) = message.scheduled.as_deref() {
            let _ = writeln!(ctx, "{}", cron::scheduled_context(label));
        }

        if let Some(woken) = &message.woken {
            let _ = writeln!(ctx, "{}", wake::woken_context(woken));
        }
        // Ends in a blank line, which is where `last_block` stops reading.
        match self.store.visible_skills(&user.skill_owner()).await {
            Ok(owned) => {
                if let Some(index) = skills::index(INDEX_HEADER, &owned)
                    && last_block(chat, INDEX_HEADER) != Some(index.as_str())
                {
                    let _ = writeln!(ctx, "{index}\n");
                }
            }
            Err(error) => log::warn!("unable to list skills: {error}; user={user}"),
        }

        // Last, so the profile a chat got runs to the end of its message.
        let use_memory = bot.is_none_or(|b| b.has_builtin(BotTool::Memory));

        if use_memory {
            match user.memory_profile().await {
                Ok(Some(profile)) if last_profile(chat) != Some(profile.as_str()) => {
                    let _ = writeln!(ctx, "{profile}");
                }
                Ok(_) => {}
                Err(error) => {
                    log::warn!("unable to build the memory profile: {error}; user={user}")
                }
            }
        }

        (!ctx.is_empty()).then_some(ctx)
    }
}

/// The block starting at `header` that the chat's context last carried, up to the next blank line.
fn last_block<'a>(chat: &'a Conversation, header: &str) -> Option<&'a str> {
    chat.entries()
        .iter()
        .rev()
        .find_map(|entry| match &entry.kind {
            EntryKind::Developer { content, .. } => content.find(header).map(|at| {
                let index = &content[at..];
                index
                    .find("\n\n")
                    .map_or(index, |end| &index[..end])
                    .trim_end()
            }),
            _ => None,
        })
}

/// The memory profile the chat's context last carried.
fn last_profile(chat: &Conversation) -> Option<&str> {
    chat.entries()
        .iter()
        .rev()
        .find_map(|entry| match &entry.kind {
            EntryKind::Developer { content, .. } => content
                .find(PROFILE_HEADER)
                .map(|at| content[at..].trim_end()),
            _ => None,
        })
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

/// For a message said in live mode, where everything written is read aloud.
const LIVE: &str = "This is a live conversation: your text streams to the user as you \
    write it, so write only the answer, in the user's language. Never narrate: no sentence \
    before or between tool calls, no \"Let me check\", no report of each step. Keep the \
    answer to one line, at most two short sentences.";

#[cfg(test)]
#[path = "../tests/app_context.rs"]
mod tests;
