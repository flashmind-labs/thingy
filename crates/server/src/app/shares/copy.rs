//! What of a chat's text may travel: checked by the server that sends it, and
//! again by the one that gets it.

use crate::protocol::{ApiError, IncomingRefusal, SharedCopy, SharedText, http};
use chrono::{DateTime, Utc};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};

/// The most bytes an encoded copy takes. Both servers check it, so it bounds
/// what a peer can send.
pub(crate) const MAX_COPY_BYTES: usize = 4 * 1024 * 1024;
/// The most messages in a copy. An app that opens the added chat gets each with
/// about 100 bytes around its text, and all of it has to fit in one reply.
const MAX_MESSAGES: usize = 20_000;
/// The earliest time a copied message can have, 2000-01-01, in milliseconds.
const FIRST_SENT_AT: i64 = 946_684_800_000;
/// What stands in for an interactive block, which would act as whoever views it.
const CARD_NOTE: &str = "[Interactive card, not shared]";
/// The most passes that clean a message; known texts settle in three.
const CLEANING_PASSES: usize = 6;
/// The most text all passes over a copy may read together: three times the
/// largest copy. The parser takes up to 0.3 s for one time.
const MAX_PARSED_BYTES: usize = 3 * MAX_COPY_BYTES;
/// The most `nesting_cost` all passes over a copy may have together. The parser
/// takes 1 to 2 ns for each. A 4 MiB chat of short nested lists has about a
/// tenth of it.
const MAX_NESTING_COST: u64 = 20_000_000;
/// The longest title a copy from another server keeps, in characters.
const MAX_TITLE_CHARS: usize = 200;

/// Why a chat's text is not one that can be shared.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unshareable {
    #[error("this chat has no text to share")]
    Empty,
    #[error("this chat is too long to share")]
    TooLarge,
    #[error("this chat has a message that is too complex to share")]
    TooNested,
    #[error("this chat has a message that cannot be made safe to share")]
    Unsettled,
    #[error("this chat could not be encoded")]
    Encode(#[from] rmp_serde::encode::Error),
}

impl From<Unshareable> for ApiError {
    fn from(error: Unshareable) -> Self {
        match error {
            Unshareable::Empty
            | Unshareable::TooLarge
            | Unshareable::TooNested
            | Unshareable::Unsettled => Self::bad_request(error.to_string()),
            Unshareable::Encode(error) => anyhow::Error::from(error).into(),
        }
    }
}

/// Why the recipient's server did not keep a copy.
impl From<Unshareable> for IncomingRefusal {
    fn from(error: Unshareable) -> Self {
        match error {
            Unshareable::Empty => Self::NoText,
            Unshareable::TooLarge => Self::TooLong,
            Unshareable::TooNested | Unshareable::Unsettled => Self::TooComplex,
            Unshareable::Encode(_) => Self::Unavailable,
        }
    }
}

/// `copy` as it may travel, with its encoded bytes: nothing in it draws a
/// card, no empty messages, some text and at most `MAX_COPY_BYTES`. The sender
/// runs it on what it shares; the recipient must run it on what it gets, as it
/// does not trust the sender.
pub(crate) fn sharable(mut copy: SharedCopy) -> Result<(SharedCopy, Vec<u8>), Unshareable> {
    let mut effort = Effort {
        bytes: MAX_PARSED_BYTES,
        nesting: MAX_NESTING_COST,
    };

    for message in &mut copy.messages {
        message.text = without_cards(&message.text, &mut effort)?;
    }

    copy.messages
        .retain(|message| !message.text.trim().is_empty());

    if copy.messages.is_empty() {
        return Err(Unshareable::Empty);
    }

    if copy.messages.len() > MAX_MESSAGES {
        return Err(Unshareable::TooLarge);
    }

    let encoded = http::encode(&copy)?;

    if encoded.len() > MAX_COPY_BYTES {
        return Err(Unshareable::TooLarge);
    }

    Ok((copy, encoded))
}

/// `sharable` for a copy another server sent at `now`, whose title and times are
/// a stranger's too.
pub(super) fn received(
    mut copy: SharedCopy,
    now: DateTime<Utc>,
) -> Result<(SharedCopy, Vec<u8>), Unshareable> {
    copy.title =
        plain_line(&copy.title, MAX_TITLE_CHARS).unwrap_or_else(|| "Shared chat".to_owned());

    if copy.messages.len() > MAX_MESSAGES {
        return Err(Unshareable::TooLarge);
    }

    set_rising_times(&mut copy.messages, now);
    sharable(copy)
}

/// Gives each message a time of its own, later than the one before it, from
/// `FIRST_SENT_AT` to just before `now`. Turns are found by their time, and the
/// sender's order stays whatever the times say.
fn set_rising_times(messages: &mut [SharedText], now: DateTime<Utc>) {
    let mut earliest = FIRST_SENT_AT;

    for message in messages.iter_mut() {
        message.sent_at = message.sent_at.max(earliest);
        earliest = message.sent_at.saturating_add(1);
    }

    let mut latest = now.timestamp_millis() - 1;

    for message in messages.iter_mut().rev() {
        message.sent_at = message.sent_at.min(latest);
        latest = message.sent_at - 1;
    }
}

