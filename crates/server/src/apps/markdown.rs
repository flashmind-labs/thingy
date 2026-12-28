//! Turns HTML in app tool results, such as email bodies, into Markdown before the model reads them.

use crate::{agent::paging, apps::email::restore_gmail_text};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use regex::{Captures, Regex};
use serde_json::Value;
use std::sync::{Arc, LazyLock};

/// Line width for the Markdown, wide enough that sentences stay on one line.
const WIDTH: usize = 200;

/// Tags that mark a string as HTML rather than text that happens to hold a `<`.
const HTML_TAGS: &[&str] = &[
    "<html", "<body", "<div", "<table", "<td", "<p>", "<p ", "<br", "<span", "<a href=", "<ul>",
    "<ul ", "<ol>", "<ol ", "<li>", "<li ", "<h1", "<h2", "<h3",
];

/// The number html2text puts after a link's words, with the bracket that closes them.
static LINK_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\]\[(\d+)\]").expect("a valid pattern"));

/// Wraps each tool so the HTML in its successful results becomes Markdown.
pub(crate) fn wrap(tools: Vec<Arc<dyn Tool>>) -> Vec<Arc<dyn Tool>> {
    tools
        .into_iter()
        .map(|tool| Arc::new(Markdown(tool)) as Arc<dyn Tool>)
        .collect()
}

struct Markdown(Arc<dyn Tool>);

#[async_trait]
impl Tool for Markdown {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn description(&self) -> &str {
        self.0.description()
    }

    fn parameters(&self) -> Value {
        self.0.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let mut result = self.0.execute(ctx).await?;
        paging::rewrite_text(&mut result, |output| convert_output(&output));
        Ok(result)
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.0.timeout_secs()
    }

    fn max_output_bytes(&self) -> usize {
        self.0.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.0.max_output_lines()
    }

    fn humanize(&self, args: &Value) -> String {
        self.0.humanize(args)
    }

    fn concurrent(&self) -> bool {
        self.0.concurrent()
    }
}

/// The output with Gmail's own text and its HTML as Markdown, or `None` when nothing changed.
fn convert_output(output: &str) -> Option<String> {
    match serde_json::from_str::<Value>(output) {
        Ok(mut value) => {
            let restored = restore_gmail_text(&mut value);
            let converted = convert_value(&mut value);
            (restored || converted).then(|| value.to_string())
        }
        Err(_) => is_html(output).then(|| to_markdown(output)),
    }
}

/// Converts every HTML string under `value` and says whether there was one.
fn convert_value(value: &mut Value) -> bool {
    match value {
        Value::String(text) if is_html(text) => {
            *text = to_markdown(text);
            true
        }
        // Counted rather than `any`, which would stop at the first one.
        Value::Array(items) => {
            items
                .iter_mut()
                .map(convert_value)
                .filter(|&converted| converted)
                .count()
                > 0
        }
        Value::Object(fields) => {
            let converted = fields
                .values_mut()
                .map(convert_value)
                .filter(|&converted| converted)
                .count()
                > 0;
            if converted
                && let Some(kind) = fields.get_mut("contentType")
                && kind
                    .as_str()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("html"))
            {
                *kind = Value::from("markdown");
            }

            converted
        }
        _ => false,
    }
}

pub(super) fn is_html(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    HTML_TAGS.iter().any(|tag| lower.contains(tag))
}

/// Raw mode: layout tables become plain blocks, blank runs collapse to one line.
fn to_markdown(html: &str) -> String {
    let Ok(markdown) = html2text::config::plain()
        .raw_mode(true)
        // A link cut across lines no longer opens.
        .no_link_wrapping()
        .string_from_read(html.as_bytes(), WIDTH)
    else {
        return html.to_owned();
    };
    let mut out = String::with_capacity(markdown.len());
    let mut blank = false;

    for line in markdown.lines().map(str::trim_end) {
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }

        if blank {
            out.push('\n');
            blank = false;
        }
        out.push_str(line);
        out.push('\n');
    }

    out.truncate(out.trim_end().len());
    inline_links(&out)
}

/// `markdown` with each `[words][1]` as `[words](address)`, from the numbered addresses
/// html2text lists at the end: a long result cut short would lose that list.
fn inline_links(markdown: &str) -> String {
    let (body, addresses) = split_addresses(markdown);

    if addresses.is_empty() {
        return markdown.to_owned();
    }

    let mut placed = vec![false; addresses.len()];
    let mut out = LINK_NUMBER
        .replace_all(body, |found: &Captures<'_>| {
            let index = found[1]
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1));

            match index.and_then(|index| Some((index, addresses.get(index)?))) {
                Some((index, address)) => {
                    placed[index] = true;
                    // Spaces and brackets would end the address early.
                    if address.contains([' ', '(', ')']) {
                        format!("](<{address}>)")
                    } else {
                        format!("]({address})")
                    }
                }
                None => found[0].to_owned(),
            }
        })
        .into_owned();

    // An address whose number is not in the text stays listed.
    for (index, address) in addresses.iter().enumerate() {
        if !placed[index] {
            out.push_str(&format!("\n[{}]: {address}", index + 1));
        }
    }

    out
}

/// The text of `markdown` and the addresses its last lines list, `[1]: ` first.
fn split_addresses(markdown: &str) -> (&str, Vec<&str>) {
    let mut addresses = Vec::new();
    let mut body = markdown;
    let mut expected = None;

    while expected != Some(0) {
        let (rest, line) = body.rsplit_once('\n').unwrap_or(("", body));
        let listed = line
            .strip_prefix('[')
            .and_then(|line| line.split_once("]: "))
            .and_then(|(number, address)| Some((number.parse::<usize>().ok()?, address)));

        match listed {
            Some((number, address)) if number > 0 && expected.is_none_or(|n| n == number) => {
                addresses.push(address);
                expected = Some(number - 1);
                body = rest;
            }
            // Not a whole list, so these lines are text.
            _ => return (markdown, Vec::new()),
        }
    }

    addresses.reverse();
    (body.trim_end(), addresses)
}
