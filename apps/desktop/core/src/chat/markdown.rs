//! Replies arrive as Markdown; the bar shows them as HTML cleaned of
//! anything that could run. Math in `$x$`, `$$x$$`, `\(x\)` or `\[x\]`
//! becomes MathML, which WebKit draws natively. ```product blocks become
//! product cards.

use std::{borrow::Cow, cell::LazyCell, ops::Range};

use pulldown_cmark::{
    CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd, TextMergeStream, html,
};
use pulldown_latex::{ParserError, RenderConfig, Storage, config::DisplayMode, push_mathml};
use thingy_markdown::{Fence, Formulas};
use uuid::Uuid;

use crate::chat::products::{self, Product};

// MathML Core elements, and the attributes pulldown-latex writes on them,
// next to `class`.
const MATH_TAGS: &[&str] = &[
    "math",
    "mi",
    "mn",
    "mo",
    "ms",
    "mtext",
    "mspace",
    "mrow",
    "mfrac",
    "msqrt",
    "mroot",
    "msub",
    "msup",
    "msubsup",
    "munder",
    "mover",
    "munderover",
    "mmultiscripts",
    "mprescripts",
    "none",
    "mtable",
    "mtr",
    "mtd",
    "mpadded",
    "mphantom",
    "mstyle",
    "merror",
    "semantics",
    "annotation",
];
const MATH_ATTRIBUTES: &[&str] = &[
    "depth",
    "display",
    "displaystyle",
    "encoding",
    "height",
    "largeop",
    "linethickness",
    "lspace",
    "mathvariant",
    "maxsize",
    "minsize",
    "movablelimits",
    "rspace",
    "scriptlevel",
    "stretchy",
    "style",
    "symmetric",
    "width",
];
// The only properties pulldown-latex puts in a style attribute.
const STYLE_PROPERTIES: &[&str] = &["color", "border-color", "margin-left", "height"];

/// Tells what the renderer wrote from what the message did. The page draws
/// cards, diagrams and layouts by class, so a class stays only on markup that
/// carries this mark. It is new for each render, so no text can hold it, and
/// it is gone from the HTML the page gets.
#[derive(Debug, Clone)]
struct Mark(String);

impl Mark {
    fn new() -> Self {
        Self(Uuid::new_v4().simple().to_string())
    }

    /// The info string the writer turns into a marked class. A block without
    /// a language gets no class.
    fn fence(&self, language: &str) -> String {
        if language.is_empty() {
            return String::new();
        }

        format!("{}{language}", self.0)
    }

    /// The class of a formula's element, keeping only the ones
    /// pulldown-latex writes.
    fn formula(&self, class: &str) -> Option<String> {
        class
            .split_ascii_whitespace()
            .all(is_math_class)
            .then(|| format!("math-{}{class}", self.0))
    }

    /// Stands in for a row of product cards until the HTML is cleaned.
    fn row(&self, i: usize) -> String {
        format!("row-{}-{i};", self.0)
    }

    /// Stands in for the target of a link whose URL is still streaming. The
    /// cleaner drops any attribute holding the mark, leaving `<a>label</a>`.
    fn pending_url(&self) -> String {
        format!("https://{}.invalid", self.0)
    }

    /// The class without its mark, or None for one the message wrote. The
    /// mark must open the value: quotes the message left open can put marked
    /// markup later in a value of its own.
    fn class(&self, value: &str) -> Option<String> {
        if let Some(class) = value
            .strip_prefix("math-")
            .and_then(|rest| rest.strip_prefix(&self.0))
        {
            return Some(class.to_owned());
        }

        let language = value.strip_prefix("language-")?.strip_prefix(&self.0)?;
        Some(format!("language-{language}"))
    }
}

/// What wrote the Markdown, which decides how it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Author {
    /// A reply: product, OpenUI, Mermaid, SVG and 3D fences become cards,
    /// diagrams, drawings and scenes, and a single newline joins lines as
    /// Markdown says.
    Thingy,
    /// What the user typed: every fence stays code, and a single newline
    /// stays a line break, as it was typed.
    User,
    /// A Markdown file, by anyone: every fence stays code.
    File,
}

