//! What an approval card shows: the call's fields and the records its IDs name.

use super::{
    MAX_FIELDS, MAX_RECORDS, MAX_VALUE_CHARS, ToolApp, ToolSlug, capitalize,
    effects::{FolderNames, group_effect, mail_effect, unsaid},
    is_listed,
};
use crate::{
    account::user::User,
    protocol::{ApprovalField, EmailRef, MailApp},
};
use anyhow::Result;
use flashmind::{
    core::{Conversation, EntryKind},
    tools::composio::ExecuteResponse,
    types::ToolCall,
};
use futures::{StreamExt, stream};
use serde_json::{Map, Value};
use std::collections::HashSet;
use strum::Display;
use url::Url;

/// What an acting call can cost beyond a change the user can undo, said first on its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
pub(crate) enum Risk {
    #[strum(serialize = "Goes to other people and cannot be taken back")]
    Sends,
    #[strum(serialize = "Deletes or moves to the bin")]
    Deletes,
    #[strum(serialize = "Thingy does not know this tool, so it may change or delete things")]
    Unknown,
    #[strum(serialize = "Its server says this tool can delete or overwrite things")]
    Destroys,
}

/// The tools whose calls reach other people.
pub(super) const SENDS: &[&str] = &[
    "GMAIL_SEND_EMAIL",
    "GMAIL_REPLY_TO_THREAD",
    "OUTLOOK_SEND_EMAIL",
    "OUTLOOK_REPLY_EMAIL",
    "OUTLOOK_ACCEPT_EVENT",
    "OUTLOOK_DECLINE_EVENT",
    "MICROSOFT_TEAMS_TEAMS_POST_CHAT_MESSAGE",
    "SLACK_SEND_MESSAGE",
    "FASTMAIL_SEND_EMAIL",
    "FASTMAIL_RSVP_EVENT",
];

/// The tools whose calls delete.
pub(super) const DELETES: &[&str] = &[
    "GMAIL_MOVE_TO_TRASH",
    "GOOGLECALENDAR_DELETE_EVENT",
    "OUTLOOK_DELETE_CALENDAR_EVENT",
    "FASTMAIL_DELETE_EMAIL",
    "FASTMAIL_DELETE_EVENT",
    "FASTMAIL_DELETE_CONTACT",
];

/// The tools that delete only when an argument names the bin or junk, such as Gmail's `TRASH` label.
pub(super) const MOVES: &[&str] = &[
    "GMAIL_BATCH_MODIFY_MESSAGES",
    "OUTLOOK_MOVE_MESSAGE",
    "OUTLOOK_BATCH_MOVE_MESSAGES",
    "FASTMAIL_UPDATE_EMAIL",
];

/// What a call of `tool` with `args` risks; `None` for a change the user can undo.
pub(super) fn risk(app: &ToolApp, tool: &ToolSlug, args: &Value) -> Option<Risk> {
    let slug = tool.as_ref();

    match app {
        ToolApp::Mac => None,
        ToolApp::Added {
            destructive: true, ..
        } => Some(Risk::Destroys),
        ToolApp::Added { .. } => Some(Risk::Unknown),
        ToolApp::Catalog(app) if !is_listed(app, tool) => Some(Risk::Unknown),
        ToolApp::Catalog(_) if SENDS.contains(&slug) => Some(Risk::Sends),
        ToolApp::Catalog(_) if DELETES.contains(&slug) => Some(Risk::Deletes),
        ToolApp::Catalog(_) if MOVES.contains(&slug) && names_bin(args) => Some(Risk::Deletes),
        ToolApp::Catalog(_) => None,
    }
}

/// The card's first line for a call that sends, deletes or is unknown.
pub(super) fn warning(app: &ToolApp, tool: &ToolSlug, args: &Value) -> Option<ApprovalField> {
    risk(app, tool, args).map(|risk| ApprovalField {
        label: "Warning".to_owned(),
        value: risk.to_string(),
        item: None,
        email: None,
    })
}

/// Whether a change to mail files it elsewhere, rather than only flagging or labelling it:
/// Fastmail's `folder`, a bin or junk label, or taking Gmail's `INBOX` label off, which archives.
/// Arguments it cannot read count as a move.
pub(super) fn moves_mail(args: &Value) -> bool {
    let Some(named) = args.as_object() else {
        return true;
    };
    let to_folder = named.get("folder").is_some_and(|folder| !folder.is_null());
    let archives = named.iter().any(|(key, value)| {
        key.to_lowercase().contains("remove")
            && value.as_array().is_some_and(|labels| {
                labels
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|label| label.trim().eq_ignore_ascii_case("INBOX"))
            })
    });

    to_folder || archives || names_bin(args)
}

/// Whether a text argument, or an item of a list, names a bin or junk folder.
fn names_bin(args: &Value) -> bool {
    const BINS: &[&str] = &[
        "trash",
        "bin",
        "deleteditems",
        "deleted items",
        "junk",
        "junkemail",
        "spam",
    ];
    let is_bin = |value: &Value| {
        value
            .as_str()
            .is_some_and(|text| BINS.contains(&text.trim().to_lowercase().as_str()))
    };
    args.as_object().is_some_and(|args| {
        args.values().any(|value| match value {
            Value::Array(items) => items.iter().any(is_bin),
            other => is_bin(other),
        })
    })
}

