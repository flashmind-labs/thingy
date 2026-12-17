//! What the assistant may never do on the Mac, and what it asks first
//! however much it was allowed. It never reads the user's passwords, keys or
//! browser cookies, nor changes Thingy's own settings: those are refused. A
//! click or a key that deletes, pays, sends money or erases waits for the
//! user's OK on the approval card, even in a turn allowed to use the Mac.
//! Shell commands otherwise run without asking, as the user chose. Adapted
//! from Benson's SafetyGate (MIT); see THIRD_PARTY_NOTICES.

use crate::protocol::desktop::{KeyPress, Modifier};

/// What a step risks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Risk {
    /// Never done; the reason says why.
    Blocked(String),
    /// Done only once the user says yes.
    Confirm(String),
}

/// Text that reads the user's secrets or changes Thingy's settings,
/// lowercase, with quotes and backslashes taken out.
const CREDENTIALS: &[&str] = &[
    "security find-generic-password",
    "security find-internet-password",
    "security dump-keychain",
    "security export",
    "security delete-generic-password",
    "security delete-internet-password",
    ".ssh/id_",
    ".aws/credentials",
    ".config/gcloud",
    ".netrc",
    ".gnupg",
    "login data",
    "cookies.sqlite",
    "/cookies",
    "keychain-db",
    "login.keychain",
    "com.flashmind.thingy",
    "library/application support/thingy",
];

/// Labels that delete, pay or send for good wherever they appear.
const DESTRUCTIVE_PHRASES: &[&str] = &[
    "empty trash",
    "permanently delete",
    "delete account",
    "delete my account",
    "remove account",
    "close account",
    "submit payment",
    "pay now",
    "buy now",
    "place order",
    "place your order",
    "complete purchase",
    "confirm purchase",
    "wire transfer",
    "bank transfer",
    "send money",
    "shut down",
    "erase all",
    "erase disk",
    "format disk",
    "factory reset",
    "always allow",
    "grant access",
    "authorize access",
];

/// Words that delete, pay or send when they are most of a short label,
/// such as a button.
const DESTRUCTIVE_WORDS: &[&str] = &[
    "delete",
    "erase",
    "purchase",
    "checkout",
    "withdraw",
    "transfer",
    "uninstall",
];

/// The longest label a word on its own counts in: a button, not a sentence.
const SHORT_LABEL: usize = 36;

/// Whether shell `command` may run: never when it reads secrets or changes
/// Thingy's settings.
pub(crate) fn command(command: &str) -> Option<Risk> {
    credential(command).map(Risk::Blocked)
}

/// Whether `text` may be typed into app `app`: never secrets, and never a
/// script address into a browser's address bar.
pub(crate) fn typing(text: &str, app: Option<&str>) -> Option<Risk> {
    if let Some(why) = credential(text) {
        return Some(Risk::Blocked(why));
    }

    let browser = app.is_some_and(|app| {
        let app = app.to_lowercase();
        [
            "chrome", "safari", "arc", "brave", "firefox", "edge", "orion",
        ]
        .iter()
        .any(|name| app.contains(name))
    });
    let start = text.trim_start().to_lowercase();

    (browser
        && ["javascript:", "data:", "file://"]
            .iter()
            .any(|scheme| start.starts_with(scheme)))
    .then(|| Risk::Blocked("typing a script or file address into a browser".to_owned()))
}

/// Whether a click on an element labelled `label` needs the user's OK.
pub(crate) fn click(label: &str) -> Option<Risk> {
    let label = label.trim().trim_matches('"').to_lowercase();

    if let Some(phrase) = DESTRUCTIVE_PHRASES.iter().find(|p| label.contains(*p)) {
        return Some(Risk::Confirm(format!("clicking \"{label}\" ({phrase})")));
    }

    let short = label.chars().count() <= SHORT_LABEL;
    let word = label
        .split(|c: char| !c.is_alphanumeric())
        .find(|word| DESTRUCTIVE_WORDS.contains(word));

    match word {
        Some(word) if short => Some(Risk::Confirm(format!("clicking \"{label}\" ({word})"))),
        _ => None,
    }
}

/// Whether `press` in app `app` needs the user's OK: the keys that delete
/// for good.
pub(crate) fn key(press: &KeyPress, app: Option<&str>) -> Option<Risk> {
    let mut modifiers = press.modifiers.clone();
    modifiers.sort();
    let delete = matches!(press.key.as_str(), "delete" | "backspace" | "forwarddelete");

    match modifiers.as_slice() {
        // Empties the Trash in the Finder, and clears history in browsers.
        [Modifier::Command, Modifier::Shift] if delete => Some(Risk::Confirm(format!(
            "pressing {press}, which empties the Trash or clears browsing data"
        ))),
        [Modifier::Command]
            if delete && app.is_some_and(|app| app.eq_ignore_ascii_case("finder")) =>
        {
            Some(Risk::Confirm(format!(
                "pressing {press} in the Finder, which moves the selection to the Trash"
            )))
        }
        _ => None,
    }
}

/// Why `text` reads secrets or changes Thingy's settings, when it does.
fn credential(text: &str) -> Option<String> {
    let flat: String = text
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '"' | '\'' | '\\'))
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");

    CREDENTIALS
        .iter()
        .find(|pattern| flat.contains(*pattern))
        .map(|pattern| format!("it touches the user's secrets or Thingy's settings ({pattern})"))
}

#[cfg(test)]
#[path = "../../tests/apps_permissions_safety.rs"]
mod tests;
