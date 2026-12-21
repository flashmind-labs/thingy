//! `ask_user`: a question with a few answers the user clicks, while the turn
//! waits. The result keeps the card and its answer, so the chat redraws it
//! answered from history.

use super::connect::keep_alive;
use crate::{
    app::{
        App,
        choices::{Chosen, NoAnswer},
    },
    protocol::{ChoiceAsk, ChoiceOption},
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

pub(crate) const NAME: &str = "ask_user";

/// How long a card waits for the user: well within the turn's own limit.
const WAIT: Duration = Duration::from_secs(10 * 60);
const MIN_OPTIONS: usize = 2;
const MAX_OPTIONS: usize = 6;
const MAX_LABEL_CHARS: usize = 60;
const MAX_DESCRIPTION_CHARS: usize = 160;
const MAX_QUESTION_CHARS: usize = 500;

pub(crate) struct AskUserTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: String,
    pub(crate) run_id: String,
    pub(crate) session_id: String,
    /// Whether the app shows choice cards; without them the model asks in
    /// its reply and the user answers by typing.
    pub(crate) cards: bool,
}

#[derive(Deserialize)]
struct Args {
    question: String,
    options: Vec<OptionArg>,
    #[serde(default)]
    multi_select: bool,
}

#[derive(Deserialize)]
struct OptionArg {
    label: String,
    #[serde(default)]
    description: String,
}

/// The result: the card as it was asked and the answer, which the apps read
/// to draw it answered.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Answered {
    #[serde(rename = "type")]
    pub(crate) card: String,
    pub(crate) question: String,
    pub(crate) options: Vec<AnsweredOption>,
    pub(crate) multi_select: bool,
    /// The labels the user picked; empty when they typed an answer.
    pub(crate) picked: Vec<String>,
    /// The words the user typed instead, `None` when they picked.
    pub(crate) typed: Option<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct AnsweredOption {
    pub(crate) label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) description: String,
}

#[async_trait]
impl Tool for AskUserTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "Ask the user a question with 2 to 6 short answers they click, such as \"Which account?\" \
         with Work and Personal, and wait for the answer. They can always type their own answer \
         instead. Use it when a decision is genuinely theirs and a short set of options fits. \
         Never use it to ask permission for an action: calls that act already get approval \
         cards. Returns the labels they picked, or what they typed."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "question": {
                    "type": "string",
                    "description": "The question, short, such as \"Which account should I use?\"."
                },
                "options": {
                    "type": "array",
                    "minItems": MIN_OPTIONS,
                    "maxItems": MAX_OPTIONS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": {
                                "type": "string",
                                "description": "A few words on the button, such as \"Work\"."
                            },
                            "description": {
                                "type": "string",
                                "description": "Optional short line under the label."
                            }
                        },
                        "required": ["label"],
                        "additionalProperties": false
                    }
                },
                "multi_select": {
                    "type": "boolean",
                    "description": "True to let the user pick several. Defaults to false."
                }
            },
            "required": ["question", "options"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(WAIT.as_secs() + 30)
    }

    fn humanize(&self, args: &Value) -> String {
        step_line(args)
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let ask = match serde_json::from_value::<Args>(ctx.args.clone())
            .map_err(|e| format!("Bad arguments: {e}"))
            .and_then(ask)
        {
            Ok(ask) => ask,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        if !self.cards {
            return Ok(ToolResult::success(
                id,
                "This app cannot show choice cards. Ask the question in your reply, with the \
                 options as a short numbered list, and end your turn: the user answers by typing.",
            ));
        }

        let asked = keep_alive(
            &ctx,
            "Waiting for the user",
            self.app.ask_choice(
                &self.user,
                &self.run_id,
                &self.session_id,
                ask.clone(),
                WAIT,
                ctx.cancel_token(),
            ),
        )
        .await;

        Ok(match asked {
            Ok(chosen) => ToolResult::success(id, output(ask, chosen)),
            Err(NoAnswer::TimedOut) => ToolResult::failure(
                id,
                format!(
                    "The user did not answer in {} minutes. Do not ask again now: say what you \
                     need and stop.",
                    WAIT.as_secs() / 60
                ),
            ),
            Err(NoAnswer::Cancelled) => ToolResult::failure(id, "The user stopped the turn."),
            Err(NoAnswer::Gone) => ToolResult::failure(id, "The turn is no longer running."),
        })
    }
}

/// The step's line, which apps without choice cards show, so it names the
/// options.
fn step_line(args: &Value) -> String {
    let question = args
        .get("question")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let labels: Vec<&str> = args
        .get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|option| option.get("label").and_then(Value::as_str))
        .map(str::trim)
        .collect();

    match (question.is_empty(), labels.is_empty()) {
        (true, _) => "Asking you".to_owned(),
        (false, true) => format!("Asking: {question}"),
        (false, false) => format!("Asking: {question} ({})", labels.join(", ")),
    }
}

/// The card for `args`, checked: a question and 2 to 6 distinct labels.
fn ask(args: Args) -> Result<ChoiceAsk, String> {
    let question = args.question.trim().to_owned();

    if question.is_empty() || question.chars().count() > MAX_QUESTION_CHARS {
        return Err(format!(
            "Give a question of 1 to {MAX_QUESTION_CHARS} characters."
        ));
    }
    if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&args.options.len()) {
        return Err(format!("Give {MIN_OPTIONS} to {MAX_OPTIONS} options."));
    }

    let mut options: Vec<ChoiceOption> = Vec::with_capacity(args.options.len());
    for option in args.options {
        let label = option
            .label
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let description = option.description.trim().to_owned();

        if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
            return Err(format!(
                "Give each option a label of 1 to {MAX_LABEL_CHARS} characters."
            ));
        }
        if description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(format!(
                "Keep each description under {MAX_DESCRIPTION_CHARS} characters."
            ));
        }
        if options.iter().any(|o| o.label.eq_ignore_ascii_case(&label)) {
            return Err(format!("Two options read \"{label}\"."));
        }

        options.push(ChoiceOption { label, description });
    }

    Ok(ChoiceAsk {
        question,
        options,
        multi_select: args.multi_select,
    })
}

/// The result for `ask` answered `chosen`, as JSON.
pub(crate) fn output(ask: ChoiceAsk, chosen: Chosen) -> String {
    let (picked, typed) = match chosen {
        Chosen::Picked(labels) => (labels, None),
        Chosen::Typed(text) => (Vec::new(), Some(text)),
    };
    let answered = Answered {
        card: "choice".to_owned(),
        question: ask.question,
        options: ask
            .options
            .into_iter()
            .map(|option| AnsweredOption {
                label: option.label,
                description: option.description,
            })
            .collect(),
        multi_select: ask.multi_select,
        picked,
        typed,
    };

    serde_json::to_string(&answered).unwrap_or_default()
}

#[cfg(test)]
#[path = "../tests/tools_ask_user.rs"]
mod tests;
