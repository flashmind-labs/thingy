//! Replies arrive as Markdown; the bar shows them as HTML cleaned of
//! anything that could run. Math in `$x$`, `$$x$$`, `\(x\)` or `\[x\]`
//! becomes MathML, which WebKit draws natively. ```product blocks become
//! product cards.
//!
//! The GPUI app parses the Markdown itself. [`native_reply`] and
//! [`native_prompt`] rewrite it first, so its parser reads math, prices,
//! rows of product cards and linked addresses the way [`to_html`] does.

use std::ops::Range;

use pulldown_cmark::{
    CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd, TextMergeStream, html,
};
use pulldown_latex::{ParserError, RenderConfig, Storage, config::DisplayMode, push_mathml};

use crate::chat::products::{self, Product};

// Stands in for a row of product cards until the HTML is cleaned. A
// private-use character, removed from the reply first so it cannot fake one.
const ROW_MARK: char = '\u{E000}';

// MathML Core elements, and the attributes pulldown-latex writes on them.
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
    "class",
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
    let options = parse_options();
    let source = dollar_delimiters(&markdown.replace(ROW_MARK, ""));
    let mut rows = Vec::new();
    let parsed = Parser::new_ext(&source, options)
        .into_offset_iter()
        .map(|(event, range)| {
            let event = match event {
                // A pasted visual stays its source: the page draws every
                // `language-mermaid`, `language-svg` and `language-3d` block it finds.
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                    if author != Author::Thingy =>
                {
                    if let Some(kind) = visual_fence(&lang) {
                        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(
                            format!("{kind}-source").into(),
                        )))
                    } else {
                        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                    }
                }
                _ if author != Author::Thingy => event,
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                    if visual_fence(&lang).is_some() =>
                {
                    let kind = visual_fence(&lang).unwrap_or("mermaid");
                    let class = if closed(&source[range.clone()]) {
                        kind.to_owned()
                    } else {
                        format!("{kind}-pending")
                    };
                    Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(class.into())))
                }
                // An OpenUI block draws as it streams, so the page is told whether it is whole.
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) if is_openui(&lang) => {
                    let class = if closed(&source[range.clone()]) {
                        "openui"
                    } else {
                        "openui-streaming"
                    };
                    Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(class.into())))
                }
                other => other,
            };
            (event, range)
        });
    let events = match author {
        Author::Thingy => product_rows(&source, parsed, &mut rows),
        Author::User | Author::File => parsed.map(|(event, _)| event).collect(),
    };
    let events = autolink(TextMergeStream::new(events.into_iter()))
        .into_iter()
        .map(|event| {
            if author == Author::User && matches!(event, Event::SoftBreak) {
                return Event::HardBreak;
            }

            let (latex, display, delim) = match &event {
                Event::InlineMath(latex) => (latex, DisplayMode::Inline, "$"),
                Event::DisplayMath(latex) => (latex, DisplayMode::Block, "$$"),
                _ => return event,
            };

            match mathml(latex, display) {
                Some(mathml) => Event::InlineHtml(mathml.into()),
                // Show what the model wrote rather than nothing.
                None => Event::Code(format!("{delim}{latex}{delim}").into()),
            }
        });
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events);
    let out = restore_ip_hosts(out);
    // The renderer copies some LaTeX through unescaped (`\operatorname{<b>}`),
    // so its MathML goes through the cleaner like everything else.
    let mut clean = ammonia::Builder::default()
        .add_tags(MATH_TAGS)
        .add_generic_attributes(MATH_ATTRIBUTES)
        .attribute_filter(|_, attribute, value| match attribute {
            "style" if !safe_style(value) => None,
            _ => Some(value.into()),
        })
        .clean(&out)
        .to_string();
    // The cards are built from escaped fields, so they go in after cleaning.
    for (i, cards) in rows.iter().enumerate() {
        clean = clean.replacen(&row_mark(i), &products::row(cards), 1);
    }

    clean
}

/// Whether a fence's info string names an inline visual block (`mermaid`, `svg`, or `3d`).
fn visual_fence(lang: &str) -> Option<&'static str> {
    match lang.trim().to_ascii_lowercase().as_str() {
        "mermaid" => Some("mermaid"),
        "svg" => Some("svg"),
        "3d" | "scene3d" => Some("3d"),
        _ => None,
    }
}

/// Whether a fence's info string names OpenUI Lang.
pub fn is_openui(lang: &str) -> bool {
    matches!(
        lang.trim().to_ascii_lowercase().as_str(),
        "openui" | "openui-lang"
    )
}

