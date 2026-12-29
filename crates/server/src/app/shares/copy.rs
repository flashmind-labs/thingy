//! What of a chat's text may travel: checked by the server that sends it, and
//! again by the one that gets it.

use crate::{
    invisible,
    protocol::{ApiError, IncomingRefusal, SharedCopy, SharedText, http},
};
use chrono::{DateTime, Utc};
use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use thingy_markdown::Formulas;
use url::Url;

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
/// It does not show, and breaks a mark that it is put into: what the mark began is text then.
const WORD_JOINER: char = '\u{2060}';
/// The most of a picture's description that the apps show on its place
/// (`apps/desktop/src/share/held-picture.ts`).
const MAX_DESCRIPTION_CHARS: usize = 80;
/// The longest name of a language that stays beside a block of code.
const MAX_LANGUAGE_CHARS: usize = 16;
/// The most passes that clean a message; known texts settle in three.
const CLEANING_PASSES: usize = 6;
/// The most text all passes over a copy may read together: six times the
/// largest copy, as one with formulas is read twice in a pass. The parser takes up to
/// 0.3 s for one time, and 1 s with formulas.
const MAX_PARSED_BYTES: usize = 6 * MAX_COPY_BYTES;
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
/// card, no words that only a model sees, no empty messages, some text and at
/// most `MAX_COPY_BYTES`. The sender runs it on what it shares; the recipient
/// must run it on what it gets, as it does not trust the sender.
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
    let spaced: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let line = invisible::dropped(&spaced);
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let line: String = line.chars().take(most).collect();
    (!line.trim().is_empty()).then_some(line)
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
    // First, as they can split what the parser looks for, and the word joiners of
    // a pass stay. Lines end in one way then: the parser takes very long for some
    // text with others.
    let mut text = invisible::message(text);

    for _ in 0..CLEANING_PASSES {
        effort.spend_on(&text)?;
        let mut cleaned = cleaning_pass(&text, Reader::Plain);

        if may_hold_formulas(&cleaned) {
            effort.spend_on(&cleaned)?;
            cleaned = cleaning_pass(&cleaned, Reader::Formulas);
        }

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

/// Whether an app can read a formula in `text`.
fn may_hold_formulas(text: &str) -> bool {
    ["$", "\\(", "\\["].iter().any(|open| text.contains(open))
}

/// Who reads the Markdown. They differ in what is a formula, and so in what is code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reader {
    /// It knows no formulas, like the web app.
    Plain,
    /// It reads them as the desktop does (`apps/desktop/core/src/chat/markdown.rs`).
    Formulas,
}

/// `text` with each fenced `openui` block replaced by `CARD_NOTE`, every HTML tag outside
/// code made text, and no words that `reader` draws nowhere.
///
/// The parser says what it draws. Every other part of the text may hold only marks: words
/// there show as text after this, or are gone. So a construct that is not named here loses
/// its words too.
fn cleaning_pass(text: &str, reader: Reader) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;
    let (source, options) = match reader {
        Reader::Plain => (None, options),
        Reader::Formulas => (Some(Formulas::new(text)), options | Options::ENABLE_MATH),
    };
    let read = source.as_ref().map_or(text, |source| &source.text);
    let mut pass = Pass {
        text,
        at: 0,
        out: String::with_capacity(text.len()),
        links: Vec::new(),
        words: String::new(),
    };

    for (event, range) in Parser::new_ext(read, options).into_offset_iter() {
        let range = match &source {
            Some(source) => source.in_message(range),
            None => range,
        };
        pass.take(event, range);
    }

    pass.skip_to(text.len());
    pass.out
}

/// One pass over a text.
struct Pass<'a> {
    text: &'a str,
    /// What comes before is in `out`, or gone.
    at: usize,
    out: String,
    /// The links and pictures that are open, the outer first.
    links: Vec<OpenLink<'a>>,
    /// What shows of the outermost of them so far.
    words: String,
}

struct OpenLink<'a> {
    is_picture: bool,
    address: CowStr<'a>,
    has_title: bool,
    /// Where its own words begin in `Pass::words`.
    words_from: usize,
}