/// A reply as cleaned HTML.
pub fn to_html(markdown: &str) -> String {
    render(markdown, Author::Thingy)
}

/// What the user sent as cleaned HTML, drawn as a reply is but keeping its
/// line breaks.
pub fn prompt_html(markdown: &str) -> String {
    render(markdown, Author::User)
}

/// A Markdown file as cleaned HTML, drawn as a reply is.
pub fn file_html(markdown: &str) -> String {
    render(markdown, Author::File)
}

fn render(markdown: &str, author: Author) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH;
    let mark = Mark::new();
    let markdown = match author {
        Author::Thingy => close_pending_link(markdown, &mark),
        Author::User | Author::File => Cow::Borrowed(markdown),
    };
    let source = Formulas::new(&markdown).text;
    let mut rows = Vec::new();
    let parsed = Parser::new_ext(&source, options)
        .into_offset_iter()
        .map(|(event, range)| {
            let event = match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                    let language = fence_language(&info, author, &source[range.clone()]);
                    Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language.into())))
                }
                other => other,
            };
            (event, range)
        });
    let events = match author {
        Author::Thingy => product_rows(&source, parsed, &mut rows, &mark),
        Author::User | Author::File => parsed.map(|(event, _)| event).collect(),
    };
    let formulas = LazyCell::new(|| formula_cleaner(&mark));
    let events = autolink(TextMergeStream::new(events.into_iter()))
        .into_iter()
        .map(|event| {
            let (latex, display, delim) = match &event {
                Event::SoftBreak if author == Author::User => return Event::HardBreak,
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language))) => {
                    let marked = mark.fence(language);
                    return Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(marked.into())));
                }
                Event::InlineMath(latex) => (latex, DisplayMode::Inline, "$"),
                Event::DisplayMath(latex) => (latex, DisplayMode::Block, "$$"),
                _ => return event,
            };

            match mathml(latex, display) {
                Some(mathml) => Event::InlineHtml(formulas.clean(&mathml).to_string().into()),
                // Show what the model wrote rather than nothing.
                None => Event::Code(format!("{delim}{latex}{delim}").into()),
            }
        });
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events);
    let out = restore_ip_hosts(out);
    let mut clean = message_cleaner(&mark).clean(&out).to_string();
    // The cards are built from escaped fields, so they go in after cleaning.
    for (i, cards) in rows.iter().enumerate() {
        clean = clean.replacen(&mark.row(i), &products::row(cards), 1);
    }

    // Markup a message left open can turn marked markup into text.
    clean.replace(&mark.0, "")
}

/// Cleans a whole message. Of the classes only the marked ones stay, and no
/// other attribute may hold a mark, so no card goes inside one.
fn message_cleaner(mark: &Mark) -> ammonia::Builder<'static> {
    let mark = mark.clone();
    let mut cleaner = ammonia::Builder::default();
    cleaner
        .add_tags(MATH_TAGS)
        .add_generic_attributes(MATH_ATTRIBUTES)
        .add_generic_attributes(["class"])
        .attribute_filter(move |_, attribute, value| match attribute {
            "class" => mark.class(value).map(Into::into),
            _ if value.contains(&mark.0) => None,
            "style" if !safe_style(value) => None,
            _ => Some(value.into()),
        });
    cleaner
}

/// Cleans one formula before it joins the message. Only MathML may come out of
/// a formula.
fn formula_cleaner(mark: &Mark) -> ammonia::Builder<'static> {
    let mark = mark.clone();
    let mut cleaner = ammonia::Builder::empty();
    cleaner
        .add_tags(MATH_TAGS)
        .add_generic_attributes(MATH_ATTRIBUTES)
        .add_generic_attributes(["class"])
        .attribute_filter(move |_, attribute, value| match attribute {
            "class" => mark.formula(value).map(Into::into),
            "style" if !safe_style(value) => None,
            _ => Some(value.into()),
        });
    cleaner
}

/// Whether pulldown-latex writes `class` on its MathML.
fn is_math_class(class: &str) -> bool {
    class.starts_with("menv-")
        || matches!(class, "cell-left" | "cell-right" | "mop-negated" | "small")
}