fn row_mark(i: usize) -> String {
    format!("{ROW_MARK}{i}{ROW_MARK}")
}

/// Replaces ```product blocks with row marks, collecting each row's cards.
/// A block that is not a product stays a code block, unless it is still
/// streaming in, when it shows as a card waiting for its contents.
fn product_rows<'a>(
    source: &str,
    parsed: impl Iterator<Item = (Event<'a>, Range<usize>)>,
    rows: &mut Vec<Vec<String>>,
) -> Vec<Event<'a>> {
    let mut out = Vec::new();
    // Set while the last event out is a row mark, so the next card joins it.
    let mut open_row = false;
    let mut block: Option<(Vec<Event<'a>>, Range<usize>)> = None;

    for (event, range) in parsed {
        let Some((events, _)) = block.as_mut() else {
            match &event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                    if lang.trim() == "product" =>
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
            out.push(Event::Text(CowStr::from(row_mark(rows.len()))));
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

/// Whether a code block's info string names no language, or plain text.
fn plain_lang(lang: &str) -> bool {
    matches!(lang.trim(), "" | "text" | "txt" | "plain" | "url")
}

/// The address a code block links to: one in no language or plain text
/// that holds a single web address and nothing else.
pub fn code_block_link<'a>(lang: &str, code: &'a str) -> Option<&'a str> {
    let code = code.trim();
    (plain_lang(lang) && find_url(code) == Some(0..code.len())).then_some(code)
}

/// Whether a fenced block's source ends with its closing fence.
pub fn closed(block: &str) -> bool {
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

/// A reply's Markdown rewritten for a renderer that parses it itself, so it
/// reads the reply as [`to_html`] does: `\(x\)` and `\[x\]` as math, prices
/// as text, a formula alone on a line as display math, raw HTML left out, ```product blocks in
/// a row as one block of several products, and inline code that is one
/// address as a link around that code.
pub fn native_reply(markdown: &str) -> String {
    let source = display_math_lines(&dollar_delimiters(&drop_html(markdown)));
    link_code_addresses(&join_product_rows(&source))
}

/// What the user sent, rewritten as [`native_reply`] does but keeping its
/// line breaks, as [`prompt_html`] does. Its fences all stay code, so
/// product blocks stay apart.
pub fn native_prompt(markdown: &str) -> String {
    let source = display_math_lines(&dollar_delimiters(&drop_html(markdown)));
    hard_breaks(&link_code_addresses(&source))
}

/// Leaves out raw HTML, which the HTML cleaner would mostly drop: every tag
/// and comment, with what a `<script>` or `<style>` holds.
fn drop_html(markdown: &str) -> String {
    let markdown = markdown.replace(ROW_MARK, "");

    if !markdown.contains('<') {
        return markdown;
    }

    let mut drop: Vec<Range<usize>> = Vec::new();
    // Where an inline `<script>` or `<style>` opened, and its closing tag.
    let mut open: Option<(usize, &str)> = None;

    for (event, range) in Parser::new_ext(&markdown, parse_options()).into_offset_iter() {
        let tag = match &event {
            Event::Html(html) | Event::InlineHtml(html) => html.trim().to_ascii_lowercase(),
            _ => continue,
        };

        if let Some((start, close)) = open {
            if tag.starts_with(close) {
                drop.push(start..range.end);
                open = None;
            }
            continue;
        }

        let raw = ["script", "style"].into_iter().find(|name| {
            tag.starts_with(&format!("<{name}")) && !tag.contains(&format!("</{name}"))
        });

        match raw {
            Some("script") => open = Some((range.start, "</script")),
            Some(_) => open = Some((range.start, "</style")),
            None => drop.push(range),
        }
    }

    if let Some((start, _)) = open {
        drop.push(start..markdown.len());
    }

    let mut out = String::with_capacity(markdown.len());
    let mut last = 0;

    for range in drop {
        if range.start < last {
            continue;
        }
        out.push_str(&markdown[last..range.start]);
        last = range.end;
    }

    out.push_str(&markdown[last..]);
    out
}

fn parse_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH
}

/// Puts a formula that fills its line, `$$x$$`, on lines of its own between
/// its delimiters, where every Markdown parser reads it as display math.
fn display_math_lines(markdown: &str) -> String {
    if !markdown.contains("$$") {
        return markdown.to_owned();
    }

    let mut out = String::with_capacity(markdown.len() + 8);
    let mut fenced: Option<Fence> = None;

    for line in markdown.split_inclusive('\n') {
        if let Some(fence) = &fenced {
            if fence.closed_by(line) {
                fenced = None;
            }

            out.push_str(line);
            continue;
        }

        if let Some(fence) = Fence::open(line) {
            fenced = Some(fence);
            out.push_str(line);
            continue;
        }

        let body = line.trim();
        let formula = body
            .strip_prefix("$$")
            .and_then(|rest| rest.strip_suffix("$$"))
            .filter(|inner| !inner.trim().is_empty() && !inner.contains("$$"));
        let indent = &line[..line.len() - line.trim_start().len()];

        match formula {
            Some(inner) if !indent.contains('>') && indent.len() < 4 => {
                out.push_str(&format!("{indent}$$\n{indent}{inner}\n{indent}$$\n"));
            }
            _ => out.push_str(line),
        }
    }

    out
}

/// Joins ```product blocks with only blank lines between them into one
/// block holding each product's JSON in turn, as they share one row of
/// cards. Only blocks at the top level join, as [`to_html`] rows them.
fn join_product_rows(markdown: &str) -> String {
    if !markdown.contains("product") {
        return markdown.to_owned();
    }

    let lines: Vec<&str> = markdown.split_inclusive('\n').collect();
    // Each fenced block's opening and closing line, and its fence.
    let mut blocks: Vec<(usize, Option<usize>, Fence, bool)> = Vec::new();
    let mut open: Option<(usize, Fence)> = None;

    for (i, line) in lines.iter().enumerate() {
        match open.take() {
            Some((start, fence)) if fence.closed_by(line) => {
                let product = product_fence(lines[start], &fence);
                blocks.push((start, Some(i), fence, product));
            }
            Some(still) => open = Some(still),
            None => open = Fence::open(line).map(|fence| (i, fence)),
        }
    }

    if let Some((start, fence)) = open {
        let product = product_fence(lines[start], &fence);
        blocks.push((start, None, fence, product));
    }

    let mut skip = vec![false; lines.len()];

    for pair in blocks.windows(2) {
        let [(_, Some(close), first, true), (next, _, second, true)] = pair else {
            continue;
        };
        let apart = lines[close + 1..*next].iter().all(|l| l.trim().is_empty());

        // The second block's closing fence has to close the first's.
        if apart && first.mark == second.mark && second.len >= first.len {
            skip[*close..=*next].fill(true);
        }
    }

    lines
        .iter()
        .zip(skip)
        .filter(|(_, skip)| !skip)
        .map(|(line, _)| *line)
        .collect()
}

/// Whether `line`, which opens `fence`, opens a top-level product block.
fn product_fence(line: &str, fence: &Fence) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    fence.info.trim() == "product" && indent < 4 && !line.trim_start().starts_with('>')
}

