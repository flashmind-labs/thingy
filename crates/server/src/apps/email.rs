//! One email read whole for the app's reader, from Gmail, Outlook or Fastmail.
//! Reading never asks first, as other reads do. Email content is never logged.

use crate::{
    account::user::User,
    apps::{
        feeds::mail::{addresses, recipients, timestamp},
        permissions::read_record,
    },
    protocol::{Email, EmailAttachment, EmailBody, EmailRef, MailApp},
};
use anyhow::{Result, bail};
use base64::{
    Engine,
    alphabet::URL_SAFE,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use chrono::SecondsFormat;
use serde_json::{Map, Value, json};

/// The most of a body sent to the app; past it the text is cut.
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
/// The Outlook message fields the reader shows.
const OUTLOOK_FIELDS: &[&str] = &[
    "subject",
    "from",
    "toRecipients",
    "ccRecipients",
    "receivedDateTime",
    "body",
    "bodyPreview",
    "hasAttachments",
];
/// The most attachments listed.
const MAX_ATTACHMENTS: usize = 50;

/// Gmail's base64url, with or without its padding.
const GMAIL_BASE64: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Reads `email` whole with its mailbox's own read tool.
pub(crate) async fn read_email(user: &User, email: &EmailRef) -> Result<Email> {
    let account = email.account.as_deref();

    match email.app {
        MailApp::Gmail => {
            let args = object(json!({"message_id": email.id, "format": "full"}));
            let found = read_record(user, "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID", None, args).await?;
            let read = gmail_email(&found);
            log::info!(
                "reader: gmail message read; html={} text_len={} payload_parts={} message_text_len={}",
                matches!(read.body, EmailBody::Html { .. }),
                match &read.body {
                    EmailBody::Html { html } => html.len(),
                    EmailBody::Text { text } => text.len(),
                },
                found["payload"]["parts"].as_array().map_or(0, Vec::len),
                found["messageText"].as_str().map_or(0, str::len),
            );
            Ok(read)
        }
        MailApp::Outlook => {
            let args = object(json!({"message_id": email.id, "select": OUTLOOK_FIELDS}));
            let found = read_record(user, "OUTLOOK_GET_MESSAGE", None, args).await?;
            let message = outlook_message(&found);
            let mut read = outlook_email(message);

            if message["hasAttachments"].as_bool() == Some(true) {
                read.attachments = outlook_attachments(user, &email.id).await;
            }

            Ok(read)
        }
        MailApp::Fastmail => {
            let args = object(json!({"id": email.id, "includeQuotedText": true}));
            let found = read_record(user, "read_email", account, args).await?;
            Ok(fastmail_email(&found))
        }
        MailApp::Unknown => bail!("a mailbox Thingy does not know"),
    }
}

/// A Gmail message read in the `full` format: its headers, the HTML part when it has one,
/// else its text, and its attachments by name.
pub(crate) fn gmail_email(data: &Value) -> Email {
    let payload = &data["payload"];
    let header = |name: &str| {
        payload["headers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|header| {
                header["name"]
                    .as_str()
                    .is_some_and(|key| key.eq_ignore_ascii_case(name))
            })
            .and_then(|header| header["value"].as_str())
            .map(|value| value.trim().to_owned())
    };
    // A part can come back with an empty body, so an empty one counts as missing.
    let filled = |part: Option<String>| part.filter(|text| !text.trim().is_empty());
    let body = filled(gmail_part(payload, "text/html"))
        .map(|html| EmailBody::Html { html })
        .or_else(|| filled(gmail_part(payload, "text/plain")).map(|text| EmailBody::Text { text }))
        .unwrap_or_else(|| EmailBody::Text {
            text: text_of(&data["messageText"]),
        });
    let date = data["messageTimestamp"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| header("Date"))
        .and_then(|date| rfc3339(&date));
    let mut attachments: Vec<EmailAttachment> = data["attachmentList"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| attachment(&file["filename"], &file["mimeType"], &file["size"]))
        .collect();

    if attachments.is_empty() {
        gmail_files(payload, &mut attachments);
    }

    attachments.truncate(MAX_ATTACHMENTS);
    Email {
        subject: header("Subject").unwrap_or_else(|| text_of(&data["subject"])),
        from: header("From").unwrap_or_else(|| text_of(&data["sender"])),
        to: header("To").unwrap_or_else(|| text_of(&data["to"])),
        cc: header("Cc").unwrap_or_default(),
        date,
        body: capped(body),
        attachments,
    }
}

/// The first part of `part`, or of the parts in it, of type `mime` that is not an attachment,
/// decoded from base64url in its charset.
fn gmail_part(part: &Value, mime: &str) -> Option<String> {
    let is_file = part["filename"]
        .as_str()
        .is_some_and(|name| !name.is_empty());

    if !is_file
        && part["mimeType"]
            .as_str()
            .is_some_and(|kind| kind.eq_ignore_ascii_case(mime))
        && let Some(data) = part["body"]["data"].as_str()
        && let Ok(bytes) = GMAIL_BASE64.decode(data.trim())
    {
        return Some(decode_charset(&bytes, gmail_charset(part).as_deref()));
    }

    part["parts"]
        .as_array()?
        .iter()
        .find_map(|inner| gmail_part(inner, mime))
}