/// The one language a fence is drawn by: the first word of its info string,
/// or what tells the page how to draw it. Empty for a fence without one.
fn fence_language(info: &str, author: Author, block: &str) -> String {
    let Some(word) = info.split_whitespace().next() else {
        return String::new();
    };

    if is_drawing_state(word) {
        return String::new();
    }

    match (visual_fence(word), author) {
        (Some(kind), Author::Thingy) if closed(block) => kind.to_owned(),
        (Some(kind), Author::Thingy) => format!("{kind}-pending"),
        // A pasted visual stays its source: the page draws every
        // `language-mermaid`, `language-svg` and `language-3d` block it finds.
        (Some(kind), Author::User | Author::File) => format!("{kind}-source"),
        // An OpenUI block draws as it streams, so the page is told whether it is whole.
        (None, Author::Thingy) if is_openui(word) && closed(block) => "openui".to_owned(),
        (None, Author::Thingy) if is_openui(word) => "openui-streaming".to_owned(),
        (None, _) => word.to_owned(),
    }
}

/// Whether a fence's word is one of the names `fence_language` gives a block
/// the page draws, which are not languages.
fn is_drawing_state(word: &str) -> bool {
    word.rsplit_once('-').is_some_and(|(language, state)| {
        matches!(
            state.to_ascii_lowercase().as_str(),
            "pending" | "streaming" | "source"
        ) && (visual_fence(language).is_some() || is_openui(language))
    })
}

/// Whether a fence's language names an inline visual block (`mermaid`, `svg`, or `3d`).
fn visual_fence(lang: &str) -> Option<&'static str> {
    match lang.to_ascii_lowercase().as_str() {
        "mermaid" => Some("mermaid"),
        "svg" => Some("svg"),
        "3d" | "scene3d" => Some("3d"),
        _ => None,
    }
}

/// Whether a fence's language is OpenUI Lang.
fn is_openui(lang: &str) -> bool {
    matches!(lang.to_ascii_lowercase().as_str(), "openui" | "openui-lang")
}

/// Replaces ```product blocks with row marks, collecting each row's cards.
/// A block that is not a product stays a code block, unless it is still
/// streaming in, when it shows as a card waiting for its contents.
fn product_rows<'a>(
    source: &str,
    parsed: impl Iterator<Item = (Event<'a>, Range<usize>)>,
    rows: &mut Vec<Vec<String>>,
    mark: &Mark,
) -> Vec<Event<'a>> {
    let mut out = Vec::new();
    // Set while the last event out is a row mark, so the next card joins it.
    let mut open_row = false;
    let mut block: Option<(Vec<Event<'a>>, Range<usize>)> = None;

    for (event, range) in parsed {
        let Some((events, _)) = block.as_mut() else {
            match &event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                    if lang.as_ref() == "product" =>
                {
                    block = Some((vec![event], range));
                }
                _ => {
                    out.push(event);
                    open_row = false;
                }
            }
            continue;
        };
        let end = matches!(event, Event::End(TagEnd::CodeBlock));
        events.push(event);

        if !end {
            continue;
        }

        let Some((events, range)) = block.take() else {
            continue;
        };
        let json: String = events
            .iter()
            .filter_map(|e| match e {
                Event::Text(text) => Some(text.as_ref()),
                _ => None,
            })
            .collect();
        let card = match Product::parse(&json) {
            Some(product) => product.card(),
            None if !closed(&source[range]) => products::pending_card().to_owned(),
            None => {
                out.extend(events);
                open_row = false;
                continue;
            }
        };

        if !open_row {
            out.push(Event::Text(CowStr::from(mark.row(rows.len()))));
            rows.push(Vec::new());
            open_row = true;
        }

        if let Some(row) = rows.last_mut() {
            row.push(card);
        }
    }

    out
}