impl<'a> Pass<'a> {
    fn take(&mut self, event: Event<'a>, range: Range<usize>) {
        // Inside a block that was taken whole.
        if range.end <= self.at && !range.is_empty() {
            return;
        }

        match event {
            Event::Start(Tag::CodeBlock(kind)) => self.code_block(&kind, range),
            Event::Start(Tag::Item) => {
                self.skip_to(range.start);
                // The number of the item, which shows, if not always as it is written.
                let digits = self.text[range]
                    .bytes()
                    .take(9)
                    .take_while(u8::is_ascii_digit)
                    .count();
                self.keep_to(self.at + digits);
            }
            Event::Start(Tag::BlockQuote(Some(_))) => {
                self.skip_to(range.start);
                // One of five fixed words, such as `[!NOTE]`.
                let label = self.text[range].find(']').map_or(0, |end| end + 1);
                self.keep_to(self.at + label);
            }
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                ..
            }) => {}
            Event::Start(Tag::Link {
                dest_url, title, ..
            }) => self.open_link(false, dest_url, &title, range),
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => self.open_link(true, dest_url, &title, range),
            Event::End(TagEnd::Link | TagEnd::Image) => self.close_link(range),
            Event::Text(shown) => {
                self.skip_to(range.start);

                // The only text that is written in another way is a character's code.
                if self.text[range.clone()].starts_with('&') && invisible::message(&shown) != *shown
                {
                    self.at = range.end;
                } else {
                    self.keep_to(range.end);
                    self.show(&shown);
                }
            }
            Event::Code(shown) => {
                self.skip_to(range.start);
                self.out.push_str(&self.text[range.clone()]);
                self.at = range.end;
                self.show(&shown);
            }
            Event::InlineMath(_) | Event::DisplayMath(_) => {
                self.skip_to(range.start);
                push_formula(&mut self.out, &self.text[range.clone()]);
                self.at = range.end;
            }
            Event::Html(_)
            | Event::InlineHtml(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::TaskListMarker(_) => {
                self.skip_to(range.start);
                self.keep_to(range.end);
            }
            // Those that end and begin are only marks. Notes are not read at all.
            Event::Start(_) | Event::End(_) | Event::FootnoteReference(_) => {}
        }
    }

    /// Copies the text up to `end`, which shows, with no HTML tag left in it.
    fn keep_to(&mut self, end: usize) {
        push_without_tags(&mut self.out, self.text, self.at..end.max(self.at));
        self.at = end.max(self.at);
    }

    /// Goes to `end` past what no app draws. Its marks stay, and a definition of a link shows
    /// from now on. Other words go.
    fn skip_to(&mut self, end: usize) {
        let part = self.at..end.max(self.at);
        let marks = |c: char| c.is_ascii_punctuation() || c.is_whitespace() || c == WORD_JOINER;
        let skipped = &self.text[part.clone()];

        if skipped.chars().all(marks) {
            return self.keep_to(part.end);
        }

        let shown = match skipped.contains("]:") {
            true => skipped.replace("]:", &format!("]{WORD_JOINER}:")),
            false => skipped.chars().filter(|c| marks(*c)).collect(),
        };
        push_without_tags(&mut self.out, &shown, 0..shown.len());
        self.at = part.end;
    }

    /// Notes that `text` shows.
    fn show(&mut self, text: &str) {
        if !self.links.is_empty() {
            self.words.push_str(text);
        }
    }

    /// A block of code shows whole, but not what stands beside its fence.
    fn code_block(&mut self, kind: &CodeBlockKind<'_>, range: Range<usize>) {
        self.skip_to(range.start);
        self.at = range.end;
        let block = &self.text[range];
        let CodeBlockKind::Fenced(info) = kind else {
            return self.out.push_str(block);
        };

        if is_card(info) {
            self.out.push_str(CARD_NOTE);

            // The text after the block stays on its own line.
            if block.ends_with('\n') {
                self.out.push('\n');
            }

            return;
        }

        let line = &block[..block.find('\n').unwrap_or(block.len())];
        let mark = if line.starts_with('`') { '`' } else { '~' };
        let beside = line.trim_start_matches(mark);
        let (fence, code) = (&line[..line.len() - beside.len()], &block[line.len()..]);
        self.out.push_str(fence);
        self.out.push_str(language(beside));
        self.out.push_str(code);
    }

    fn open_link(
        &mut self,
        is_picture: bool,
        address: CowStr<'a>,
        title: &str,
        range: Range<usize>,
    ) {
        self.skip_to(range.start);

        if self.links.is_empty() {
            self.words.clear();
        }

        self.links.push(OpenLink {
            is_picture,
            address,
            has_title: !title.is_empty(),
            words_from: self.words.len(),
        });
    }

    /// Ends the innermost link or picture. It stays one when all that it holds shows: its
    /// title goes, and one whose address does not show becomes text.
    fn close_link(&mut self, range: Range<usize>) {
        let is_autolink = self.text[range.clone()].starts_with('<');
        let Some(link) = (!is_autolink).then(|| self.links.pop()).flatten() else {
            return;
        };
        let rest = &self.text[self.at.min(range.end)..range.end];
        // Without an address here it is a reference, whose definition shows from now on.
        let Some(split) = rest.find("](") else {
            return self.keep_to(range.end);
        };

        let words = &self.words[link.words_from..];
        let in_picture = self.links.iter().any(|outer| outer.is_picture);
        let shows = !in_picture
            && shows_address(&link.address, words)
            && !(link.is_picture && words.chars().count() > MAX_DESCRIPTION_CHARS);

        if shows && !link.has_title {
            return self.keep_to(range.end);
        }

        let (before, after) = rest.split_at(split + 1);
        let end = match shows {
            true => format!("{before}({})", address_in(&after[1..])),
            false => format!("{before}{WORD_JOINER}{after}"),
        };
        push_without_tags(&mut self.out, &end, 0..end.len());
        self.at = range.end;
    }
}