pub(super) fn find_call<'a>(call_id: &str, conversation: &'a Conversation) -> Option<&'a ToolCall> {
    conversation
        .entries()
        .iter()
        .rev()
        .find_map(|entry| match &entry.kind {
            EntryKind::Assistant {
                tool_calls: Some(calls),
                ..
            } => calls.iter().find(|call| call.id == call_id),
            _ => None,
        })
}

/// The fields of a record that tell the user which one it is.
pub(super) const RECORD_KEYS: &[(&str, &str)] = &[
    ("subject", "Subject"),
    ("title", "Title"),
    ("summary", "Title"),
    ("content", "Task"),
    ("name", "Name"),
    ("from", "From"),
    ("sender", "From"),
];

pub(super) fn records(call: &ToolCall, conversation: &Conversation) -> Vec<ApprovalField> {
    if record_ids(&call.arguments).is_empty() {
        return Vec::new();
    }

    known_records(call, &chat_results(conversation))
}

/// The earlier tool results of `conversation` as JSON, newest first.
pub(super) fn chat_results(conversation: &Conversation) -> Vec<Value> {
    conversation
        .entries()
        .iter()
        .rev()
        .filter_map(|entry| match &entry.kind {
            EntryKind::Tool { output, .. } => parse_output(output),
            _ => None,
        })
        .collect()
}

/// How to read back what `call` names, when an app's own tool can: by its entry in
/// [`LOOKUPS`], else as the emails it names, for a mailbox tool with no entry.
pub(super) fn lookup_for(call: &ToolCall) -> Option<&'static Lookup> {
    let tool = ToolSlug::new(&call.name);
    let tool = tool.as_ref();

    LOOKUPS
        .iter()
        .find(|lookup| lookup.tools.contains(&tool))
        .or_else(|| {
            MAIL_LOOKUPS
                .iter()
                .find(|(app, _)| tool.starts_with(app))
                .map(|(_, lookup)| lookup)
                .filter(|lookup| !read_args(lookup, &call.arguments).is_empty())
        })
}

/// The records `call` names that `known` results have, each with the email it is when it is
/// one, then how many more it names.
pub(super) fn known_records(call: &ToolCall, known: &[Value]) -> Vec<ApprovalField> {
    let lookup = lookup_for(call);
    // A call can also name a folder or an attachment, which is no email to open.
    let reads = lookup.map_or_else(Vec::new, |lookup| read_args(lookup, &call.arguments));
    let read_ids: HashSet<&str> = lookup
        .into_iter()
        .flat_map(|lookup| reads.iter().filter_map(|args| read_id(lookup, args)))
        .collect();
    let found: Vec<(&str, &Value)> = record_ids(&call.arguments)
        .into_iter()
        .filter_map(|id| Some((id, known.iter().find_map(|result| find_record(result, id))?)))
        .take(MAX_RECORDS)
        .collect();
    let mut shown: Vec<ApprovalField> = found
        .iter()
        .zip(1..)
        .flat_map(|((id, record), item)| {
            let email = lookup
                .filter(|_| read_ids.contains(id))
                .and_then(|lookup| email_ref(lookup, call, (*id).to_owned()));
            let fields = record_fields(record, call)
                .into_iter()
                .map(move |field| ApprovalField {
                    email: email.clone(),
                    ..field
                })
                .collect();
            in_item(fields, item)
        })
        .collect();
    shown.extend(rest(&call.arguments, found.len()));
    shown
}

/// The card of several calls of one tool that one answer covers: a warning when one of them
/// has one, then each call as an item, named by `named`, its records, where those were found,
/// and the arguments the card's title does not say.
pub(super) fn group_fields(
    app: &ToolApp,
    group: &[&ToolCall],
    named: Vec<Vec<ApprovalField>>,
    names: &FolderNames,
) -> Vec<ApprovalField> {
    let mut shown: Vec<ApprovalField> = group
        .iter()
        .find_map(|call| warning(app, &ToolSlug::new(&call.name), &call.arguments))
        .into_iter()
        .collect();
    let said = group_effect(group, names).is_some();

    for ((call, mut about), item) in group.iter().zip(named).zip(1..) {
        // With no record found to tell it by, an item shows the start of the ID it names.
        if about.is_empty() {
            about = id_fields(&call.arguments);
        }

        // When the calls do different things to mail, each says its own.
        if !said && let Some(effect) = mail_effect(&call.name, &call.arguments, names) {
            about.push(ApprovalField {
                label: "Action".to_owned(),
                value: effect.title(),
                item: None,
                email: None,
            });
        }

        about.extend(fields(&unsaid(&call.name, &call.arguments, names)));
        shown.extend(in_item(about, item));
    }

    shown
}

/// The records each call of `group` names, from earlier results in `conversation`.
pub(super) fn group_records(
    group: &[&ToolCall],
    conversation: &Conversation,
) -> Vec<Vec<ApprovalField>> {
    group
        .iter()
        .map(|call| records(call, conversation))
        .collect()
}

/// What each call of `group` names: from `known` results, else read back, a few calls at a
/// time and kept in order.
pub(super) async fn group_items(
    user: &User,
    group: &[&ToolCall],
    known: &[Value],
) -> Vec<Vec<ApprovalField>> {
    // Made before they stream, so the stream holds no closure over borrows and stays `Send`.
    let reads: Vec<_> = group
        .iter()
        .map(|call| describe_items(user, call, known))
        .collect();
    stream::iter(reads).buffered(READS_AT_ONCE).collect().await
}

