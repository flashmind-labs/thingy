//! An email as the reader shows it: HTML cleaned of scripts, forms and
//! anything that loads on its own, with remote pictures kept back until the
//! user asks for them, since a picture is how a sender sees an email opened.

use regex::Regex;
use serde::Serialize;
use std::{
    collections::HashSet,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};
use thingy_proto::{Email, EmailAttachment, EmailBody};

/// An email for the reader, its HTML already clean.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EmailView {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    /// RFC 3339 in UTC, when the mailbox said.
    pub date: Option<String>,
    pub body: EmailViewBody,
    pub attachments: Vec<EmailAttachment>,
}

/// An email's body: plain text, or HTML cleaned twice, without its remote
/// pictures and with them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EmailViewBody {
    Text {
        text: String,
    },
    Html {
        /// Shown first: remote pictures and backgrounds left out.
        blocked: String,
        /// After the user chose to show pictures.
        shown: String,
        /// Whether the email has remote pictures to show.
        remote_images: bool,
    },
}

impl From<Email> for EmailView {
    fn from(email: Email) -> Self {
        let body = match email.body {
            EmailBody::Text { text } => EmailViewBody::Text { text },
            EmailBody::Html { html } => {
                let blocked = clean_email_html(&html, Pictures::Blocked);
                EmailViewBody::Html {
                    shown: clean_email_html(&html, Pictures::Shown).html,
                    remote_images: blocked.remote,
                    blocked: blocked.html,
                }
            }
        };
        Self {
            subject: email.subject,
            from: email.from,
            to: email.to,
            cc: email.cc,
            date: email.date,
            body,
            attachments: email.attachments,
        }
    }
}

/// Whether a cleaned email keeps its remote pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pictures {
    Blocked,
    Shown,
}

/// HTML cleaned for the reader, and whether it named remote pictures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanEmail {
    pub html: String,
    pub remote: bool,
}

/// Layout tags emails use beyond ammonia's defaults. `style` blocks stay so
/// emails keep their look; the reader's frame lets their CSS load nothing.
const EMAIL_TAGS: &[&str] = &["center", "font", "style"];
/// Tags whose content goes with them, rather than showing as text.
const DROPPED_WITH_CONTENT: &[&str] = &["script", "title", "head", "noscript", "template"];
/// Presentational attributes emails lay themselves out with.
const EMAIL_ATTRIBUTES: &[&str] = &[
    "style",
    "class",
    "align",
    "valign",
    "width",
    "height",
    "bgcolor",
    "color",
    "face",
    "size",
    "border",
    "cellpadding",
    "cellspacing",
    "dir",
];
/// Address schemes the reader keeps: web links, and `data:` for pictures
/// inside the email; the filter keeps `data:` off links.
const URL_SCHEMES: &[&str] = &["http", "https", "data"];

/// A CSS `url(...)` that reaches the network: anything but `data:`.
static REMOTE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)url\(\s*['"]?\s*(?:https?:)?//[^)]*\)"#).expect("a valid pattern")
});
/// CSS that loads more CSS.
static CSS_IMPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)@import[^;]*;?").expect("a valid pattern"));

/// `html`, an email as its sender wrote it, with nothing that runs, submits
/// or navigates on its own, and, unless `pictures` shows them, no picture or
/// background that loads from the network.
pub fn clean_email_html(html: &str, pictures: Pictures) -> CleanEmail {
    // The filter must own what it notes, as the cleaner keeps it.
    let remote = Arc::new(AtomicBool::new(false));
    let noted = Arc::clone(&remote);
    let blocked = pictures == Pictures::Blocked;
    let tags: HashSet<&str> = ammonia::Builder::default()
        .clone_tags()
        .into_iter()
        .chain(EMAIL_TAGS.iter().copied())
        .filter(|tag| !DROPPED_WITH_CONTENT.contains(tag))
        .collect();
    let mut builder = ammonia::Builder::default();
    builder
        .tags(tags)
        .clean_content_tags(DROPPED_WITH_CONTENT.iter().copied().collect())
        .add_generic_attributes(EMAIL_ATTRIBUTES)
        .url_schemes(URL_SCHEMES.iter().copied().collect())
        .link_rel(Some("noopener noreferrer"))
        .strip_comments(true)
        .attribute_filter(
            move |element, attribute, value| match (element, attribute) {
                ("img", "src") if is_remote(value) => {
                    noted.store(true, Ordering::Relaxed);
                    (!blocked).then(|| value.into())
                }
                // Pictures inside the email (`cid:`) never come with it.
                ("img", "src") if !value.trim_start().starts_with("data:") => None,
                ("img", "srcset") => None,
                (_, "href") if value.trim_start().to_ascii_lowercase().starts_with("data:") => None,
                (_, "style") => {
                    let style = CSS_IMPORT.replace_all(value, "");

                    if REMOTE_URL.is_match(&style) {
                        noted.store(true, Ordering::Relaxed);
                    }

                    Some(if blocked {
                        REMOTE_URL.replace_all(&style, "none").into_owned().into()
                    } else {
                        style.into_owned().into()
                    })
                }
                _ => Some(value.into()),
            },
        );
    let clean = builder.clean(html).to_string();
    // `style` blocks are text to the cleaner, so their imports and remote
    // URLs are taken out here; the frame's policy refuses them as well.
    let clean = clean_style_blocks(&clean, blocked, &remote);

    CleanEmail {
        html: clean,
        remote: remote.load(Ordering::Relaxed),
    }
}

/// `html` with the CSS of each `style` block freed of imports and, when
/// `blocked`, of remote URLs; notes in `remote` when it had any.
fn clean_style_blocks(html: &str, blocked: bool, remote: &AtomicBool) -> String {
    static STYLE_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)(<style[^>]*>)(.*?)(</style>)").expect("a valid pattern")
    });
    STYLE_BLOCK
        .replace_all(html, |caps: &regex::Captures<'_>| {
            let css = CSS_IMPORT.replace_all(&caps[2], "");

            if REMOTE_URL.is_match(&css) {
                remote.store(true, Ordering::Relaxed);
            }

            let css = if blocked {
                REMOTE_URL.replace_all(&css, "none")
            } else {
                css
            };
            format!("{}{css}{}", &caps[1], &caps[3])
        })
        .into_owned()
}

/// Whether a picture's address loads it from the network.
fn is_remote(src: &str) -> bool {
    let src = src.trim_start().to_ascii_lowercase();
    src.starts_with("http:") || src.starts_with("https:") || src.starts_with("//")
}

#[cfg(test)]
#[path = "../tests/chat_email.rs"]
mod tests;
