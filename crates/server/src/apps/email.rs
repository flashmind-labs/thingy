//! One email read whole for the app's reader, from Gmail, Outlook or Fastmail, and the files
//! it carries. Reading never asks first, as other reads do. Email content is never logged.

use crate::{
    account::user::User,
    apps::{
        feeds::mail::{addresses, recipients, timestamp},
        markdown::is_html,
        permissions::read_record,
    },
    protocol::{
        Email, EmailAttachment, EmailAttachmentData, EmailBody, EmailRef, MAX_EMAIL_ATTACHMENT,
        MailApp,
    },
    tools::{
        fetch,
        files::{McpFile, clean_name, fastmail_file},
    },
};
use anyhow::{Context, Result, bail};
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

/// What Composio puts in place of a link it takes for a secret.
const COMPOSIO_MASK: &str = "***REDACTED***";

/// The start of the ID of a file Gmail sent inside its message, followed by its part ID.
const GMAIL_PART: &str = "part:";
/// The longest attachment ID taken; mailboxes' own are far shorter.
const MAX_ATTACHMENT_ID: usize = 4096;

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

/// Why a file of an email could not be downloaded.
#[derive(Debug, thiserror::Error)]
pub(crate) enum AttachmentError {
    #[error("not a file Thingy can download")]
    Invalid,
    #[error("the file is larger than {} MiB", MAX_EMAIL_ATTACHMENT >> 20)]
    TooLarge,
    #[error("Fastmail gives only PDFs and pictures as files")]
    NotFromFastmail,
    #[error(transparent)]
    Unread(#[from] anyhow::Error),
}

/// Where the files of an email come from: the user's own mailboxes, so a call reaches no
/// one else's.
pub(crate) trait Mailboxes {
    /// What read tool `read` answers with `args`, in Fastmail account `account` for a
    /// Fastmail tool.
    async fn read(
        &self,
        read: &str,
        account: Option<&str>,
        args: Map<String, Value>,
    ) -> Result<Value>;

    /// The file at the public URL `url`, which a mailbox's read gave.
    async fn download(&self, url: &str) -> Result<Vec<u8>>;