/// The IDs `args` names, cut short, for a record nothing else describes.
fn id_fields(args: &Value) -> Vec<ApprovalField> {
    const ID_CHARS: usize = 24;
    let Value::Object(args) = args else {
        return Vec::new();
    };
    args.iter()
        .filter(|(key, _)| is_id(key))
        .filter_map(|(key, value)| {
            Some(ApprovalField {
                label: field_label(key),
                value: shorten(value.as_str()?.trim(), ID_CHARS),
                item: None,
                email: None,
            })
        })
        .filter(|field| !field.value.is_empty())
        .collect()
}

/// `fields` as the fields of the card's `item`th item.
fn in_item(fields: Vec<ApprovalField>, item: u32) -> impl Iterator<Item = ApprovalField> {
    fields.into_iter().map(move |field| ApprovalField {
        item: Some(item),
        ..field
    })
}

/// Adds `more` to a card's `fields`, numbering its items after the ones the card has.
pub(crate) fn append_fields(fields: &mut Vec<ApprovalField>, more: Vec<ApprovalField>) {
    let after = fields
        .iter()
        .filter_map(|field| field.item)
        .max()
        .unwrap_or(0);
    fields.extend(more.into_iter().map(|field| ApprovalField {
        item: field.item.map(|item| item.saturating_add(after)),
        ..field
    }));
}

/// How many records a call names in its longest list of IDs, as when a batch moves 20 emails.
pub(crate) fn named_count(args: &Value) -> Option<usize> {
    args.as_object()?
        .iter()
        .filter(|(key, _)| is_id(key))
        .filter_map(|(_, value)| value.as_array())
        .map(Vec::len)
        .max()
}

/// "37 more" after the records a batch names, when the card lists only `listed` of them.
fn rest(args: &Value, listed: usize) -> Option<ApprovalField> {
    let named = named_count(args)?;
    (listed > 0 && named > listed).then(|| ApprovalField {
        label: "And".to_owned(),
        value: format!("{} more", named - listed),
        item: None,
        email: None,
    })
}

/// Most records a card reads for one call.
pub(super) const MAX_FETCHED: usize = MAX_RECORDS;

/// How to read what an acting call names, for a call that only gives IDs.
pub(super) struct Lookup {
    /// The acting tools, as rules name them.
    pub(super) tools: &'static [&'static str],
    /// The tool that reads one record, Fastmail's by their MCP name.
    read: &'static str,
    /// Arguments carried from the call to the read, as (call's, read's); lists are read per item.
    args: &'static [(&'static str, &'static str)],
}

/// Every acting tool that names a record a tool can read back.
pub(super) const LOOKUPS: &[Lookup] = &[
    Lookup {
        tools: &[
            "FASTMAIL_DELETE_EMAIL",
            "FASTMAIL_ARCHIVE_EMAIL",
            "FASTMAIL_UPDATE_EMAIL",
        ],
        read: "read_email",
        args: &[("ids", "id")],
    },
    Lookup {
        tools: &["FASTMAIL_SEND_EMAIL"],
        read: "read_email",
        args: &[("emailId", "id")],
    },
    Lookup {
        tools: &["GMAIL_MOVE_TO_TRASH"],
        read: "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID",
        args: &[("message_id", "message_id")],
    },
    Lookup {
        tools: &["GMAIL_BATCH_MODIFY_MESSAGES"],
        read: "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID",
        args: &[("messageIds", "message_id")],
    },
    Lookup {
        tools: &["GMAIL_REPLY_TO_THREAD"],
        read: "GMAIL_FETCH_MESSAGE_BY_THREAD_ID",
        args: &[("thread_id", "thread_id")],
    },
    Lookup {
        tools: &["GOOGLECALENDAR_PATCH_EVENT", "GOOGLECALENDAR_DELETE_EVENT"],
        read: "GOOGLECALENDAR_EVENTS_GET",
        args: &[("event_id", "event_id"), ("calendar_id", "calendar_id")],
    },
    Lookup {
        tools: &[
            "OUTLOOK_REPLY_EMAIL",
            "OUTLOOK_UPDATE_EMAIL",
            "OUTLOOK_MOVE_MESSAGE",
        ],
        read: "OUTLOOK_GET_MESSAGE",
        args: &[("message_id", "message_id")],
    },
    Lookup {
        tools: &["OUTLOOK_BATCH_MOVE_MESSAGES"],
        read: "OUTLOOK_GET_MESSAGE",
        args: &[("message_ids", "message_id")],
    },
    Lookup {
        tools: &[
            "OUTLOOK_ACCEPT_EVENT",
            "OUTLOOK_DECLINE_EVENT",
            "OUTLOOK_UPDATE_CALENDAR_EVENT",
            "OUTLOOK_DELETE_CALENDAR_EVENT",
        ],
        read: "OUTLOOK_GET_EVENT",
        args: &[("event_id", "event_id")],
    },
    Lookup {
        tools: &["NOTION_UPDATE_PAGE"],
        read: "NOTION_RETRIEVE_PAGE",
        args: &[("page_id", "page_id")],
    },
    Lookup {
        tools: &["NOTION_ADD_MULTIPLE_PAGE_CONTENT"],
        read: "NOTION_RETRIEVE_PAGE",
        args: &[("parent_block_id", "page_id")],
    },
    Lookup {
        tools: &["ONE_DRIVE_MOVE_ITEM"],
        read: "ONE_DRIVE_GET_ITEM",
        args: &[("itemId", "item_id"), ("driveId", "drive_id")],
    },
    Lookup {
        tools: &["ONE_DRIVE_CREATE_LINK"],
        read: "ONE_DRIVE_GET_ITEM",
        args: &[("item_id", "item_id"), ("drive_id", "drive_id")],
    },
    Lookup {
        tools: &[
            "GITHUB_MARK_A_THREAD_AS_READ",
            "GITHUB_MARK_A_THREAD_AS_DONE",
        ],
        read: "GITHUB_GET_A_THREAD",
        args: &[("thread_id", "thread_id")],
    },
    Lookup {
        tools: &["GITHUB_CREATE_AN_ISSUE_COMMENT", "GITHUB_UPDATE_AN_ISSUE"],
        read: "GITHUB_GET_AN_ISSUE",
        args: &[
            ("owner", "owner"),
            ("repo", "repo"),
            ("issue_number", "issue_number"),
        ],
    },
];