/// Turns bare `http(s)://` addresses in text into links, as GitHub does,
/// and inline code or a plain code block that is one address into a link
/// around that code. Other text inside links, code blocks and HTML stays as
/// it is.
fn autolink<'a>(events: impl Iterator<Item = Event<'a>>) -> Vec<Event<'a>> {
    let mut out = Vec::new();
    let mut in_link = 0usize;
    let mut in_code = false;
    // In a code block with no language, or a plain text one.
    let mut in_plain_code = false;

    for event in events {
        match &event {
            Event::Start(Tag::Link { .. }) => in_link += 1,
            Event::End(TagEnd::Link) => in_link = in_link.saturating_sub(1),
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code = true;
                in_plain_code = match kind {
                    CodeBlockKind::Indented => true,
                    CodeBlockKind::Fenced(lang) => plain_lang(lang),
                };
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code = false;
                in_plain_code = false;
            }
            Event::Text(text)
                if in_plain_code && find_url(text.trim()) == Some(0..text.trim().len()) =>
            {
                out.push(Event::Start(Tag::Link {
                    link_type: LinkType::Autolink,
                    dest_url: text.trim().to_owned().into(),
                    title: CowStr::Borrowed(""),
                    id: CowStr::Borrowed(""),
                }));
                out.push(event);
                out.push(Event::End(TagEnd::Link));
                continue;
            }
            Event::Code(code) if in_link == 0 && find_url(code) == Some(0..code.len()) => {
                out.push(Event::Start(Tag::Link {
                    link_type: LinkType::Autolink,
                    dest_url: code.clone(),
                    title: CowStr::Borrowed(""),
                    id: CowStr::Borrowed(""),
                }));
                out.push(event);
                out.push(Event::End(TagEnd::Link));
                continue;
            }
            Event::Text(text) if in_link == 0 && !in_code => {
                let mut rest = text.as_ref();

                if find_url(rest).is_none() {
                    out.push(event);
                    continue;
                }

                while let Some(found) = find_url(rest) {
                    let url = &rest[found.clone()];
                    if found.start > 0 {
                        out.push(Event::Text(rest[..found.start].to_owned().into()));
                    }
                    out.push(Event::Start(Tag::Link {
                        link_type: LinkType::Autolink,
                        dest_url: url.to_owned().into(),
                        title: CowStr::Borrowed(""),
                        id: CowStr::Borrowed(""),
                    }));
                    out.push(Event::Text(url.to_owned().into()));
                    out.push(Event::End(TagEnd::Link));
                    rest = &rest[found.end..];
                }

                if !rest.is_empty() {
                    out.push(Event::Text(rest.to_owned().into()));
                }
                continue;
            }
            _ => {}
        }

        out.push(event);
    }

    out
}

/// Puts back the brackets of an IPv6 host in links. The renderer escapes them
/// (`http://%5B::1%5D/`), and the cleaner drops an `href` whose host no longer
/// parses.
fn restore_ip_hosts(html: String) -> String {
    if !html.contains("://%5B") {
        return html;
    }

    let mut out = String::with_capacity(html.len());
    let mut rest = html.as_str();

    while let Some(at) = ["href=\"http://%5B", "href=\"https://%5B"]
        .iter()
        .filter_map(|open| rest.find(open).map(|at| at + open.len()))
        .min()
    {
        let (before, after) = rest.split_at(at);
        out.push_str(&before[..before.len() - "%5B".len()]);
        out.push('[');
        rest = after;
        // Only the closing bracket of this link's host.
        let end = rest.find('"').unwrap_or(rest.len());

        if let Some(close) = rest[..end].find("%5D") {
            out.push_str(&rest[..close]);
            out.push(']');
            rest = &rest[close + "%5D".len()..];
        }
    }

    out.push_str(rest);
    out
}

/// Where the first bare web address in `text` is. Trailing punctuation
/// stays out, and so does a closing bracket the address did not open.
fn find_url(text: &str) -> Option<Range<usize>> {
    let start = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| text.find(scheme))
        .min()?;
    let len = text[start..]
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
        .unwrap_or(text.len() - start);
    let mut url = &text[start..start + len];

    loop {
        let trimmed = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_']);
        let trimmed = match trimmed.strip_suffix(')') {
            Some(inner) if inner.matches('(').count() < trimmed.matches(')').count() => inner,
            _ => trimmed,
        };

        if trimmed == url {
            break;
        }
        url = trimmed;
    }

    let scheme_only = url.ends_with("://");

    if scheme_only {
        let next = start + url.len();
        return find_url(&text[next..]).map(|r| r.start + next..r.end + next);
    }

    Some(start..start + url.len())
}

