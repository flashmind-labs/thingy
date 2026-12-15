//! What live mode says Thingy is doing while a connected app's tool runs: a
//! short line such as "Checking your Outlook inbox", never the call itself.
//! The server describes a Composio call as `[composio:outlook]
//! outlook_query_emails (folder="inbox", top=10)`, arguments and all.

use super::rows::app_of;

/// A tool step as live mode shows it: its line, and the app whose logo goes
/// beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub label: String,
    pub app: Option<String>,
}

/// The step for tool `name`, which the server described as `description`.
/// A connected app's tool gets a line of its own; any other keeps the
/// server's words.
pub fn step(name: &str, description: &str) -> Step {
    let (app, tool) = match composio(description) {
        Some((app, tool)) => (Some(app.to_owned()), tool),
        None => (app_of(name), name),
    };
    let Some(app) = app else {
        return Step {
            label: description.to_owned(),
            app: None,
        };
    };

    Step {
        label: line(&app, tool),
        app: Some(app),
    }
}

/// The app and the tool in a Composio call's description.
fn composio(description: &str) -> Option<(&str, &str)> {
    let rest = description.strip_prefix("[composio:")?;
    let (app, rest) = rest.split_once(']')?;
    let tool = rest.split_whitespace().next()?;
    (!app.is_empty()).then_some((app, tool))
}

/// What a step does, read from the verb in its tool's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verb {
    Check,
    Search,
    Send,
    Reply,
    Create,
    Update,
    Delete,
}

impl Verb {
    fn of(word: &str) -> Option<Self> {
        Some(match word {
            "list" | "query" | "fetch" | "get" | "read" | "check" | "retrieve" | "view" => {
                Self::Check
            }
            "search" | "find" | "lookup" => Self::Search,
            "send" | "post" | "forward" | "share" => Self::Send,
            "reply" | "respond" => Self::Reply,
            "create" | "add" | "insert" | "new" | "draft" | "schedule" | "upload" => Self::Create,
            "update" | "patch" | "edit" | "modify" | "move" | "rename" | "mark" | "label" => {
                Self::Update
            }
            "delete" | "remove" | "trash" | "cancel" | "archive" => Self::Delete,
            _ => return None,
        })
    }
}

/// Words that end what a tool works on: `message` in
/// `fetch_message_by_message_id`.
const AFTER_OBJECT: [&str; 7] = ["by", "with", "for", "from", "to", "in", "on"];

/// The line for `app`'s tool `tool`, such as `outlook_query_emails`.
fn line(app: &str, tool: &str) -> String {
    let name = app_name(app);
    let tool = tool.to_ascii_lowercase();
    let words: Vec<&str> = tool
        .split('_')
        .filter(|w| !w.is_empty())
        .skip_while(|w| *w == app)
        .collect();
    let found = words
        .iter()
        .enumerate()
        .find_map(|(i, w)| Verb::of(w).map(|v| (i, v)));
    let Some((at, verb)) = found else {
        return format!("Using {name}");
    };
    let object: Vec<&str> = words
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != at)
        .map(|(_, w)| *w)
        .take_while(|w| !AFTER_OBJECT.contains(w))
        .collect();
    let object = object.join(" ");

    if object.is_empty() {
        return match verb {
            Verb::Search => format!("Searching {name}"),
            Verb::Check => format!("Checking {name}"),
            Verb::Reply => format!("Replying in {name}"),
            _ => format!("Using {name}"),
        };
    }

    let many = plural(&object);
    let one = format!("{} {object}", article(&object));

    match verb {
        // "Checking your Google Calendar", not "your Google Calendar calendar".
        Verb::Check if many => match place(&object) {
            Some(place) if name.to_lowercase().ends_with(place) => format!("Checking your {name}"),
            Some(place) => format!("Checking your {name} {place}"),
            None => format!("Checking your {name} {object}"),
        },
        Verb::Check if readable(&object) => format!("Reading {one}"),
        Verb::Check => format!("Checking {name}"),
        Verb::Search if many => format!("Searching {name} for {object}"),
        Verb::Search => format!("Searching {name}"),
        Verb::Send => format!("Sending {one}"),
        Verb::Reply => format!("Replying in {name}"),
        Verb::Create => format!("Creating {one} in {name}"),
        Verb::Update => format!("Updating {} in {name}", if many { object } else { one }),
        Verb::Delete => format!("Deleting {} in {name}", if many { object } else { one }),
    }
}

/// Where things of kind `object` live in an app, for "Checking your Outlook
/// inbox" rather than "emails".
fn place(object: &str) -> Option<&'static str> {
    let last = object.rsplit(' ').next().unwrap_or(object);
    match last {
        "emails" | "messages" | "mails" | "threads" | "mailboxes" => Some("inbox"),
        "events" | "calendars" => Some("calendar"),
        _ => None,
    }
}

/// Whether one `object` is something to read, such as an email, rather
/// than a setting or a profile.
fn readable(object: &str) -> bool {
    let last = object.rsplit(' ').next().unwrap_or(object);
    matches!(
        last,
        "email"
            | "message"
            | "mail"
            | "thread"
            | "event"
            | "file"
            | "document"
            | "doc"
            | "issue"
            | "note"
            | "page"
            | "task"
            | "draft"
    )
}

fn plural(object: &str) -> bool {
    object.ends_with('s') && !object.ends_with("ss")
}

fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// How the user knows app `slug`: "Google Calendar" for `googlecalendar`.
fn app_name(slug: &str) -> String {
    let known = match slug {
        "gmail" => "Gmail",
        "outlook" => "Outlook",
        "googlecalendar" => "Google Calendar",
        "googledrive" => "Google Drive",
        "googledocs" => "Google Docs",
        "googlesheets" => "Google Sheets",
        "googletasks" => "Google Tasks",
        "googlemeet" => "Google Meet",
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "hubspot" => "HubSpot",
        "linkedin" => "LinkedIn",
        "youtube" => "YouTube",
        "clickup" => "ClickUp",
        "onedrive" => "OneDrive",
        "whatsapp" => "WhatsApp",
        "microsoft_teams" | "microsoftteams" => "Microsoft Teams",
        _ => {
            let mut chars = slug.chars();
            return match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            };
        }
    };
    known.to_owned()
}

#[cfg(test)]
#[path = "../tests/voice_steps.rs"]
mod tests;