/// How to read the emails named by a mailbox tool [`LOOKUPS`] does not have, by the start of
/// its name.
const MAIL_LOOKUPS: &[(&str, Lookup)] = &[
    (
        "OUTLOOK_",
        Lookup {
            tools: &[],
            read: "OUTLOOK_GET_MESSAGE",
            args: &[("message_id", "message_id"), ("message_ids", "message_id")],
        },
    ),
    (
        "GMAIL_",
        Lookup {
            tools: &[],
            read: "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID",
            args: &[
                ("message_id", "message_id"),
                ("messageIds", "message_id"),
                ("message_ids", "message_id"),
            ],
        },
    ),
];

/// What the records of `call_id` are, from earlier results or read back with the app's tool.
pub(crate) async fn describe_call(
    user: &User,
    call_id: &str,
    conversation: &Conversation,
) -> Vec<ApprovalField> {
    let Some(call) = find_call(call_id, conversation) else {
        return Vec::new();
    };

    describe_items(user, call, &chat_results(conversation)).await
}

/// What the records `call` names are, read back with the app's own tool.
pub(crate) async fn read_back(user: &User, call: &ToolCall) -> Vec<ApprovalField> {
    describe_items(user, call, &[]).await
}

/// Every record `call` names, in its order: from `known` results where one has it, else read
/// back with the app's own tool.
pub(super) async fn describe_items(
    user: &User,
    call: &ToolCall,
    known: &[Value],
) -> Vec<ApprovalField> {
    let Some(lookup) = lookup_for(call) else {
        return known_records(call, known);
    };
    // A Fastmail call reads back from the account it acts in.
    let account = call.arguments.get("account").and_then(Value::as_str);

    named_items(call, lookup, known, |args| {
        read_record(user, lookup.read, account, args)
    })
    .await
}

/// Most reads a card makes at once.
const READS_AT_ONCE: usize = 8;

/// Each record `call` names as an item: found in `known`, else read with `read`, a few at a
/// time and kept in order. One that cannot be read is still listed, by its ID.
pub(super) async fn named_items<F, Fut>(
    call: &ToolCall,
    lookup: &Lookup,
    known: &[Value],
    read: F,
) -> Vec<ApprovalField>
where
    F: Fn(Map<String, Value>) -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    let reads = read_args(lookup, &call.arguments);

    if reads.is_empty() {
        return known_records(call, known);
    }

    let read = &read;
    let reads: Vec<_> = reads
        .into_iter()
        .map(|args| async move {
            let id = read_id(lookup, &args).map(str::to_owned);
            let email = id.clone().and_then(|id| email_ref(lookup, call, id));
            let shown = named_fields(call, lookup, known, read, args, id.as_deref()).await;
            shown
                .into_iter()
                .map(|field| ApprovalField {
                    email: email.clone(),
                    ..field
                })
                .collect::<Vec<_>>()
        })
        .collect();
    // Made before they stream, so the stream holds no closure over borrows and stays `Send`.
    let described: Vec<Vec<ApprovalField>> =
        stream::iter(reads).buffered(READS_AT_ONCE).collect().await;
    let listed = described.len();
    let mut shown: Vec<ApprovalField> = described
        .into_iter()
        .zip(1..)
        .flat_map(|(fields, item)| in_item(fields, item))
        .collect();
    shown.extend(rest(&call.arguments, listed));
    shown
}

/// What tells the record `id` apart: found in `known`, else read with `read`, else that it
/// could not be read.
async fn named_fields<F, Fut>(
    call: &ToolCall,
    lookup: &Lookup,
    known: &[Value],
    read: &F,
    args: Map<String, Value>,
    id: Option<&str>,
) -> Vec<ApprovalField>
where
    F: Fn(Map<String, Value>) -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    let found = id.and_then(|id| known.iter().find_map(|result| find_record(result, id)));

    let shown = match found {
        Some(record) => record_fields(record, call),
        None => match read(args.clone()).await {
            Ok(found) => record_fields(read_record_of(&found, &args, call), call),
            Err(error) => {
                log::debug!("approval: unable to read {}: {error:#}", lookup.read);
                return unread_fields(id, true);
            }
        },
    };

    if shown.is_empty() {
        unread_fields(id, false)
    } else {
        shown
    }
}

