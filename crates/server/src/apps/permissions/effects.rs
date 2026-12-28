//! What a call that labels or moves mail does, in plain words, for its card's title:
//! "Archive 2 emails" rather than "batch modify messages".

use super::records::named_count;
use flashmind::types::ToolCall;
use serde_json::Value;
use std::{borrow::Cow, collections::HashMap};

/// The Gmail read that names every label, made when a card has a label it cannot name.
pub(super) const LIST_LABELS: &str = "GMAIL_LIST_LABELS";

/// Names of Gmail labels and Outlook folders by ID, from results the chat has or a read.
#[derive(Debug, Default)]
pub(crate) struct FolderNames(HashMap<String, String>);

impl FolderNames {
    /// The names `results` give, newest first, so a newer name wins.
    pub(super) fn from_results(results: &[Value]) -> Self {
        let mut names = Self::default();
        names.extend(results);
        names
    }

    pub(super) fn extend(&mut self, results: &[Value]) {
        for result in results {
            collect_names(result, &mut self.0);
        }
    }

    fn get(&self, id: &str) -> Option<&str> {
        self.0.get(id).map(String::as_str)
    }

    /// The folder `named` is, given its ID or its name.
    fn folder(&self, named: &str) -> Option<&str> {
        self.get(named).or_else(|| {
            self.0
                .values()
                .map(String::as_str)
                .find(|name| name.eq_ignore_ascii_case(named))
        })
    }
}

/// Every object in `value` with an `id` and a `name` or `displayName`.
fn collect_names(value: &Value, names: &mut HashMap<String, String>) {
    match value {
        Value::Object(map) => {
            let id = map.get("id").and_then(Value::as_str);
            let name = ["name", "displayName"]
                .iter()
                .find_map(|key| map.get(*key)?.as_str())
                .map(str::trim);

            if let (Some(id), Some(name)) = (id, name)
                && !name.is_empty()
            {
                names
                    .entry(id.to_owned())
                    .or_insert_with(|| name.to_owned());
            }

            map.values().for_each(|value| collect_names(value, names));
        }
        Value::Array(items) => items.iter().for_each(|value| collect_names(value, names)),
        _ => {}
    }
}

/// How a tool says what it does to mail.
enum MailTool {
    /// Gmail's labels to add and take off, by argument name.
    Labels {
        add: &'static str,
        remove: &'static str,
    },
    /// Outlook's folder to move to.
    Move,
    /// Outlook's importance and read state.
    Update,
    /// Fastmail's archive.
    Archive,
    /// Fastmail's delete.
    Delete,
    /// Fastmail's update, when it names a folder to move to.
    Refile,
}

impl MailTool {
    /// The arguments besides [`SAID`] that this tool's title says.
    fn said(&self) -> &'static [&'static str] {
        match self {
            MailTool::Labels { .. } | MailTool::Move => &[],
            MailTool::Update => &["importance", "is_read"],
            MailTool::Archive | MailTool::Delete => &["ids"],
            MailTool::Refile => &["ids", "folder"],
        }
    }
}

fn mail_tool(tool: &str) -> Option<MailTool> {
    match tool.to_ascii_uppercase().as_str() {
        "GMAIL_BATCH_MODIFY_MESSAGES" => Some(MailTool::Labels {
            add: "addLabelIds",
            remove: "removeLabelIds",
        }),
        "GMAIL_ADD_LABEL_TO_EMAIL" => Some(MailTool::Labels {
            add: "add_label_ids",
            remove: "remove_label_ids",
        }),
        "OUTLOOK_MOVE_MESSAGE" | "OUTLOOK_BATCH_MOVE_MESSAGES" => Some(MailTool::Move),
        "OUTLOOK_UPDATE_EMAIL" => Some(MailTool::Update),
        "FASTMAIL_ARCHIVE_EMAIL" => Some(MailTool::Archive),
        "FASTMAIL_DELETE_EMAIL" => Some(MailTool::Delete),
        "FASTMAIL_UPDATE_EMAIL" => Some(MailTool::Refile),
        _ => None,
    }
}