/// Whether a code block's language is none, or plain text.
fn plain_lang(lang: &str) -> bool {
    matches!(lang, "" | "text" | "txt" | "plain" | "url")
}

/// Whether a fenced block's source ends with its closing fence.
fn closed(block: &str) -> bool {
    let mut lines = block.trim_end().lines();
    let Some(open) = lines.next().and_then(Fence::open) else {
        return false;
    };
    lines.last().is_some_and(|last| open.closed_by(last))
}

/// An inline link or image at the end of `markdown` whose target is still
/// being written.
enum PendingLink {
    /// `[label](...`, with `(` at `dest_open`.
    Link { dest_open: usize },
    /// `![alt](...`, with `!` at `start`.
    Image { start: usize },
}

#[derive(Clone, Copy)]
struct BracketOpener {
    start: usize,
    is_image: bool,
    active: bool,
}

enum LinkDest {
    Closed(usize),
    Pending,
    Invalid,
}

/// Hides the target of a trailing unclosed inline link or image while a reply
/// streams: a link shows its label without an `href` until `)` arrives, and an
/// incomplete image waits so its half-written URL does not show or fetch.
fn close_pending_link<'a>(markdown: &'a str, mark: &Mark) -> Cow<'a, str> {
    if !markdown.contains("](") {
        return Cow::Borrowed(markdown);
    }

    let Some((block_start, tail)) = tail_outside_fences(markdown) else {
        return Cow::Borrowed(markdown);
    };

    if !tail.contains("](") {
        return Cow::Borrowed(markdown);
    }

    match find_pending_link(tail) {
        Some(PendingLink::Link { dest_open }) => {
            let prefix = &markdown[..block_start + dest_open];
            let pending = mark.pending_url();
            let mut out = String::with_capacity(prefix.len() + pending.len() + 2);
            out.push_str(prefix);
            out.push('(');
            out.push_str(&pending);
            out.push(')');
            Cow::Owned(out)
        }
        Some(PendingLink::Image { start }) => Cow::Borrowed(&markdown[..block_start + start]),
        None => Cow::Borrowed(markdown),
    }
}

/// The last non-blank block of `markdown` when it is not inside an open fence,
/// with its byte offset in `markdown`.
fn tail_outside_fences(markdown: &str) -> Option<(usize, &str)> {
    let mut fenced: Option<Fence> = None;
    let mut block_start = 0;
    let mut offset = 0;

    for line in markdown.split_inclusive('\n') {
        let next = offset + line.len();

        if let Some(fence) = &fenced {
            if fence.closed_by(line) {
                fenced = None;
                block_start = next;
            }

            offset = next;
            continue;
        }

        if let Some(fence) = Fence::open(line) {
            fenced = Some(fence);
            offset = next;
            continue;
        }

        if line.trim_start_matches([' ', '\t', '>']).trim().is_empty() {
            block_start = next;
        }

        offset = next;
    }

    if fenced.is_some() {
        return None;
    }

    Some((block_start, &markdown[block_start..]))
}

