//! Replies arrive as Markdown; the bar shows them as HTML cleaned of
//! anything that could run. Math in `$x$`, `$$x$$`, `\(x\)` or `\[x\]`
//! becomes MathML, which WebKit draws natively. ```product blocks become
//! product cards.

use std::{cell::LazyCell, ops::Range};

use pulldown_cmark::{
    CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd, TextMergeStream, html,
};
use pulldown_latex::{ParserError, RenderConfig, Storage, config::DisplayMode, push_mathml};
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
    let source = dollar_delimiters(markdown);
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

/// Cleans one formula before it joins the message. pulldown-latex copies some
/// LaTeX through unescaped, so only MathML may come out of it.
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

/// The line that opens a fenced code block.
struct Fence<'a> {
    /// The fence's character, a backtick or a tilde.
    mark: u8,
    /// How many of it, at least three.
    len: usize,
    /// What follows the fence on its line.
    info: &'a str,
}

impl<'a> Fence<'a> {
    /// The fence `line` opens with, past any indent or blockquote markers.
    fn open(line: &'a str) -> Option<Self> {
        let line = line.trim_start_matches([' ', '\t', '>']);
        let mark = *line.as_bytes().first()?;

        if mark != b'`' && mark != b'~' {
            return None;
        }

        let len = line.bytes().take_while(|&b| b == mark).count();
        let info = &line[len..];
        // A backtick fence's info string may not hold a backtick.
        if len < 3 || (mark == b'`' && info.contains('`')) {
            return None;
        }

        Some(Self { mark, len, info })
    }

    /// Whether `line` closes this fence: as many of the same character or
    /// more, and nothing after them.
    fn closed_by(&self, line: &str) -> bool {
        Fence::open(line).is_some_and(|close| {
            close.mark == self.mark && close.len >= self.len && close.info.trim().is_empty()
        })
    }
}

/// Where the code span closed by a run of exactly `ticks` backticks ends in
/// `text`, or `None` when no such run follows.
fn code_span_end(text: &str, ticks: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }

        let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
        i += run;

        if run == ticks {
            return Some(i);
        }
    }

    None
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

/// Rewrites `\(x\)` as `$x$` and `\[x\]` as `$$x$$`, which is all the
/// Markdown parser knows, and escapes dollars that are prices, leaving code
/// spans and fenced blocks alone.
fn dollar_delimiters(markdown: &str) -> String {
    if !markdown.contains(['$', '\\']) {
        return markdown.to_owned();
    }

    let mut out = String::with_capacity(markdown.len());
    let mut fenced: Option<Fence> = None;
    // Display math may span lines, so the open delimiter carries over.
    let mut open: Option<&str> = None;

    for line in markdown.split_inclusive('\n') {
        if let Some(fence) = &fenced {
            if fence.closed_by(line) {
                fenced = None;
            }

            out.push_str(line);
            continue;
        }

        if open.is_none()
            && let Some(fence) = Fence::open(line)
        {
            fenced = Some(fence);
            out.push_str(line);
            continue;
        }

        let mut rest = line;

        while !rest.is_empty() {
            let next = match open {
                Some(close) => rest.find(close).map(|i| (i, close)),
                None => ["`", "\\(", "\\["]
                    .iter()
                    .filter_map(|token| rest.find(token).map(|i| (i, *token)))
                    .min_by_key(|(i, _)| *i),
            };
            let Some((i, token)) = next else {
                push_text(&mut out, rest, open.is_some());
                break;
            };
            push_text(&mut out, &rest[..i], open.is_some());
            rest = &rest[i + token.len()..];

            match token {
                "`" => {
                    // A span opened by N backticks closes at the next run of
                    // exactly N; without one the backticks are plain text.
                    let ticks = 1 + rest.bytes().take_while(|&b| b == b'`').count();
                    let end = code_span_end(&rest[ticks - 1..], ticks)
                        .map_or(ticks - 1, |end| end + ticks - 1);
                    out.push('`');
                    out.push_str(&rest[..end]);
                    rest = &rest[end..];
                }
                "\\(" => {
                    out.push('$');
                    open = Some("\\)");
                }
                "\\[" => {
                    out.push_str("$$");
                    open = Some("\\]");
                }
                "\\)" => {
                    out.push('$');
                    open = None;
                }
                _ => {
                    out.push_str("$$");
                    open = None;
                }
            }
        }
    }

    out
}

fn push_text(out: &mut String, text: &str, math: bool) {
    if math {
        out.push_str(text);
    } else {
        escape_prices(out, text);
    }
}

/// Pairs single dollars the way Pandoc does and escapes the ones left over,
/// so "$4,957 of which $85" stays text. An opening `$` has no space after
/// it; a closing one has no space before it and no digit after it.
fn escape_prices(out: &mut String, text: &str) {
    let bytes = text.as_bytes();
    let at = |i: usize| bytes.get(i).copied();
    // Lone dollars only: `\$` is already text and `$$` is display math.
    let mut dollars = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'$' if at(i + 1) == Some(b'$') => i += 1,
            b'$' => dollars.push(i),
            _ => {}
        }
        i += 1;
    }

    let opens = |i: usize| at(i + 1).is_some_and(|c| !c.is_ascii_whitespace());
    let closes = |i: usize| {
        i > 0
            && !bytes[i - 1].is_ascii_whitespace()
            && !at(i + 1).is_some_and(|c| c.is_ascii_digit())
    };
    let mut prices = Vec::new();
    let mut k = 0;

    while k < dollars.len() {
        let open = dollars[k];

        match dollars[k + 1..].iter().position(|&d| closes(d)) {
            Some(n) if opens(open) => k += n + 2,
            _ => {
                prices.push(open);
                k += 1;
            }
        }
    }

    let mut last = 0;

    for p in prices {
        out.push_str(&text[last..p]);
        out.push('\\');
        last = p;
    }

    out.push_str(&text[last..]);
}

#[cfg(test)]
#[path = "../tests/chat_markdown.rs"]
mod tests;