/// The email `lookup` reads `id` as, for the app to open; `None` when it reads something else,
/// such as a thread or an event.
fn email_ref(lookup: &Lookup, call: &ToolCall, id: String) -> Option<EmailRef> {
    let app = match lookup.read {
        "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID" => MailApp::Gmail,
        "OUTLOOK_GET_MESSAGE" => MailApp::Outlook,
        "read_email" => MailApp::Fastmail,
        _ => return None,
    };
    let account = call
        .arguments
        .get("account")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(EmailRef { app, id, account })
}

/// Brings a card saved by an older server up to date, keeping what it read: an ID argument's
/// label reads as what it names, and each item gets the email it is, from the call `query_id`
/// in `conversation` (each call of its group, for a card of several). Whether anything changed.
pub(crate) fn refresh_saved(
    fields: &mut [ApprovalField],
    query_id: &str,
    conversation: &Conversation,
) -> bool {
    let mut changed = false;

    for field in fields.iter_mut() {
        let label = saved_label(&field.label);

        if label != field.label {
            field.label = label;
            changed = true;
        }
    }

    if fields.iter().any(|field| field.email.is_some()) {
        return changed;
    }

    let emails = saved_emails(query_id, conversation);
    let mut items: Vec<u32> = fields.iter().filter_map(|field| field.item).collect();
    items.dedup();

    // Items that do not line up one to one with the emails are left as they are.
    if emails.is_empty() || items.len() != emails.len() {
        return changed;
    }

    for field in fields.iter_mut() {
        let at = field
            .item
            .and_then(|item| items.iter().position(|&listed| listed == item));

        if let Some(email) = at.and_then(|at| emails[at].clone()) {
            field.email = Some(email);
            changed = true;
        }
    }

    changed
}

/// A label an older server made from an ID argument, as [`field_label`] makes it now.
fn saved_label(label: &str) -> String {
    match (label.strip_suffix(" ids"), label.strip_suffix(" id")) {
        (Some(listed), _) => format!("{listed}s"),
        (None, Some(named)) => named.to_owned(),
        _ => label.to_owned(),
    }
}

/// The email each item of the card for `query_id` is, in item order: each record of the call,
/// or each call of its group when one answer covers several.
fn saved_emails(query_id: &str, conversation: &Conversation) -> Vec<Option<EmailRef>> {
    let open = super::open_calls(conversation);
    let mut group = super::approval_group(&open, query_id);

    if group.is_empty() {
        group = find_call(query_id, conversation).into_iter().collect();
    }

    let emails_of = |call: &ToolCall| -> Vec<Option<EmailRef>> {
        let Some(lookup) = lookup_for(call) else {
            return Vec::new();
        };
        read_args(lookup, &call.arguments)
            .iter()
            .map(|args| {
                let id = read_id(lookup, args)?.to_owned();
                email_ref(lookup, call, id)
            })
            .collect()
    };

    match group.as_slice() {
        [call] => emails_of(call),
        calls => calls
            .iter()
            .map(|call| emails_of(call).into_iter().next().flatten())
            .collect(),
    }
}

/// The ID a read is made by, such as a message ID rather than the calendar it is in.
fn read_id<'a>(lookup: &Lookup, args: &'a Map<String, Value>) -> Option<&'a str> {
    lookup
        .args
        .iter()
        .filter(|(_, to)| is_id(to))
        .find_map(|(_, to)| args.get(*to)?.as_str())
}

/// An item for a record with nothing to tell it by: that it could not be read, if so, and the
/// start of its ID.
fn unread_fields(id: Option<&str>, failed: bool) -> Vec<ApprovalField> {
    const ID_CHARS: usize = 24;
    let failed = failed.then(|| ApprovalField {
        label: "Not read".to_owned(),
        value: "Could not read this one".to_owned(),
        item: None,
        email: None,
    });
    let id = id.map(|id| ApprovalField {
        label: "ID".to_owned(),
        value: shorten(id.trim(), ID_CHARS),
        item: None,
        email: None,
    });
    let shown: Vec<ApprovalField> = failed.into_iter().chain(id).collect();

    if shown.is_empty() {
        vec![ApprovalField {
            label: "Item".to_owned(),
            value: "Could not read this one".to_owned(),
            item: None,
            email: None,
        }]
    } else {
        shown
    }
}

/// The arguments for each read `lookup` makes, one per item for a list; none when something is missing.
pub(super) fn read_args(lookup: &Lookup, args: &Value) -> Vec<Map<String, Value>> {
    let mut shared = Map::new();
    let mut listed: Option<(&str, &Vec<Value>)> = None;

    for &(from, to) in lookup.args {
        match args.get(from) {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) => listed = Some((to, items)),
            Some(value) => {
                shared.insert(to.to_owned(), value.clone());
            }
        }
    }

    let Some((to, items)) = listed else {
        return if shared.is_empty() {
            Vec::new()
        } else {
            vec![shared]
        };
    };
    items
        .iter()
        .filter(|item| item.as_str().is_some_and(|id| !id.trim().is_empty()))
        .take(MAX_FETCHED)
        .map(|item| {
            let mut args = shared.clone();
            args.insert(to.to_owned(), item.clone());
            args
        })
        .collect()
}

