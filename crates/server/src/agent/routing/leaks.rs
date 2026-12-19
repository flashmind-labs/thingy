//! Tool calls a provider leaked into the reply's text as raw markup, such
//! as DeepSeek's `<｜DSML｜invoke name="...">`: spotting them mid-stream and
//! reading them back into real calls when that can be done without guessing.

use flashmind::types::ToolDefinition;
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

/// How a leak starts in raw text. Seen with fullwidth bars (`｜`, U+FF5C)
/// and with ASCII ones, and with `▁` or `_` between words.
const MARKERS: &[&str] = &[
    "<｜DSML｜",
    "<|DSML|",
    "<｜tool▁call",
    "<|tool▁call",
    "<｜tool_call",
    "<|tool_call",
    "<tool_call>",
];

/// What a piece of text holds once pushed through [`Holdback`].
#[derive(Debug, PartialEq, Eq)]
pub enum Pushed {
    /// Text that is safe to show.
    Text(String),
    /// A leak started: `before` is safe to show, `markup` is not.
    Leak { before: String, markup: String },
}

/// Holds back the end of the streamed text while it may be the start of a
/// marker, so no part of the markup reaches the user.
#[derive(Debug, Default)]
pub struct Holdback {
    pending: String,
}

impl Holdback {
    /// Adds a text delta: what can be shown now, or the leak it starts.
    pub fn push(&mut self, delta: &str) -> Pushed {
        self.pending.push_str(delta);

        if let Some(at) = MARKERS
            .iter()
            .filter_map(|marker| self.pending.find(marker))
            .min()
        {
            let markup = self.pending.split_off(at);
            return Pushed::Leak {
                before: std::mem::take(&mut self.pending),
                markup,
            };
        }

        let keep = self.pending.rfind('<').filter(|&at| {
            let tail = &self.pending[at..];
            MARKERS.iter().any(|marker| marker.starts_with(tail))
        });
        let shown = match keep {
            Some(at) => {
                let tail = self.pending.split_off(at);
                std::mem::replace(&mut self.pending, tail)
            }
            None => std::mem::take(&mut self.pending),
        };
        Pushed::Text(shown)
    }

    /// The held text once the reply ends: it was no marker after all.
    pub fn finish(&mut self) -> String {
        std::mem::take(&mut self.pending)
    }
}

/// A tool call read from leaked markup.
#[derive(Debug, Clone, PartialEq)]
pub struct LeakedCall {
    pub name: String,
    pub arguments: Value,
}

/// The calls in `markup`, when every one names a tool in `tools`, has
/// arguments that are a JSON object holding the tool's required ones, and
/// nothing else is left over. `None` when any of that is in doubt.
pub fn parse(markup: &str, tools: &[ToolDefinition]) -> Option<Vec<LeakedCall>> {
    let text = normalize(markup);
    let calls = if text.contains("<|DSML|") {
        dsml(&text)?
    } else if text.contains("<|tool_call") {
        token_calls(&text)?
    } else if text.contains("<tool_call>") {
        tagged_json(&text)?
    } else {
        return None;
    };

    let known = !calls.is_empty() && calls.iter().all(|call| fits(call, tools));
    known.then_some(calls)
}

/// ASCII bars and underscores, and no space after a DSML bar, so one set of
/// patterns reads every spelling seen.
fn normalize(markup: &str) -> String {
    static DSML_SPACE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(</?\|DSML\|)\s+").expect("the pattern is valid"));
    let ascii = markup.replace('｜', "|").replace('▁', "_");
    DSML_SPACE.replace_all(&ascii, "$1").into_owned()
}