/// Finds an unclosed `[label](...` or `![alt](...` reaching the end of `tail`.
fn find_pending_link(tail: &str) -> Option<PendingLink> {
    let bytes = tail.as_bytes();
    let table = has_table_delimiter(tail);
    let mut openers: Vec<BracketOpener> = Vec::new();
    let mut bare_invalid_before = 0usize;
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' if bytes.get(i + 1) == Some(&b'[') => {
                let end = tail[i + 2..].find("\\]")?;
                i += 2 + end + 2;
            }
            b'\\' if bytes.get(i + 1) == Some(&b'(') => {
                let end = tail[i + 2..].find("\\)")?;
                i += 2 + end + 2;
            }
            b'\\' => {
                i += if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) {
                    2
                } else {
                    1
                };
            }
            b'`' => {
                let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                let end = find_closing_ticks(bytes, i + ticks, ticks)?;
                i = end;
            }
            b'<' if tail[i..].starts_with("<!--") => {
                let end = tail[i + 4..].find("-->")?;
                i += 4 + end + 3;
            }
            b'$' if bytes.get(i + 1) == Some(&b'$') => {
                let end = tail[i + 2..].find("$$")?;
                i += 2 + end + 2;
            }
            b'|' if table => {
                openers.clear();
                i += 1;
            }
            b'!' if bytes.get(i + 1) == Some(&b'[') => {
                openers.push(BracketOpener {
                    start: i,
                    is_image: true,
                    active: true,
                });
                i += 2;
            }
            b'[' => {
                openers.push(BracketOpener {
                    start: i,
                    is_image: false,
                    active: true,
                });
                i += 1;
            }
            b']' => {
                let Some(opener) = openers.pop() else {
                    i += 1;
                    continue;
                };

                if bytes.get(i + 1) != Some(&b'(') {
                    i += 1;
                    continue;
                }

                let dest_start = i + 2;

                match parse_inline_dest(&bytes[dest_start..], dest_start, &mut bare_invalid_before)
                {
                    LinkDest::Closed(rel_end) if opener.active => {
                        if !opener.is_image {
                            for earlier in &mut openers {
                                if !earlier.is_image {
                                    earlier.active = false;
                                }
                            }
                        }

                        i = dest_start + rel_end;
                    }
                    LinkDest::Pending if opener.active => {
                        return Some(if opener.is_image {
                            PendingLink::Image {
                                start: opener.start,
                            }
                        } else {
                            PendingLink::Link { dest_open: i + 1 }
                        });
                    }
                    LinkDest::Pending => return None,
                    LinkDest::Closed(_) | LinkDest::Invalid => i += 1,
                }
            }
            _ => i += 1,
        }
    }

    None
}

/// The byte offset past the next run of exactly `ticks` backticks, or `None`
/// when the inline code span is still open.
fn find_closing_ticks(bytes: &[u8], mut i: usize, ticks: usize) -> Option<usize> {
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }

        let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();

        if run == ticks {
            return Some(i + run);
        }

        i += run;
    }

    None
}

/// Whether `block` has a GFM table delimiter line, so `|` splits cells.
fn has_table_delimiter(block: &str) -> bool {
    block.lines().skip(1).any(|line| {
        let trimmed = line.trim_start_matches([' ', '\t', '>']).trim();
        trimmed.contains('|')
            && trimmed.contains('-')
            && trimmed
                .bytes()
                .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
    })
}

/// Parses what follows `](` in CommonMark: optional space, a `<...>` or
/// balanced-paren destination, optional title in quotes or parens, and `)`.
fn parse_inline_dest(bytes: &[u8], offset: usize, bare_invalid_before: &mut usize) -> LinkDest {
    let Some(mut i) = skip_spnl(bytes, 0) else {
        return LinkDest::Invalid;
    };

    if i == bytes.len() {
        return LinkDest::Pending;
    }

    if bytes[i] == b')' {
        return LinkDest::Closed(i + 1);
    }

    if bytes[i] == b'<' {
        i += 1;

        while i < bytes.len() {
            match bytes[i] {
                b'\\' => {
                    if i + 1 == bytes.len() {
                        return LinkDest::Pending;
                    }

                    i += if bytes[i + 1].is_ascii_punctuation() {
                        2
                    } else {
                        1
                    };
                }
                b'>' => {
                    i += 1;
                    return parse_after_dest(bytes, i);
                }
                b'<' | b'\n' | b'\r' => return LinkDest::Invalid,
                _ => i += 1,
            }
        }

        return LinkDest::Pending;
    }

    if offset + i < *bare_invalid_before {
        return LinkDest::Invalid;
    }

    let mut depth = 0usize;

    while i < bytes.len() {
        let b = bytes[i];

        if b == b'\\' {
            if i + 1 == bytes.len() {
                return LinkDest::Pending;
            }

            if bytes[i + 1].is_ascii_punctuation() {
                i += 2;
                continue;
            }
        }

        if b == b'(' {
            if depth >= 32 {
                return LinkDest::Invalid;
            }

            depth += 1;
            i += 1;
        } else if b == b')' {
            if depth == 0 {
                return LinkDest::Closed(i + 1);
            }

            depth -= 1;
            i += 1;
        } else if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
            if depth > 0 {
                return LinkDest::Invalid;
            }

            let result = parse_after_dest(bytes, i);

            if matches!(result, LinkDest::Invalid) {
                *bare_invalid_before = (*bare_invalid_before).max(offset + i);
            }

            return result;
        } else if b < 0x20 || b == 0x7f {
            return LinkDest::Invalid;
        } else {
            i += 1;
        }
    }

    LinkDest::Pending
}

