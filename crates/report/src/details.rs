//! What a tool call was called with and returned, as the apps show it: with
//! its secrets blanked and cut short.

use crate::redact::{RedactError, redact};
use serde_json::Value;

/// The most of a tool call's output or arguments a step's details carry.
pub const DETAIL_MAX: usize = 8 * 1024;

/// `text` with secrets blanked, then cut to `DETAIL_MAX` bytes.
pub fn detail(text: &str) -> Result<String, RedactError> {
    redact(text).map(cut)
}

/// A call's arguments: still JSON, as `blanked_json` blanks them, then cut
/// to `DETAIL_MAX` bytes. Arguments that are not JSON, as when the server
/// cut them short, go through `detail`.
pub fn arguments_detail(arguments: &str) -> Result<String, RedactError> {
    match serde_json::from_str(arguments) {
        Ok(value) => blanked_json(value).map(|value| cut(value.to_string())),
        Err(_) => detail(arguments),
    }
}

/// `value` with the secrets in each text blanked, and the value of a
/// secret-named key blanked whole.
pub fn blanked_json(mut value: Value) -> Result<Value, RedactError> {
    blank(&mut value)?;
    Ok(value)
}

fn blank(value: &mut Value) -> Result<(), RedactError> {
    match value {
        Value::String(text) => *text = redact(text)?,
        Value::Array(items) => items.iter_mut().try_for_each(blank)?,
        Value::Object(fields) => {
            for (key, value) in fields {
                if secret_key(key) && !value.is_null() {
                    *value = Value::String("[redacted]".to_owned());
                } else {
                    blank(value)?;
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }

    Ok(())
}

/// Whether an argument named `key` holds a secret, such as `password` or `api_key`.
fn secret_key(key: &str) -> bool {
    const SECRET_KEYS: [&str; 10] = [
        "password",
        "passwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "private_key",
        "authorization",
        "cookie",
        "otp",
    ];
    let key = key.to_ascii_lowercase();
    SECRET_KEYS.iter().any(|name| key.contains(name))
}

fn cut(mut text: String) -> String {
    text.truncate(text.floor_char_boundary(DETAIL_MAX));
    text
}

#[cfg(test)]
#[path = "tests/details.rs"]
mod tests;