/// Arguments a plain title says, which its card leaves out.
const SAID: &[&str] = &[
    "messageIds",
    "message_id",
    "message_ids",
    "addLabelIds",
    "removeLabelIds",
    "add_label_ids",
    "remove_label_ids",
    "destination_id",
    "response_detail",
];

/// Arguments that name the account, left out when they say the user's own.
const ACCOUNT: &[&str] = &["userId", "user_id"];

/// One thing a call does to the mail it names, in the order a title says them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Change {
    /// Fastmail's delete, which may bin the mail or remove it for good.
    Delete,
    Trash,
    Spam,
    Archive,
    ToInbox,
    OutOfTrash,
    NotSpam,
    /// To an Outlook or Fastmail folder, by the name the title gives it.
    MoveTo(String),
    /// To a folder the title cannot name, which the card's fields show instead.
    Elsewhere,
    ToCategory(&'static str),
    OutOfCategory(&'static str),
    Read,
    Unread,
    Star,
    Unstar,
    Important,
    NotImportant,
    /// The user's own labels, by name.
    Label(Vec<String>),
    Unlabel(Vec<String>),
}

impl Change {
    /// The verb before the mail and what follows it: ("Move", " to Trash").
    fn parts(&self) -> (String, String) {
        let pair = |verb: &str, tail: &str| (verb.to_owned(), tail.to_owned());

        match self {
            Change::Delete => pair("Delete", ""),
            Change::Trash => pair("Move", " to Trash"),
            Change::Spam => pair("Mark", " as spam"),
            Change::Archive => pair("Archive", ""),
            Change::ToInbox => pair("Move", " to the inbox"),
            Change::OutOfTrash => pair("Move", " out of Trash"),
            Change::NotSpam => pair("Mark", " as not spam"),
            Change::MoveTo(folder) => pair("Move", &format!(" to {folder}")),
            Change::Elsewhere => pair("Move", " to another folder"),
            Change::ToCategory(tab) => pair("Move", &format!(" to {tab}")),
            Change::OutOfCategory(tab) => pair("Move", &format!(" out of {tab}")),
            Change::Read => pair("Mark", " as read"),
            Change::Unread => pair("Mark", " as unread"),
            Change::Star => pair("Star", ""),
            Change::Unstar => pair("Unstar", ""),
            Change::Important => pair("Mark", " as important"),
            Change::NotImportant => pair("Mark", " as not important"),
            Change::Label(names) => pair("Label", &format!(" {}", quoted(names))),
            Change::Unlabel(names) => {
                let noun = if names.len() == 1 { "label" } else { "labels" };
                pair(&format!("Remove {noun} {} from", quoted(names)), "")
            }
        }
    }

    /// A user label's change, which names the mail itself rather than joining the others.
    fn is_label(&self) -> bool {
        matches!(self, Change::Label(_) | Change::Unlabel(_))
    }
}

/// What a call, or several calls of one tool, does to how many emails.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MailEffect {
    changes: Vec<Change>,
    count: usize,
}

impl MailEffect {
    /// "Archive and mark as read 2 emails", "Move this email to Trash".
    pub(super) fn title(&self) -> String {
        let (object, pronoun) = match self.count {
            1 => ("this email".to_owned(), "it"),
            count => (format!("{count} emails"), "them"),
        };
        let (labels, plain): (Vec<&Change>, Vec<&Change>) =
            self.changes.iter().partition(|change| change.is_label());
        let mut phrases = Vec::new();

        match plain.as_slice() {
            [] => {}
            [one] => {
                let (verb, tail) = one.parts();
                phrases.push(format!("{verb} {object}{tail}"));
            }
            many => {
                let joined: Vec<String> = many
                    .iter()
                    .map(|change| {
                        let (verb, tail) = change.parts();
                        format!("{verb}{tail}")
                    })
                    .collect();
                phrases.push(format!("{} {object}", join(&joined)));
            }
        }

        for change in labels {
            let (verb, tail) = change.parts();
            let target = if phrases.is_empty() {
                object.as_str()
            } else {
                pronoun
            };
            phrases.push(format!("{verb} {target}{tail}"));
        }

        join(&phrases)
    }
}