/// DeepSeek's DSML: `<|DSML|invoke name="tool">` holding
/// `<|DSML|parameter name="arg" string="true">value</|DSML|parameter>`.
fn dsml(text: &str) -> Option<Vec<LeakedCall>> {
    static INVOKE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<\|DSML\|invoke\s+name="([^"]+)"\s*>(.*?)</\|DSML\|invoke>"#)
            .expect("the pattern is valid")
    });
    static PARAMETER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)<\|DSML\|parameter\s+name="([^"]+)"(?:\s+string="(true|false)")?\s*>(.*?)</\|DSML\|parameter>"#,
        )
        .expect("the pattern is valid")
    });
    static WRAPPER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"</?\|DSML\|(?:function_calls|calls|tool_calls)>")
            .expect("the pattern is valid")
    });

    let mut calls = Vec::new();
    let mut rest = WRAPPER.replace_all(text, "").into_owned();

    for invoke in INVOKE.captures_iter(text) {
        let body = &invoke[2];
        let mut arguments = Map::new();

        for parameter in PARAMETER.captures_iter(body) {
            let raw = parameter[3].trim();
            let value = match parameter.get(2).map(|kind| kind.as_str()) {
                Some("true") => Value::String(raw.to_owned()),
                Some(_) => serde_json::from_str(raw).ok()?,
                None => serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned())),
            };

            if arguments.insert(parameter[1].to_owned(), value).is_some() {
                return None;
            }
        }

        // Anything in the call besides its parameters, such as a value with
        // no parameter around it, leaves the call in doubt.
        if !PARAMETER.replace_all(body, "").trim().is_empty() {
            return None;
        }

        calls.push(LeakedCall {
            name: invoke[1].to_owned(),
            arguments: Value::Object(arguments),
        });
        rest = rest.replacen(&invoke[0], "", 1);
    }

    rest.trim().is_empty().then_some(calls)
}

/// DeepSeek's and Kimi's special tokens:
/// `<|tool_call_begin|>name<|tool_sep|>{json}<|tool_call_end|>`, with
/// `function<|tool_sep|>` before the name or the JSON fenced in older
/// DeepSeek models, and `functions.name:0<|tool_call_argument_begin|>` in Kimi.
fn token_calls(text: &str) -> Option<Vec<LeakedCall>> {
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)<\|tool_call_begin\|>\s*(?:function\s*<\|tool_sep\|>)?\s*(?:functions\.)?([\w.\-]+?)(?::\d+)?\s*(?:<\|tool_sep\|>|<\|tool_call_argument_begin\|>|\n)\s*(?:```(?:json)?\s*)?(\{.*?\})\s*(?:```)?\s*<\|tool_call_end\|>",
        )
        .expect("the pattern is valid")
    });
    static WRAPPER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"<\|tool_calls_(?:section_)?(?:begin|end)\|>").expect("the pattern is valid")
    });

    let mut rest = WRAPPER.replace_all(text, "").into_owned();
    let mut calls = Vec::new();

    for call in CALL.captures_iter(text) {
        calls.push(LeakedCall {
            name: call[1].to_owned(),
            arguments: serde_json::from_str(&call[2]).ok()?,
        });
        rest = rest.replacen(&call[0], "", 1);
    }

    rest.trim().is_empty().then_some(calls)
}

/// Hermes-style `<tool_call>{"name": ..., "arguments": {...}}</tool_call>`.
fn tagged_json(text: &str) -> Option<Vec<LeakedCall>> {
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<tool_call>\s*(\{.*?\})\s*</tool_call>").expect("the pattern is valid")
    });

    let mut rest = text.to_owned();
    let mut calls = Vec::new();

    for call in CALL.captures_iter(text) {
        let mut json: Map<String, Value> = serde_json::from_str(&call[1]).ok()?;
        let Some(Value::String(name)) = json.remove("name") else {
            return None;
        };
        let arguments = match json.remove("arguments") {
            Some(Value::String(text)) => serde_json::from_str(&text).ok()?,
            Some(arguments) => arguments,
            None => Value::Object(Map::new()),
        };
        calls.push(LeakedCall { name, arguments });
        rest = rest.replacen(&call[0], "", 1);
    }

    rest.trim().is_empty().then_some(calls)
}

/// Whether `call` names one of `tools` and has every argument it requires.
fn fits(call: &LeakedCall, tools: &[ToolDefinition]) -> bool {
    let Some(tool) = tools.iter().find(|tool| tool.name == call.name) else {
        return false;
    };
    let Value::Object(arguments) = &call.arguments else {
        return false;
    };

    tool.parameters
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .all(|required| arguments.contains_key(required))
}
