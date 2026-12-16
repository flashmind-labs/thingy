//! What a click in a block asks of the app, worked out the way
//! `openui.tsx` and the OpenUI runtime's `triggerAction` do it: the text a
//! button or a form sends as the user's next message, and the pages it opens.

use indexmap::IndexMap;
use thingy_openui::{ButtonAction, HostAction, State, Value};

/// One thing a click asks of the app, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outgoing {
    /// Send this as the user's next message.
    Message(String),
    /// Open this web page in the browser.
    OpenUrl(String),
}

/// What a field holds, as a form sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    Text(String),
    Flag(bool),
}

/// What pressing a button with `label` and `action` does. Steps that change
/// the block's state run on `state`; the rest come back in order.
pub fn press(label: &str, action: ButtonAction, state: &mut State) -> Vec<Outgoing> {
    match action {
        ButtonAction::Plan(plan) => state.run(&plan).into_iter().filter_map(from_host).collect(),
        ButtonAction::Message(message) => send(message, None).into_iter().collect(),
        ButtonAction::Label => send(label.to_owned(), None).into_iter().collect(),
        ButtonAction::Legacy(entries) => legacy(label, &entries).into_iter().collect(),
    }
}

/// What a `Link` does: it opens its page the way `@OpenUrl` does.
pub fn follow(url: &str) -> Option<Outgoing> {
    open(url.to_owned())
}

/// The message a form sends: `Form <name>:` and a `- field: value` line
/// for each field, booleans as yes or no.
pub fn form_message(name: &str, fields: &[(String, FieldValue)]) -> String {
    if fields.is_empty() {
        return format!("Submitted form {name}.");
    }

    let lines: Vec<String> = fields
        .iter()
        .map(|(field, value)| match value {
            FieldValue::Text(text) => format!("- {field}: {text}"),
            FieldValue::Flag(true) => format!("- {field}: yes"),
            FieldValue::Flag(false) => format!("- {field}: no"),
        })
        .collect();

    format!("Form {name}:\n{}", lines.join("\n"))
}

/// A step the runtime hands to the host. A data step written into
/// `Action([...])` is read by its `type`, as the runtime's switch reads it.
fn from_host(action: HostAction) -> Option<Outgoing> {
    match action {
        HostAction::ToAssistant { message, context } => send(message, context.as_ref()),
        HostAction::OpenUrl { url } => open(url),
        // Nothing runs queries or mutations in the desktop.
        HostAction::Run { .. } => None,
        HostAction::Data(entries) => match entries.get("type").and_then(Value::as_str) {
            Some("continue_conversation") => match entries.get("message") {
                Some(Value::Str(message)) => send(message.clone(), entries.get("context")),
                _ => None,
            },
            Some("open_url") => entries
                .get("url")
                .and_then(Value::as_str)
                .and_then(|url| open(url.to_owned())),
            _ => None,
        },
    }
}

/// An action object such as `{type: "open_url", url: "..."}`: its type
/// (`continue_conversation` when it has none), with `url` and `context`
/// read from it or from its `params`.
fn legacy(label: &str, entries: &IndexMap<String, Value>) -> Option<Outgoing> {
    let params = match entries.get("params") {
        Some(Value::Object(params)) => Some(params),
        _ => None,
    };
    let read = |key: &str| {
        entries
            .get(key)
            .filter(|value| value.truthy())
            .or_else(|| params.and_then(|params| params.get(key)))
    };

    match entries.get("type") {
        None | Some(Value::Null) => send(label.to_owned(), read("context")),
        Some(Value::Str(kind)) if kind.is_empty() || kind == "continue_conversation" => {
            send(label.to_owned(), read("context"))
        }
        Some(Value::Str(kind)) if kind == "open_url" => match read("url") {
            Some(Value::Str(url)) => open(url.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// A message with what the button passes along, since the assistant sees
/// only the message. Nothing for an empty one.
fn send(message: String, context: Option<&Value>) -> Option<Outgoing> {
    if message.is_empty() {
        return None;
    }

    let text = match context {
        None => message,
        Some(Value::Str(context)) => format!("{message}\n\nContext: {context}"),
        Some(context) => format!("{message}\n\nContext: {}", json(context)),
    };

    Some(Outgoing::Message(text))
}

/// The desktop opens web links in the browser, and nothing else.
fn open(url: String) -> Option<Outgoing> {
    (url.starts_with("https://") || url.starts_with("http://")).then_some(Outgoing::OpenUrl(url))
}

/// `JSON.stringify(value)`.
fn json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".into())
}