/// "a", "a and b", "a, b and c", each after the first starting lower case.
fn join(phrases: &[String]) -> String {
    let phrases: Vec<String> = phrases
        .iter()
        .enumerate()
        .map(|(at, phrase)| {
            if at == 0 {
                phrase.clone()
            } else {
                lower_first(phrase)
            }
        })
        .collect();

    match phrases.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();

    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// "'Taxes'", "'Taxes' and 'Receipts'".
fn quoted(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|name| format!("'{name}'")).collect();
    join(&names)
}

/// What a call of `tool` with `args` does to mail; `None` for another tool, or when it does
/// something a title cannot say, such as add a label it cannot name.
pub(super) fn mail_effect(tool: &str, args: &Value, names: &FolderNames) -> Option<MailEffect> {
    let changes = match mail_tool(tool)? {
        MailTool::Labels { add, remove } => {
            label_changes(&labels(args, add), &labels(args, remove), names)?
        }
        MailTool::Move => vec![move_change(args.get("destination_id")?.as_str()?, names)?],
        MailTool::Update => update_changes(args)?,
        MailTool::Archive => vec![Change::Archive],
        MailTool::Delete => vec![Change::Delete],
        MailTool::Refile => vec![refile_change(args.get("folder")?.as_str()?, names)],
    };
    let count = named_count(args).unwrap_or(1);

    (count > 0).then_some(MailEffect { changes, count })
}

/// What several calls of one tool do, when each does the same to its own emails.
pub(super) fn group_effect(group: &[&ToolCall], names: &FolderNames) -> Option<MailEffect> {
    let mut effects = group
        .iter()
        .map(|call| mail_effect(&call.name, &call.arguments, names));
    let first = effects.next()??;
    let mut count = first.count;

    for effect in effects {
        let effect = effect?;

        if effect.changes != first.changes {
            return None;
        }

        count += effect.count;
    }

    Some(MailEffect {
        changes: first.changes,
        count,
    })
}

/// `args` without what its card's title says, when the title says it.
pub(super) fn unsaid<'a>(tool: &str, args: &'a Value, names: &FolderNames) -> Cow<'a, Value> {
    let Value::Object(map) = args else {
        return Cow::Borrowed(args);
    };

    let (Some(kind), Some(effect)) = (mail_tool(tool), mail_effect(tool, args, names)) else {
        return Cow::Borrowed(args);
    };
    let unnamed = effect.changes.contains(&Change::Elsewhere);

    let left = map
        .iter()
        .filter(|(key, value)| {
            let said = SAID.contains(&key.as_str()) || kind.said().contains(&key.as_str());
            (!said || (unnamed && key.as_str() == "folder"))
                && !(ACCOUNT.contains(&key.as_str()) && value.as_str() == Some("me"))
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Cow::Owned(Value::Object(left))
}

/// Whether a Gmail call names a label of the user's that `names` does not have, so a read of
/// the labels could name it.
pub(super) fn needs_labels(tool: &str, args: &Value, names: &FolderNames) -> bool {
    let Some(MailTool::Labels { add, remove }) = mail_tool(tool) else {
        return false;
    };
    labels(args, add)
        .into_iter()
        .chain(labels(args, remove))
        .any(|label| system_label(label).is_none() && names.get(label).is_none())
}

/// The labels the list argument `key` names.
fn labels<'a>(args: &'a Value, key: &str) -> Vec<&'a str> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|labels| {
            labels
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|label| !label.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// A label Gmail has for every account, as (what adding it does, what taking it off does).
fn system_label(label: &str) -> Option<(Change, Change)> {
    let tab = |name| Some((Change::ToCategory(name), Change::OutOfCategory(name)));

    match label.to_ascii_uppercase().as_str() {
        "INBOX" => Some((Change::ToInbox, Change::Archive)),
        "TRASH" => Some((Change::Trash, Change::OutOfTrash)),
        "SPAM" => Some((Change::Spam, Change::NotSpam)),
        "UNREAD" => Some((Change::Unread, Change::Read)),
        "STARRED" => Some((Change::Star, Change::Unstar)),
        "IMPORTANT" => Some((Change::Important, Change::NotImportant)),
        "CATEGORY_PERSONAL" => tab("Primary"),
        "CATEGORY_SOCIAL" => tab("Social"),
        "CATEGORY_PROMOTIONS" => tab("Promotions"),
        "CATEGORY_UPDATES" => tab("Updates"),
        "CATEGORY_FORUMS" => tab("Forums"),
        _ => None,
    }
}