/// Wraps inline code that is one web address, outside links, in a link to
/// that address, as [`autolink`] does.
fn link_code_addresses(markdown: &str) -> String {
    if !markdown.contains('`') || !markdown.contains("://") {
        return markdown.to_owned();
    }

    let mut in_link = 0usize;
    let mut found = Vec::new();

    for (event, range) in Parser::new_ext(markdown, parse_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. }) => in_link += 1,
            Event::End(TagEnd::Link) => in_link = in_link.saturating_sub(1),
            Event::Code(code) if in_link == 0 && find_url(&code) == Some(0..code.len()) => {
                found.push((range, code.into_string()));
            }
            _ => {}
        }
    }

    let mut out = String::with_capacity(markdown.len() + found.len() * 16);
    let mut last = 0;

    for (range, url) in found {
        out.push_str(&markdown[last..range.start]);
        out.push('[');
        out.push_str(&markdown[range.clone()]);
        out.push_str(&format!("](<{url}>)"));
        last = range.end;
    }

    out.push_str(&markdown[last..]);
    out
}

/// Turns every soft line break into a hard one, a backslash before it.
fn hard_breaks(markdown: &str) -> String {
    let breaks: Vec<usize> = Parser::new_ext(markdown, parse_options())
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::SoftBreak))
        .filter_map(|(_, range)| markdown[range.clone()].find('\n').map(|i| range.start + i))
        .collect();
    let mut out = String::with_capacity(markdown.len() + breaks.len());
    let mut last = 0;

    for at in breaks {
        out.push_str(markdown[last..at].trim_end_matches([' ', '\t']));
        out.push('\\');
        last = at;
    }

    out.push_str(&markdown[last..]);
    out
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