    /// Fastmail attachment `blob_id` of `email_id`; `None` when Fastmail gives only its text.
    async fn fastmail_file(
        &self,
        account: Option<&str>,
        email_id: &str,
        blob_id: &str,
    ) -> Result<Option<McpFile>>;
}

impl Mailboxes for User {
    async fn read(
        &self,
        read: &str,
        account: Option<&str>,
        args: Map<String, Value>,
    ) -> Result<Value> {
        read_record(self, read, account, args).await
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>> {
        // Past the most sent, so a larger file reads whole and is refused as too large.
        Ok(fetch::fetch_at_most(url, fetch::MAX_DOWNLOAD).await?.data)
    }

    async fn fastmail_file(
        &self,
        account: Option<&str>,
        email_id: &str,
        blob_id: &str,
    ) -> Result<Option<McpFile>> {
        fastmail_file(self, account, email_id, blob_id).await
    }
}

/// The file `id` of `email`, as `name`, from its mailbox's own read tools.
pub(crate) async fn email_attachment(
    mailboxes: &impl Mailboxes,
    email: &EmailRef,
    id: &str,
    name: &str,
) -> Result<EmailAttachmentData, AttachmentError> {
    let id = id.trim();

    if email.app == MailApp::Unknown
        || email.id.trim().is_empty()
        || id.is_empty()
        || id.len() > MAX_ATTACHMENT_ID
    {
        return Err(AttachmentError::Invalid);
    }

    let name = clean_name(name);
    let account = email.account.as_deref();
    let (mime, data) = match email.app {
        MailApp::Gmail => match id.strip_prefix(GMAIL_PART) {
            Some(part) => (None, gmail_inline(mailboxes, &email.id, part).await?),
            None => {
                let args = object(json!({
                    "message_id": email.id,
                    "attachment_id": id,
                    "file_name": name,
                    "user_id": "me",
                }));
                let found = mailboxes.read("GMAIL_GET_ATTACHMENT", None, args).await?;
                downloaded(mailboxes, &found).await?
            }
        },
        MailApp::Outlook => {
            let args = object(json!({
                "message_id": email.id,
                "attachment_id": id,
                "file_name": name,
            }));
            let found = mailboxes
                .read("OUTLOOK_DOWNLOAD_OUTLOOK_ATTACHMENT", None, args)
                .await?;
            downloaded(mailboxes, &found).await?
        }
        MailApp::Fastmail => {
            let file = mailboxes
                .fastmail_file(account, &email.id, id)
                .await?
                .ok_or(AttachmentError::NotFromFastmail)?;
            (file.mime, file.data)
        }
        MailApp::Unknown => return Err(AttachmentError::Invalid),
    };

    if data.len() as u64 > MAX_EMAIL_ATTACHMENT {
        return Err(AttachmentError::TooLarge);
    }

    Ok(EmailAttachmentData { name, mime, data })
}

/// The MIME type and bytes of the file a Composio download answered with, whose `s3url`
/// holds it.
async fn downloaded(
    mailboxes: &impl Mailboxes,
    found: &Value,
) -> Result<(Option<String>, Vec<u8>)> {
    let file = [&found["file"], &found["data"]["file"], found]
        .into_iter()
        .find(|file| file["s3url"].is_string())
        .context("the download named no file")?;
    let url = file["s3url"].as_str().unwrap_or_default();
    let mime = file["mimetype"].as_str().map(str::to_owned);
    Ok((mime, mailboxes.download(url).await?))
}

/// The bytes of part `part` of Gmail message `id`, a file Gmail sent inside the message.
async fn gmail_inline(mailboxes: &impl Mailboxes, id: &str, part: &str) -> Result<Vec<u8>> {
    let args = object(json!({"message_id": id, "format": "full"}));
    let found = mailboxes
        .read("GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID", None, args)
        .await?;
    let data = gmail_part_data(&found["payload"], part).context("the message has no such part")?;
    Ok(GMAIL_BASE64.decode(data.trim())?)
}

/// The base64url body of the part with ID `id` in `part` or the parts in it.
fn gmail_part_data<'a>(part: &'a Value, id: &str) -> Option<&'a str> {
    if part["partId"].as_str() == Some(id) {
        return part["body"]["data"].as_str();
    }

    part["parts"]
        .as_array()?
        .iter()
        .find_map(|inner| gmail_part_data(inner, id))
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
        .filter_map(|file| {
            let id = file["attachmentId"].as_str().map(str::to_owned);
            attachment(&file["filename"], &file["mimeType"], &file["size"], id)
        })
        .collect();
    let mut parts = Vec::new();
    gmail_files(payload, &mut parts);