/// Calls `read` on Fastmail's MCP server for a lowercase name, else on Composio.
pub(crate) async fn read_record(
    user: &User,
    read: &str,
    account: Option<&str>,
    args: Map<String, Value>,
) -> Result<Value> {
    if read.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
        return user.call_fastmail(account, read, Value::Object(args)).await;
    }

    let client = user
        .composio_client()
        .await
        .ok_or_else(|| anyhow::anyhow!("Composio is not configured"))?;
    let response = client.execute_tool(read, Value::Object(args)).await?;

    if response.successful == Some(false) {
        anyhow::bail!("{read} failed: {}", failure_reason(&response));
    }

    Ok(response.data)
}

/// Why a Composio call said it failed: the provider's status and message, and the log to look
/// it up by. Errors name the record by its ID, not its content.
pub(super) fn failure_reason(response: &ExecuteResponse) -> String {
    const MAX_REASON_CHARS: usize = 300;
    let status = response.data.get("status_code").and_then(Value::as_u64);
    let message = response
        .error
        .as_deref()
        .or_else(|| response.data.get("message").and_then(Value::as_str))
        .unwrap_or("no reason given");
    let mut reason = shorten(message.trim(), MAX_REASON_CHARS);

    if let Some(status) = status {
        reason = format!("status {status}: {reason}");
    }

    if let Some(log) = &response.log_id {
        reason.push_str(&format!(" (log {log})"));
    }

    reason
}

/// The IDs `args` names, such as a message ID or a list of them.
pub(super) fn record_ids(args: &Value) -> Vec<&str> {
    let Value::Object(args) = args else {
        return Vec::new();
    };
    args.iter()
        .filter(|(key, _)| is_id(key))
        .flat_map(|(_, value)| match value {
            Value::String(id) => vec![id.as_str()],
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        })
        .filter(|id| !id.trim().is_empty())
        .collect()
}

/// What the sender of the email `call` names is to the user.
pub(super) fn sender_label(call: &ToolCall) -> &'static str {
    match ToolSlug::new(&call.name).as_ref() {
        "GMAIL_REPLY_TO_THREAD" | "OUTLOOK_REPLY_EMAIL" => "Replying to",
        "FASTMAIL_SEND_EMAIL" => match call.arguments.get("mode").and_then(Value::as_str) {
            Some("forward") => "Forwarding from",
            _ => "Replying to",
        },
        _ => "From",
    }
}

/// The fields of `record` that tell the user which one it is.
pub(super) fn record_fields(record: &Value, call: &ToolCall) -> Vec<ApprovalField> {
    let mut labels = HashSet::new();
    let mut shown: Vec<ApprovalField> = RECORD_KEYS
        .iter()
        .filter_map(|(key, label)| {
            let value = record_value(record, key)?;
            let label = if *label == "From" {
                sender_label(call)
            } else {
                label
            };
            labels.insert(label).then(|| ApprovalField {
                label: label.to_owned(),
                value: value.chars().take(MAX_VALUE_CHARS).collect(),
                item: None,
                email: None,
            })
        })
        .collect();
    if !labels.contains("Title")
        && let Some(title) = notion_title(record)
    {
        shown.insert(
            0,
            ApprovalField {
                label: "Title".to_owned(),
                value: title.chars().take(MAX_VALUE_CHARS).collect(),
                item: None,
                email: None,
            },
        );
    }

    shown
}

/// A Notion page's title, kept in whichever property has the `title` type.
pub(super) fn notion_title(page: &Value) -> Option<String> {
    let title = page
        .get("properties")?
        .as_object()?
        .values()
        .find(|property| property.get("type").and_then(Value::as_str) == Some("title"))?
        .get("title")?
        .as_array()?
        .iter()
        .filter_map(|part| part.get("plain_text").and_then(Value::as_str))
        .collect::<String>();
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// A tool result as JSON, skipping any text before it.
pub(super) fn parse_output(output: &str) -> Option<Value> {
    let start = output.find(['{', '['])?;
    serde_json::from_str(&output[start..]).ok()
}

/// The record a read for `args` answered with: the object holding the ID it was read by, else
/// the answer itself when it tells the record apart, else the first object a level or two down
/// with a title, such as a GitHub thread's `subject`.
pub(super) fn read_record_of<'a>(
    found: &'a Value,
    args: &Map<String, Value>,
    call: &ToolCall,
) -> &'a Value {
    let id = args
        .iter()
        .filter(|(key, _)| is_id(key))
        .find_map(|(_, value)| value.as_str());

    if let Some(record) = id.and_then(|id| find_record(found, id)) {
        return record;
    }

    if !record_fields(found, call).is_empty() {
        return found;
    }

    let mut level: Vec<&Value> = vec![found];

    for _ in 0..2 {
        level = level
            .into_iter()
            .flat_map(|value| match value {
                Value::Object(map) => map.values().filter(|v| v.is_object()).collect(),
                Value::Array(items) => items.iter().filter(|v| v.is_object()).collect(),
                _ => Vec::new(),
            })
            .collect();

        let titled = level.iter().find(|value| {
            record_fields(value, call)
                .iter()
                .any(|field| matches!(field.label.as_str(), "Title" | "Subject"))
        });

        if let Some(record) = titled {
            return record;
        }
    }

    found
}