/// Whether the apps show where a link or picture with these `words` goes. They name a web
/// address beside it, but for a user name in it, and say nothing of any other.
fn shows_address(address: &str, words: &str) -> bool {
    let is_web = Url::parse(address).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
    });
    is_web || words.contains(address.strip_prefix("mailto:").unwrap_or(address))
}

/// The address at the start of `inside`, what the brackets after a link's words hold.
fn address_in(inside: &str) -> &str {
    let inside = inside.trim_start();
    let end = match inside.starts_with('<') {
        true => inside.find('>').map(|end| end + 1),
        false => inside.find(|c: char| c.is_whitespace()),
    };
    &inside[..end.unwrap_or(inside.len())]
}

/// What of `beside`, the words after a fence, tells the language of the code. Nothing of
/// them shows, so it has to look like one.
fn language(beside: &str) -> &str {
    let marks = beside.len() - beside.trim_start().len();
    let named = |c: char| c.is_ascii_alphanumeric() || "+#._-".contains(c);
    let word = &beside[marks..];
    let word = &word[..word.find(|c| !named(c)).unwrap_or(word.len())];

    match word.len() {
        1..=MAX_LANGUAGE_CHARS => &beside[..marks + word.len()],
        _ => "",
    }
}

/// Appends `formula` so that the desktop's renderer (pulldown-latex) draws all of its words. A
/// comment becomes a part of it. A command that defines something, or that takes words it
/// does not draw, is made one that the renderer does not know, so the formula shows as it is
/// written.
fn push_formula(out: &mut String, formula: &str) {
    let mut rest = formula;

    while let Some(at) = rest.find(['\\', '%']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];

        if let Some(after) = rest.strip_prefix('%') {
            out.push_str("\\%");
            rest = after;
            continue;
        }

        let letters = rest[1..].bytes().take_while(u8::is_ascii_alphabetic);
        let name_len = match letters.count() {
            0 => rest[1..].chars().next().map_or(0, char::len_utf8),
            letters => letters,
        };
        let (command, after) = rest.split_at(1 + name_len);

        match &command[1..] {
            // The space after a line can stand in brackets.
            "\\" if !is_length(after, '[', ']') => {
                out.push_str(command);
                out.push(WORD_JOINER);
            }
            name if hides_words(name, after) => {
                out.push('\\');
                out.push(WORD_JOINER);
                out.push_str(name);
            }
            _ => out.push_str(command),
        }

        rest = after;
    }

    out.push_str(rest);
}

/// Whether the command `name` before `after` can take words that a renderer does not draw.
fn hides_words(name: &str, after: &str) -> bool {
    match name {
        "def" | "edef" | "gdef" | "xdef" | "let" | "futurelet" | "newcommand" | "renewcommand"
        | "providecommand" | "genfrac" | "Space" | "phantom" | "hphantom" | "vphantom" => true,
        "hspace" | "kern" | "mkern" | "hskip" | "mskip" => !is_length(after, '{', '}'),
        "begin" => ["alignat", "alignedat"].iter().any(|counted| {
            let after = after.trim_start();
            let columns = after
                .strip_prefix(&format!("{{{counted}}}"))
                .or_else(|| after.strip_prefix(&format!("{{{counted}*}}")));
            columns.is_some_and(|columns| !is_length(columns, '{', '}'))
        }),
        _ => false,
    }
}

/// Whether what `after` starts with between `open` and `close`, if it does, is a number with
/// a unit of two letters or with none.
fn is_length(after: &str, open: char, close: char) -> bool {
    let Some(inside) = after.trim_start().strip_prefix(open) else {
        return true;
    };
    let inside = inside.split(close).next().unwrap_or_default().trim();
    let unit = inside.trim_start_matches(|c: char| c.is_ascii_digit() || "+-., ".contains(c));
    unit.is_empty() || unit.len() == 2 && unit.bytes().all(|c| c.is_ascii_lowercase())
}

/// Appends `part` of `text` with no HTML tag left in it: a word joiner, which does not
/// show, follows each `<` that could start one.
fn push_without_tags(out: &mut String, text: &str, part: Range<usize>) {
    let mut kept = part.start;

    for (at, _) in text[part.clone()].match_indices('<') {
        let after = part.start + at + 1;
        let next = text[after..].chars().next();

        if next.is_some_and(|next| next.is_ascii_alphabetic() || "/!?".contains(next)) {
            out.push_str(&text[kept..after]);
            out.push(WORD_JOINER);
            kept = after;
        }
    }

    out.push_str(&text[kept..part.end]);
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