    if attachments.is_empty() {
        attachments = parts;
    } else {
        // The list can leave out a file's ID; its part in the payload has it.
        for file in attachments.iter_mut().filter(|file| file.id.is_none()) {
            file.id = parts
                .iter()
                .find(|part| part.name == file.name)
                .and_then(|part| part.id.clone());
        }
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

/// Puts the text Gmail sent back into every Gmail message under `value`, and says whether it
/// changed one. Composio masks links such as unsubscribe ones in `messageText` and in the
/// headers, but not in the base64 body under `payload`.
pub(crate) fn restore_gmail_text(value: &mut Value) -> bool {
    match value {
        // Counted rather than `any`, which would stop at the first one.
        Value::Array(items) => {
            items
                .iter_mut()
                .map(restore_gmail_text)
                .filter(|&restored| restored)
                .count()
                > 0
        }
        Value::Object(fields)
            if fields.get("messageText").is_some_and(Value::is_string)
                && fields.get("payload").is_some_and(Value::is_object) =>
        {
            restore_message(fields)
        }
        Value::Object(fields) => {
            fields
                .values_mut()
                .map(restore_gmail_text)
                .filter(|&restored| restored)
                .count()
                > 0
        }
        _ => false,
    }
}

/// Replaces the `messageText` of one Gmail message with its decoded body, in the format
/// Composio chose. The base64 copies and the masked headers are then of no use to the model.
fn restore_message(message: &mut Map<String, Value>) -> bool {
    let payload = &message["payload"];
    let kinds = if is_html(message["messageText"].as_str().unwrap_or_default()) {
        ["text/html", "text/plain"]
    } else {
        ["text/plain", "text/html"]
    };
    let body = kinds
        .into_iter()
        .filter_map(|kind| gmail_part(payload, kind))
        .find(|text| !text.trim().is_empty());
    let restored = body.is_some();

    if let Some(body) = body {
        message.insert("messageText".to_owned(), Value::from(body));
    }

    let Some(payload) = message.get_mut("payload") else {
        return restored;
    };
    let unmasked = drop_masked_headers(payload);

    if restored {
        drop_text_data(payload);
    }

    restored || unmasked
}

/// Drops the headers of a Gmail `payload` whose value Composio masked, and says whether there
/// was one: the model took a masked `List-Unsubscribe` for the link in the body.
fn drop_masked_headers(payload: &mut Value) -> bool {
    let Some(headers) = payload["headers"].as_array_mut() else {
        return false;
    };
    let all = headers.len();
    headers.retain(|header| {
        !header["value"]
            .as_str()
            .is_some_and(|value| value.contains(COMPOSIO_MASK))
    });
    headers.len() < all
}

/// Drops the base64 of the text parts in `part`, keeping that of files.
fn drop_text_data(part: &mut Value) {
    let is_text = part["mimeType"].as_str().is_some_and(|kind| {
        kind.eq_ignore_ascii_case("text/html") || kind.eq_ignore_ascii_case("text/plain")
    });
    let is_file = part["filename"]
        .as_str()
        .is_some_and(|name| !name.is_empty());

    if is_text
        && !is_file
        && let Some(body) = part["body"].as_object_mut()
    {
        body.remove("data");
    }

    for inner in part["parts"].as_array_mut().into_iter().flatten() {
        drop_text_data(inner);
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

/// The parts of a Gmail message that are files, by name. A file Gmail sent inside the message
/// has no attachment ID, so it goes by its part ID with `GMAIL_PART`.
fn gmail_files(part: &Value, found: &mut Vec<EmailAttachment>) {
    let body = &part["body"];
    let id = match (body["attachmentId"].as_str(), part["partId"].as_str()) {
        (Some(id), _) => Some(id.to_owned()),
        (None, Some(part)) if body["data"].is_string() => Some(format!("{GMAIL_PART}{part}")),
        _ => None,
    };

    if let Some(file) = attachment(&part["filename"], &part["mimeType"], &body["size"], id) {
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
        .filter_map(|file| {
            let id = file["id"].as_str().map(str::to_owned);
            attachment(&file["name"], &file["contentType"], &file["size"], id)
        })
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
            .filter_map(|file| {
                let id = file["blobId"].as_str().map(str::to_owned);
                attachment(&file["name"], &file["type"], &file["size"], id)
            })
            .take(MAX_ATTACHMENTS)
            .collect(),
    }
}

/// A named file; `None` for a part with no name.
fn attachment(
    name: &Value,
    mime: &Value,
    size: &Value,
    id: Option<String>,
) -> Option<EmailAttachment> {
    let name = name.as_str()?.trim();
    (!name.is_empty()).then(|| EmailAttachment {
        name: name.to_owned(),
        mime: mime.as_str().map(str::to_owned),
        size: size.as_u64(),
        id: id.filter(|id| !id.trim().is_empty()),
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
            text.truncate(text.floor_char_boundary(MAX_BODY_BYTES));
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