/// The object in `value` that has `id` as one of its own values.
pub(super) fn find_record<'a>(value: &'a Value, id: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => {
            if map.values().any(|v| v.as_str() == Some(id)) {
                // A Microsoft Search hit keeps the message under `resource`, beside its `hitId`.
                return Some(
                    map.get("resource")
                        .filter(|r| r.is_object())
                        .unwrap_or(value),
                );
            }

            map.values().find_map(|v| find_record(v, id))
        }
        Value::Array(items) => items.iter().find_map(|v| find_record(v, id)),
        _ => None,
    }
}

/// `key` of `record` as text: a string, an address, or a list of addresses.
pub(super) fn record_value(record: &Value, key: &str) -> Option<String> {
    let value = record
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))?
        .1;
    let text = match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| address(item).or_else(|| address(item.get("emailAddress")?)))
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(_) => address(value).or_else(|| address(value.get("emailAddress")?))?,
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

/// The call's arguments as the user reads them. A list of objects, such as
/// the emails a batch sends, shows how many it has and each as an item.
pub(super) fn fields(args: &Value) -> Vec<ApprovalField> {
    let Value::Object(args) = args else {
        return Vec::new();
    };
    let mut items: u32 = 0;
    args.iter()
        .filter_map(|(key, value)| {
            if let Value::Array(objects) = value
                && is_item_list(objects)
            {
                return Some(listed_items(key, objects, &mut items));
            }

            let value = match value {
                // A list of IDs means nothing to the user, but how many it
                // names does, as when a batch trashes hundreds of emails.
                Value::Array(items) if is_id(key) && items.len() > 1 => items.len().to_string(),
                _ if is_id(key) => return None,
                Value::Null => return None,
                Value::String(text) => shown_text(text),
                Value::Array(items) if items.iter().all(|item| address(item).is_some()) => items
                    .iter()
                    .filter_map(address)
                    .collect::<Vec<_>>()
                    .join(", "),
                Value::Array(items) if items.iter().all(Value::is_string) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                other => other.to_string(),
            };

            if value.is_empty() || value == "[]" || value == "{}" {
                return None;
            }

            Some(vec![ApprovalField {
                label: field_label(key),
                value: shorten(&value, MAX_VALUE_CHARS),
                item: None,
                email: None,
            }])
        })
        .take(MAX_FIELDS)
        .flatten()
        .collect()
}

/// Most fields an item of a listed argument shows.
const MAX_ITEM_FIELDS: usize = 3;

/// Whether an argument is a list of objects to show one by one, rather than recipients.
fn is_item_list(values: &[Value]) -> bool {
    !values.is_empty()
        && values.iter().all(Value::is_object)
        && !values.iter().all(|value| address(value).is_some())
}

/// A list argument as its count, then each object as an item numbered after `items`.
fn listed_items(key: &str, objects: &[Value], items: &mut u32) -> Vec<ApprovalField> {
    let mut shown = vec![ApprovalField {
        label: field_label(key),
        value: objects.len().to_string(),
        item: None,
        email: None,
    }];

    for object in objects.iter().take(MAX_RECORDS) {
        let described = item_fields(object);

        if described.is_empty() {
            continue;
        }

        *items += 1;
        shown.extend(in_item(described, *items));
    }

    shown
}

/// The few fields that tell one object of a list from the others: the names
/// records use first, such as subject then sender, then its other text.
fn item_fields(object: &Value) -> Vec<ApprovalField> {
    let Value::Object(map) = object else {
        return Vec::new();
    };
    let mut labels = HashSet::new();
    let known = RECORD_KEYS.iter().filter_map(|(key, label)| {
        let value = record_value(object, key)?;
        labels.insert(*label).then(|| ((*label).to_owned(), value))
    });
    let known: Vec<(String, String)> = known.collect();
    let named: HashSet<String> = RECORD_KEYS
        .iter()
        .map(|(key, _)| key.to_ascii_lowercase())
        .collect();
    let other = map.iter().filter_map(|(key, value)| {
        if is_id(key) || named.contains(&key.to_ascii_lowercase()) {
            return None;
        }

        let text = match value {
            Value::String(text) => shown_text(text),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            _ => address(value)?,
        };
        (!text.is_empty()).then(|| (field_label(key), text))
    });

    known
        .into_iter()
        .chain(other)
        .take(MAX_ITEM_FIELDS)
        .map(|(label, value)| ApprovalField {
            label,
            value: shorten(&value, MAX_VALUE_CHARS),
            item: None,
            email: None,
        })
        .collect()
}

/// `text` cut to `max` characters, with "..." when something was cut.
pub(crate) fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

/// A web address as a card shows it: host and path, shortened, without the query, fragment
/// or sign-in, which can carry signatures and tokens. "temp.….r2.cloudflarestorage.com/…/a.pdf"
/// for a presigned link. Text that is not an http or https address is only shortened.
pub(crate) fn shown_url(text: &str) -> String {
    let parsed = Url::parse(text.trim())
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"));
    let Some(url) = parsed else {
        return shorten(text.trim(), MAX_VALUE_CHARS);
    };
    let host = url.host_str().unwrap_or_default();
    let labels: Vec<&str> = host.split('.').collect();
    let host = match labels.as_slice() {
        [first, middle @ .., a, b, c] if !middle.is_empty() => format!("{first}.….{a}.{b}.{c}"),
        _ => host.to_owned(),
    };
    let segments: Vec<&str> = url
        .path_segments()
        .map(|segments| segments.filter(|segment| !segment.is_empty()).collect())
        .unwrap_or_default();
    let path = match segments.as_slice() {
        [] => String::new(),
        [only] => format!("/{only}"),
        [.., last] => format!("/…/{last}"),
    };
    shorten(&format!("{host}{path}"), MAX_VALUE_CHARS)
}