/// What adding `add` and taking off `remove` does, or `None` when a label has no name.
fn label_changes(add: &[&str], remove: &[&str], names: &FolderNames) -> Option<Vec<Change>> {
    let mut changes = Vec::new();
    let mut labelled = Vec::new();
    let mut unlabelled = Vec::new();

    for (list, adds) in [(add, true), (remove, false)] {
        for &label in list {
            match system_label(label) {
                Some((added, _)) if adds => changes.push(added),
                Some((_, removed)) => changes.push(removed),
                None if adds => labelled.push(names.get(label)?.to_owned()),
                None => unlabelled.push(names.get(label)?.to_owned()),
            }
        }
    }

    // Binning or reporting mail takes it out of the inbox, and putting it back takes it
    // out of the bin, so the title need not say so.
    if changes.contains(&Change::Trash) || changes.contains(&Change::Spam) {
        changes.retain(|change| *change != Change::Archive);
    }

    if changes.contains(&Change::ToInbox) {
        changes.retain(|change| *change != Change::OutOfTrash);
    }

    if !labelled.is_empty() {
        changes.push(Change::Label(labelled));
    }

    if !unlabelled.is_empty() {
        changes.push(Change::Unlabel(unlabelled));
    }

    changes.sort();
    changes.dedup();
    (!changes.is_empty()).then_some(changes)
}

/// What an Outlook update does, or `None` when it sets anything besides importance and read
/// state, such as a draft's text, or a level a title has no words for.
fn update_changes(args: &Value) -> Option<Vec<Change>> {
    const TITLED: &[&str] = &["message_id", "importance", "is_read"];
    let mut changes = Vec::new();

    let only_titled = args.as_object()?.iter().all(|(key, value)| {
        let key = key.as_str();
        value.is_null() || TITLED.contains(&key) || ACCOUNT.contains(&key)
    });

    if !only_titled {
        return None;
    }

    match args.get("is_read") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(true)) => changes.push(Change::Read),
        Some(Value::Bool(false)) => changes.push(Change::Unread),
        Some(_) => return None,
    }

    match args.get("importance") {
        None | Some(Value::Null) => {}
        Some(Value::String(level)) if level.eq_ignore_ascii_case("high") => {
            changes.push(Change::Important);
        }
        Some(Value::String(level)) if level.eq_ignore_ascii_case("normal") => {
            changes.push(Change::NotImportant);
        }
        Some(_) => return None,
    }

    (!changes.is_empty()).then_some(changes)
}

/// Where an Outlook move goes: a folder every mailbox has, or one `names` names.
fn move_change(destination: &str, names: &FolderNames) -> Option<Change> {
    let destination = destination.trim();
    let known = |name: &str| Some(Change::MoveTo(name.to_owned()));

    match destination.to_ascii_lowercase().as_str() {
        "archive" => Some(Change::Archive),
        "inbox" => Some(Change::ToInbox),
        "deleteditems" => known("Deleted Items"),
        "junkemail" => known("Junk Email"),
        "drafts" => known("Drafts"),
        "sentitems" => known("Sent Items"),
        _ => known(&format!("'{}'", names.get(destination)?)),
    }
}

/// Where a Fastmail update files mail: a folder every mailbox has, or one `names` names, by
/// its ID or its name.
fn refile_change(folder: &str, names: &FolderNames) -> Change {
    let folder = folder.trim();
    let named = names.folder(folder);

    match named.unwrap_or(folder).to_ascii_lowercase().as_str() {
        "archive" => Change::Archive,
        "inbox" => Change::ToInbox,
        "trash" => Change::Trash,
        "spam" | "junk" => Change::Spam,
        "drafts" => Change::MoveTo("Drafts".to_owned()),
        "sent" => Change::MoveTo("Sent".to_owned()),
        _ => named.map_or(Change::Elsewhere, |name| {
            Change::MoveTo(format!("'{name}'"))
        }),
    }
}
