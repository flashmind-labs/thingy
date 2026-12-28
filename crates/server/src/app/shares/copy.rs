//! What of a chat's text may travel: checked by the server that sends it, and
//! again by the one that gets it.

use crate::protocol::{ApiError, SharedCopy, http};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};

/// The most bytes an encoded copy takes. Both servers check it, so it bounds
/// what a peer can send.
pub(crate) const MAX_COPY_BYTES: usize = 4 * 1024 * 1024;
/// What stands in for an interactive block, which would act as whoever views it.
const CARD_NOTE: &str = "[Interactive card, not shared]";
/// The most passes that clean a message; known texts settle in three.
const CLEANING_PASSES: usize = 6;

/// Why a chat's text is not one that can be shared.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unshareable {
    #[error("this chat has no text to share")]
    Empty,
    #[error("this chat is too long to share")]
    TooLarge,
    #[error("this chat has a message that cannot be made safe to share")]
    Unsettled,
    #[error("this chat could not be encoded")]
    Encode(#[from] rmp_serde::encode::Error),
}

impl From<Unshareable> for ApiError {
    fn from(error: Unshareable) -> Self {
        match error {
            Unshareable::Empty | Unshareable::TooLarge | Unshareable::Unsettled => {
                Self::bad_request(error.to_string())
            }
            Unshareable::Encode(error) => anyhow::Error::from(error).into(),
        }
    }
}

/// `copy` as it may travel, with its encoded bytes: nothing in it draws a
/// card, no empty messages, some text and at most `MAX_COPY_BYTES`. The sender
/// runs it on what it shares; the recipient must run it on what it gets, as it
/// does not trust the sender.
pub(crate) fn sharable(mut copy: SharedCopy) -> Result<(SharedCopy, Vec<u8>), Unshareable> {
    for message in &mut copy.messages {
        message.text = without_cards(&message.text)?;
    }

    copy.messages
        .retain(|message| !message.text.trim().is_empty());

    if copy.messages.is_empty() {
        return Err(Unshareable::Empty);
    }

    let encoded = http::encode(&copy)?;

    if encoded.len() > MAX_COPY_BYTES {
        return Err(Unshareable::TooLarge);
    }

    Ok((copy, encoded))
}

/// `text` cleaned until another pass changes nothing: a replaced block can
/// change how the text after it reads. A few passes settle it, and the cap
/// keeps a hostile text from costing more than that.
fn without_cards(text: &str) -> Result<String, Unshareable> {
    // The desktop drops this character before it reads the Markdown.
    let mut text = text.replace('\u{E000}', "");

    for _ in 0..CLEANING_PASSES {
        let cleaned = cleaning_pass(&text);

        if cleaned == text {
            return Ok(cleaned);
        }

        text = cleaned;
    }

    Err(Unshareable::Unsettled)
}

/// `text` with each fenced `openui` block replaced by `CARD_NOTE`, and every
/// HTML tag outside code made text. It finds blocks and code as the desktop's
/// renderer does (`apps/desktop/core/src/chat/markdown.rs`), with one
/// difference: it does not read math, which is inline and moves no fence, so a
/// `$` price never turns later code into a formula. What math turns into is
/// for the desktop's renderer to keep safe.
fn cleaning_pass(text: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;

    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        let card = match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => is_card(&info),
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) | Event::Code(_) => false,
            _ => continue,
        };
        push_without_tags(&mut out, &text[kept..range.start]);
        kept = range.end;

        if !card {
            out.push_str(&text[range]);
            continue;
        }

        out.push_str(CARD_NOTE);

        // The text after the block stays on its own line.
        if text[range].ends_with('\n') {
            out.push('\n');
        }
    }

    push_without_tags(&mut out, &text[kept..]);
    out
}

/// Appends `text` with no HTML tag left in it: a word joiner, which does not
/// show, follows each `<` that could start one.
fn push_without_tags(out: &mut String, text: &str) {
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        out.push(c);

        let opens_tag = c == '<'
            && chars
                .peek()
                .is_some_and(|&next| next.is_ascii_alphabetic() || "/!?".contains(next));

        if opens_tag {
            out.push('\u{2060}');
        }
    }
}

/// Whether the desktop draws a fence with this info string as a card. It
/// takes the names it knows in any case, and otherwise makes the page's class
/// from the text up to the first space, which the page splits on any space.
fn is_card(info: &str) -> bool {
    let named = info.split_whitespace().next().is_some_and(|language| {
        ["openui", "openui-lang", "openui-streaming"]
            .iter()
            .any(|card| language.eq_ignore_ascii_case(card))
    });
    let class = format!("language-{}", info.split(' ').next().unwrap_or_default());

    named
        || class
            .split_ascii_whitespace()
            .any(|class| matches!(class, "language-openui" | "language-openui-streaming"))
}