/// The charset a Gmail part's `Content-Type` header names.
fn gmail_charset(part: &Value) -> Option<String> {
    let content_type = part["headers"].as_array()?.iter().find(|header| {
        header["name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case("Content-Type"))
    })?["value"]
        .as_str()?;
    let mime: mime::Mime = content_type.parse().ok()?;
    Some(mime.get_param(mime::CHARSET)?.as_str().to_owned())
}

/// The parts of a Gmail message that are files, by name.
fn gmail_files(part: &Value, found: &mut Vec<EmailAttachment>) {
    if let Some(file) = attachment(&part["filename"], &part["mimeType"], &part["body"]["size"]) {
        found.push(file);
    }

    for inner in part["parts"].as_array().into_iter().flatten() {
        gmail_files(inner, found);
    }
}

/// The message an Outlook read answered with, which Composio may wrap.
fn outlook_message(found: &Value) -> &Value {
    [&found["response_data"], &found["message"], found]
        .into_iter()
        .find(|value| value.get("subject").is_some() || value.get("body").is_some())
        .unwrap_or(found)
}

/// A Microsoft Graph message: its body as Graph gives it, HTML or text.
pub(crate) fn outlook_email(message: &Value) -> Email {
    let content = text_of(&message["body"]["content"]);
    let html = message["body"]["contentType"]
        .as_str()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("html"));
    let body = match (content.trim().is_empty(), html) {
        (true, _) => EmailBody::Text {
            text: text_of(&message["bodyPreview"]),
        },
        (false, true) => EmailBody::Html { html: content },
        (false, false) => EmailBody::Text { text: content },
    };
    Email {
        subject: text_of(&message["subject"]),
        from: recipients(&message["from"]),
        to: recipients(&message["toRecipients"]),
        cc: recipients(&message["ccRecipients"]),
        date: message["receivedDateTime"].as_str().and_then(rfc3339),
        body: capped(body),
        attachments: Vec::new(),
    }
}

/// The files an Outlook message carries, leaving out pictures inside its body; none when the
/// list cannot be read.
async fn outlook_attachments(user: &User, id: &str) -> Vec<EmailAttachment> {
    let args = object(json!({"message_id": id, "response_detail": "minimal"}));

    match read_record(user, "OUTLOOK_LIST_OUTLOOK_ATTACHMENTS", None, args).await {
        Ok(found) => outlook_files(&found),
        Err(error) => {
            log::debug!("email: unable to list Outlook attachments: {error:#}");
            Vec::new()
        }
    }
}

pub(crate) fn outlook_files(found: &Value) -> Vec<EmailAttachment> {
    [&found["value"], &found["attachments"], found]
        .into_iter()
        .find_map(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|file| file["isInline"].as_bool() != Some(true))
        .filter_map(|file| attachment(&file["name"], &file["contentType"], &file["size"]))
        .take(MAX_ATTACHMENTS)
        .collect()
}

/// A Fastmail `read_email` answer, whose body is only text.
pub(crate) fn fastmail_email(found: &Value) -> Email {
    Email {
        subject: text_of(&found["subject"]),
        from: addresses(&found["from"]),
        to: addresses(&found["to"]),
        cc: addresses(&found["cc"]),
        date: found["receivedAt"].as_str().and_then(rfc3339),
        body: capped(EmailBody::Text {
            text: text_of(&found["bodyText"]),
        }),
        attachments: found["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|file| attachment(&file["name"], &file["type"], &file["size"]))
            .take(MAX_ATTACHMENTS)
            .collect(),
    }
}

/// A named file; `None` for a part with no name.
fn attachment(name: &Value, mime: &Value, size: &Value) -> Option<EmailAttachment> {
    let name = name.as_str()?.trim();
    (!name.is_empty()).then(|| EmailAttachment {
        name: name.to_owned(),
        mime: mime.as_str().map(str::to_owned),
        size: size.as_u64(),
    })
}

/// `bytes` in `charset`, else as UTF-8 with bad bytes replaced.
fn decode_charset(bytes: &[u8], charset: Option<&str>) -> String {
    let encoding = charset
        .and_then(|label| encoding_rs::Encoding::for_label(label.trim().as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    encoding.decode(bytes).0.into_owned()
}

/// `body` cut to `MAX_BODY_BYTES`, on a character boundary.
fn capped(body: EmailBody) -> EmailBody {
    let cut = |mut text: String| {
        if text.len() > MAX_BODY_BYTES {
            let mut end = MAX_BODY_BYTES;

            while !text.is_char_boundary(end) {
                end -= 1;
            }

            text.truncate(end);
        }

        text
    };

    match body {
        EmailBody::Html { html } => EmailBody::Html { html: cut(html) },
        EmailBody::Text { text } => EmailBody::Text { text: cut(text) },
    }
}

/// A date in any form mail APIs give, as RFC 3339 in UTC.
fn rfc3339(date: &str) -> Option<String> {
    Some(timestamp(date.trim())?.to_rfc3339_opts(SecondsFormat::Secs, true))
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_owned()
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

#[cfg(test)]
#[path = "../tests/apps_email.rs"]
mod tests;