/// A stranger's `text` as one line of at most `most` characters, with nothing
/// in it that acts on the text around it: no control characters, and none
/// that change its direction or that nobody sees. `None` when nothing is left.
pub(super) fn plain_line(text: &str, most: usize) -> Option<String> {
    let kept: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| !c.is_control() && !is_hidden(c))
        .collect();
    let line = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let line: String = line.chars().take(most).collect();
    line.chars()
        .any(|c| !c.is_whitespace() && !is_joiner(c))
        .then_some(line)
}

/// Joins or parts the letters beside it, as some scripts and emoji need.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// Changes the direction of the text, or does not show.
fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// What the parser may still do for one copy. It is asked before each pass, as
/// nothing stops the parser once it runs.
struct Effort {
    bytes: usize,
    nesting: u64,
}

impl Effort {
    fn spend_on(&mut self, text: &str) -> Result<(), Unshareable> {
        self.bytes = self
            .bytes
            .checked_sub(text.len())
            .ok_or(Unshareable::Unsettled)?;
        self.nesting = self
            .nesting
            .checked_sub(nesting_cost(text))
            .ok_or(Unshareable::TooNested)?;
        Ok(())
    }
}

/// `text` cleaned until another pass changes nothing: a replaced block can
/// change how the text after it reads. A few passes settle it, and the cap
/// keeps a hostile text from costing more than that.
fn without_cards(text: &str, effort: &mut Effort) -> Result<String, Unshareable> {
    // The desktop drops this character before it reads the Markdown. Lines end
    // in one way, as the parser takes very long for some text with others.
    let mut text = text
        .replace('\u{E000}', "")
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    for _ in 0..CLEANING_PASSES {
        effort.spend_on(&text)?;
        let cleaned = cleaning_pass(&text);

        if cleaned == text {
            return Ok(cleaned);
        }

        text = cleaned;
    }

    Err(Unshareable::Unsettled)
}

/// How much work the quotes and lists in `text` are to the parser. It takes a
/// time linear in the text for everything but these: it goes over every open
/// one again on each line, and over the rest of a line for each marker on it.
/// So this adds up, for each line, the most quotes and lists that can be open
/// and the square of the markers it has.
fn nesting_cost(text: &str) -> u64 {
    let mut cost = 0u64;
    let mut open = 0u64;
    // An empty line before this one: it no longer continues a paragraph, which
    // would keep everything open.
    let mut after_empty = true;
    // The last line with anything on it was an item with no text. After an empty
    // line the parser takes what follows into it with any indentation.
    let mut in_empty_item = false;

    for line in text.as_bytes().split(|&c| c == b'\n') {
        let start = line_start(line);
        let markers = start.quotes + start.items;

        if markers == 0 && start.empty {
            after_empty = true;
        } else {
            let kept = match in_empty_item && after_empty {
                true => open,
                // An item takes two columns, a quote its marker.
                false => open.min(start.quotes + start.columns / 2),
            };
            let here = kept + markers;
            open = if after_empty { here } else { open.max(here) };
            in_empty_item = start.empty && start.items > 0;
            // A marker after four spaces can be text of a paragraph that goes on.
            after_empty = start.empty && !in_empty_item && start.columns < 4;
        }

        cost = cost.saturating_add(open).saturating_add(markers * markers);
    }

    cost
}

/// The quote and list markers a line starts with.
struct LineStart {
    quotes: u64,
    items: u64,
    /// The space between them, in columns; a tab counts as four.
    columns: u64,
    /// Nothing follows them.
    empty: bool,
}

fn line_start(line: &[u8]) -> LineStart {
    let mut start = LineStart {
        quotes: 0,
        items: 0,
        columns: 0,
        empty: false,
    };
    let mut rest = line;

    loop {
        rest = match rest {
            [] => {
                start.empty = true;
                return start;
            }
            [b' ', rest @ ..] => {
                start.columns += 1;
                rest
            }
            [b'\t', rest @ ..] => {
                start.columns += 4;
                rest
            }
            [b'>', rest @ ..] => {
                start.quotes += 1;
                rest
            }
            _ => match after_item_marker(rest) {
                Some(rest) => {
                    start.items += 1;
                    rest
                }
                None => return start,
            },
        };
    }
}

/// What follows the list marker `text` starts with, if it does: a bullet, or a
/// number of up to nine digits, with a space or the line's end after it.
fn after_item_marker(text: &[u8]) -> Option<&[u8]> {
    let digits = text
        .iter()
        .take(9)
        .take_while(|c| c.is_ascii_digit())
        .count();
    let rest = match (digits, &text[digits..]) {
        (0, [b'-' | b'+' | b'*', rest @ ..]) | (1.., [b'.' | b')', rest @ ..]) => rest,
        _ => return None,
    };
    matches!(rest, [] | [b' ' | b'\t', ..]).then_some(rest)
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