/// Parses optional whitespace and an optional title after a link destination.
fn parse_after_dest(bytes: &[u8], i: usize) -> LinkDest {
    if i == bytes.len() {
        return LinkDest::Pending;
    }

    if bytes[i] == b')' {
        return LinkDest::Closed(i + 1);
    }

    if !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
        return LinkDest::Invalid;
    }

    let Some(mut i) = skip_spnl(bytes, i) else {
        return LinkDest::Invalid;
    };

    if i == bytes.len() {
        return LinkDest::Pending;
    }

    if bytes[i] == b')' {
        return LinkDest::Closed(i + 1);
    }

    let close = match bytes[i] {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return LinkDest::Invalid,
    };
    i += 1;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                if i + 1 == bytes.len() {
                    return LinkDest::Pending;
                }

                i += if bytes[i + 1].is_ascii_punctuation() {
                    2
                } else {
                    1
                };
            }
            b'(' if close == b')' => return LinkDest::Invalid,
            b if b == close => {
                let Some(after) = skip_spnl(bytes, i + 1) else {
                    return LinkDest::Invalid;
                };

                if after == bytes.len() {
                    return LinkDest::Pending;
                }

                return if bytes[after] == b')' {
                    LinkDest::Closed(after + 1)
                } else {
                    LinkDest::Invalid
                };
            }
            b'\n' | b'\r' => {
                let Some(next_line) = skip_one_newline(bytes, i) else {
                    return LinkDest::Invalid;
                };
                i = next_line;
            }
            _ => i += 1,
        }
    }

    LinkDest::Pending
}

/// Skips spaces, tabs, and at most one line ending; `None` on a blank line.
fn skip_spnl(bytes: &[u8], mut i: usize) -> Option<usize> {
    while matches!(bytes.get(i), Some(b' ' | b'\t')) {
        i += 1;
    }

    if matches!(bytes.get(i), Some(b'\n' | b'\r')) {
        i = skip_one_newline(bytes, i)?;
    }

    Some(i)
}

/// Skips one line ending and any indent/blockquote prefix on the next line;
/// `None` when that next line is blank.
fn skip_one_newline(bytes: &[u8], mut i: usize) -> Option<usize> {
    if bytes.get(i) == Some(&b'\r') {
        i += 1;
    }

    if bytes.get(i) == Some(&b'\n') {
        i += 1;
    }

    while matches!(bytes.get(i), Some(b' ' | b'\t' | b'>')) {
        i += 1;
    }

    if matches!(bytes.get(i), Some(b'\n' | b'\r')) {
        return None;
    }

    Some(i)
}

fn safe_style(style: &str) -> bool {
    style
        .split(';')
        .filter(|declaration| !declaration.trim().is_empty())
        .all(|declaration| {
            let Some((property, value)) = declaration.split_once(':') else {
                return false;
            };
            STYLE_PROPERTIES.contains(&property.trim())
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " #.%()-".contains(c))
                && !value.contains("url")
        })
}

/// The formula as MathML, or None when it does not parse.
fn mathml(latex: &str, display_mode: DisplayMode) -> Option<String> {
    let storage = Storage::new();
    let events = pulldown_latex::Parser::new(latex, &storage)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let config = RenderConfig {
        display_mode,
        ..RenderConfig::default()
    };
    let mut out = String::new();
    push_mathml(
        &mut out,
        events.into_iter().map(Ok::<_, ParserError>),
        config,
    )
    .ok()?;
    // pulldown-latex writes `\ ` and `~` as an escaped `&nbsp;`, which would
    // show as text.
    Some(out.replace("&amp;nbsp;", "\u{a0}"))
}

#[cfg(test)]
#[path = "../tests/chat_markdown.rs"]
mod tests;