/// A string argument as a card shows it: a web address that carries a query or sign-in as
/// [`shown_url`], anything else as it is.
pub(crate) fn shown_text(text: &str) -> String {
    let text = text.trim();
    let secret = Url::parse(text).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && (url.query().is_some()
                || url.fragment().is_some()
                || url.password().is_some()
                || !url.username().is_empty())
    });

    match secret {
        true => shown_url(text),
        false => text.to_owned(),
    }
}

/// What a card shows in place of a secret argument.
pub(crate) const MASKED: &str = "••••••";

/// Every argument of a call as a card's "All parameters" show them, as JSON: values under
/// keys that name a secret masked, web links that carry a query or sign-in as [`shown_url`].
/// Empty when the call has no arguments.
pub(crate) fn shown_arguments(args: &Value) -> String {
    match args {
        Value::Null => String::new(),
        Value::Object(map) if map.is_empty() => String::new(),
        args => masked(args).to_string(),
    }
}

/// [`shown_arguments`] for the several calls one card asks about, as a list in call order.
pub(crate) fn shown_calls<'a>(calls: impl IntoIterator<Item = &'a Value>) -> String {
    let calls: Vec<Value> = calls.into_iter().map(masked).collect();

    match calls.as_slice() {
        [] => String::new(),
        [only] => shown_arguments(only),
        _ => Value::Array(calls).to_string(),
    }
}

/// `value` with secrets masked, as [`shown_arguments`] says.
fn masked(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let value = match secret_key(key) && !value.is_null() {
                        true => Value::String(MASKED.to_owned()),
                        false => masked(value),
                    };
                    (key.clone(), value)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(masked).collect()),
        Value::String(text) => match shown_text(text) {
            shown if shown == text.trim() => Value::String(capped(text)),
            shown => Value::String(shown),
        },
        other => other.clone(),
    }
}

/// Characters of one string argument a card's "All parameters" show, so a file sent as
/// base64 does not ride along whole.
pub(crate) const MAX_ARGUMENT_CHARS: usize = 4000;

/// `text` up to [`MAX_ARGUMENT_CHARS`], saying how much more there is.
fn capped(text: &str) -> String {
    match text.char_indices().nth(MAX_ARGUMENT_CHARS) {
        Some((end, _)) => {
            let more = text[end..].chars().count();
            format!("{}… (and {more} more characters)", &text[..end])
        }
        None => text.to_owned(),
    }
}

/// Whether an argument named `key` holds a secret, such as `api_key`, `Authorization` or
/// `refreshToken`.
fn secret_key(key: &str) -> bool {
    const PARTS: &[&str] = &[
        "token",
        "password",
        "passwd",
        "passphrase",
        "secret",
        "authorization",
        "apikey",
        "accesskey",
        "privatekey",
        "bearer",
        "cookie",
        "signature",
        "credential",
    ];
    const WHOLE: &[&str] = &["auth", "key", "pin", "otp", "sig", "passcode"];

    let key: String = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    // A count of model tokens, such as `max_tokens`, is no secret.
    let counts = (["max", "min", "num"].iter().any(|at| key.starts_with(at))
        && key.ends_with("tokens"))
        || key.contains("tokencount");
    (!counts && PARTS.iter().any(|part| key.contains(part))) || WHOLE.contains(&key.as_str())
}

/// A Fastmail `{"name", "email"}` recipient as "Jo <jo@example.com>".
pub(super) fn address(item: &Value) -> Option<String> {
    let email = item
        .get("email")
        .or_else(|| item.get("address"))?
        .as_str()?;
    Some(match item.get("name").and_then(Value::as_str) {
        Some(name) if !name.trim().is_empty() => format!("{} <{email}>", name.trim()),
        _ => email.to_owned(),
    })
}

/// An argument's name as the user reads it: `addLabelIds` becomes "Add labels".
pub(crate) fn field_label(key: &str) -> String {
    let mut words = String::new();

    for c in key.chars() {
        if c == '_' {
            words.push(' ');
        } else if c.is_uppercase() {
            words.push(' ');
            words.extend(c.to_lowercase());
        } else {
            words.push(c);
        }
    }

    let words = words.trim();
    // `destination_id` reads "Destination": the ID is the thing it names.
    let words = match (words.strip_suffix(" ids"), words.strip_suffix(" id")) {
        (Some(listed), _) => format!("{listed}s"),
        (None, Some(named)) => named.to_owned(),
        _ if words == "ids" => "items".to_owned(),
        _ => words.to_owned(),
    };
    capitalize(&words)
}

/// An argument that only names a record, such as `message_id`; label IDs are shown.
pub(crate) fn is_id(key: &str) -> bool {
    // Labels and where mail goes are names the user knows, such as `TRASH` or `archive`.
    let lower = key.to_ascii_lowercase();

    if lower.contains("label") || lower.contains("destination") {
        return false;
    }

    let camel = key.ends_with("Id") || key.ends_with("Ids");
    let key = key.to_ascii_lowercase();
    camel || ["id", "ids"].contains(&key.as_str()) || key.ends_with("_id") || key.ends_with("_ids")
}
