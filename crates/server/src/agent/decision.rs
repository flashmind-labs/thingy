//! Server-only OpenRouter decision calls. The key and upstream error bodies never reach clients.
use anyhow::{Result, ensure};
use async_trait::async_trait;
use flashmind::{
    llm::{JevQuestion, JevRequest, JevResponse, OpenRouterProvider},
    types::{
        LlmError, LlmErrorKind,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{PoisonError, RwLock},
    time::{Duration, Instant},
};

/// Default OpenRouter decision model when neither config nor owner pick overrides it.
pub const DEFAULT_DECISION_MODEL: &str = "google/gemini-decision-2";

const MAX_STATE_BYTES: usize = 20_000;
const MAX_QUESTIONS: usize = 16;
const MAX_ID_BYTES: usize = 64;
const PROBE_TIMEOUT: Duration = Duration::from_secs(25);

/// What counts as a yes and as a no for a yes/no question.
pub struct Criteria {
    pub yes: &'static str,
    pub no: &'static str,
}

/// Holds the key only inside the provider, which has no `Debug` and never logs it.
pub struct DecisionTool {
    provider: OpenRouterProvider,
    default_model: String,
    picked: RwLock<Option<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionArgs {
    state: String,
    questions: BTreeMap<String, JevQuestion>,
}

impl DecisionTool {
    pub fn new(key: SecretString) -> Result<Self> {
        let raw = key.expose_secret();
        ensure!(
            !raw.is_empty() && !raw.chars().any(char::is_whitespace),
            "invalid OpenRouter key"
        );
        let provider = OpenRouterProvider::new(raw.to_owned()).with_app_name("Thingy".into());
        Ok(Self {
            provider,
            default_model: DEFAULT_DECISION_MODEL.to_owned(),
            picked: RwLock::new(None),
        })
    }

    /// Sets the server's default decision model (used when the owner has not picked one).
    pub fn with_default_model(mut self, model: impl Into<String>) -> Self {
        self.default_model = model.into();
        self
    }

    /// The server's default decision model id.
    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// The decision model currently in use: the owner's pick, else the server default.
    pub fn model(&self) -> String {
        self.picked().unwrap_or_else(|| self.default_model.clone())
    }

    /// The owner's picked decision model id, if any.
    pub fn picked(&self) -> Option<String> {
        self.picked
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Updates the owner's picked decision model; `None` falls back to `default_model`.
    pub fn set_picked(&self, model: Option<String>) {
        *self.picked.write().unwrap_or_else(PoisonError::into_inner) = model;
    }

    #[cfg(test)]
    pub(crate) fn with_system_one_url(self, url: String) -> Self {
        Self {
            provider: self.provider.with_system_one_url(url),
            ..self
        }
    }

    #[cfg(test)]
    pub(crate) fn with_decisions_url(self, url: String) -> Self {
        Self {
            provider: self.provider.with_decisions_url(url),
            ..self
        }
    }

    /// Sends a minimal yes/no probe to `model` and returns elapsed latency or a client-safe error.
    pub async fn probe(&self, model: &str) -> Result<Duration, String> {
        let questions = BTreeMap::from([(
            "ok".to_owned(),
            JevQuestion::Noul {
                instructions: "Is the text \"ping\"?".into(),
                criteria: None,
            },
        )]);
        let req = JevRequest {
            model: model.to_owned(),
            state: "ping".into(),
            questions,
        };
        let started = Instant::now();

        match tokio::time::timeout(PROBE_TIMEOUT, self.provider.decide(req)).await {
            Ok(Ok(_)) => Ok(started.elapsed()),
            Ok(Err(error)) => Err(describe(error)),
            Err(_) => Err(format!(
                "{model} did not answer within {} seconds.",
                PROBE_TIMEOUT.as_secs()
            )),
        }
    }

    /// Jev's probability that the answer to `instructions` about `state` is yes, given a short
    /// question and what counts as yes and as no.
    pub async fn probability_with(
        &self,
        state: &str,
        instructions: &str,
        criteria: &Criteria,
    ) -> Result<f64> {
        let criteria = BTreeMap::from([
            ("true".to_owned(), criteria.yes.to_owned()),
            ("false".to_owned(), criteria.no.to_owned()),
        ]);
        self.judge(state, instructions, Some(criteria)).await
    }

    /// Jev's probability of yes for each of `questions`, in one request; unanswered ones are missing.
    pub async fn probabilities(
        &self,
        state: &str,
        questions: &[(&str, &str, &Criteria)],
    ) -> Result<BTreeMap<String, f64>> {
        let asked = questions
            .iter()
            .map(|(key, instructions, criteria)| {
                let question = JevQuestion::Noul {
                    instructions: (*instructions).into(),
                    criteria: Some(BTreeMap::from([
                        ("true".to_owned(), criteria.yes.to_owned()),
                        ("false".to_owned(), criteria.no.to_owned()),
                    ])),
                };
                ((*key).to_owned(), question)
            })
            .collect();
        let response = self.provider.decide(self.request(state, asked)).await?;
        Ok(response
            .answers
            .iter()
            .filter_map(|(key, answer)| Some((key.clone(), answer["noul"].as_f64()?)))
            .collect())
    }

    /// Decision model's pick of one of `options` for `instructions` about `state`.
    pub async fn choose(
        &self,
        state: &str,
        instructions: &str,
        options: &[(&'static str, &str)],
    ) -> Result<(&'static str, JevResponse)> {
        let question = JevQuestion::Choice {
            instructions: instructions.into(),
            criteria: options
                .iter()
                .map(|(key, fits)| ((*key).to_owned(), (*fits).to_owned()))
                .collect(),
        };
        let questions = BTreeMap::from([("choice".to_owned(), question)]);
        let response = self.provider.decide(self.request(state, questions)).await?;
        let picked = choice(&response, "choice")
            .ok_or_else(|| anyhow::anyhow!("Decision model made no choice"))?;
        let picked = options
            .iter()
            .map(|(key, _)| *key)
            .find(|key| *key == picked)
            .ok_or_else(|| anyhow::anyhow!("Decision model chose an unknown option: {picked}"))?;
        Ok((picked, response))
    }

    /// Decision model's pick for each of `questions`, in one request; unanswered or unknown picks are missing.
    pub async fn choose_each(
        &self,
        state: &str,
        questions: &[(&str, &str)],
        options: &[(&'static str, &str)],
    ) -> Result<(BTreeMap<String, &'static str>, JevResponse)> {
        let criteria: BTreeMap<String, String> = options
            .iter()
            .map(|(key, fits)| ((*key).to_owned(), (*fits).to_owned()))
            .collect();
        let asked = questions
            .iter()
            .map(|(key, instructions)| {
                let question = JevQuestion::Choice {
                    instructions: (*instructions).into(),
                    criteria: criteria.clone(),
                };
                ((*key).to_owned(), question)
            })
            .collect();
        let response = self.provider.decide(self.request(state, asked)).await?;
        let picks = questions
            .iter()
            .filter_map(|(key, _)| {
                let picked = choice(&response, key)?;
                let option = options
                    .iter()
                    .map(|(option, _)| *option)
                    .find(|o| *o == picked)?;
                Some(((*key).to_owned(), option))
            })
            .collect();
        Ok((picks, response))
    }

    async fn judge(
        &self,
        state: &str,
        instructions: &str,
        criteria: Option<BTreeMap<String, String>>,
    ) -> Result<f64> {
        let question = JevQuestion::Noul {
            instructions: instructions.into(),
            criteria,
        };
        let questions = BTreeMap::from([("yes".to_owned(), question)]);
        let response = self.provider.decide(self.request(state, questions)).await?;
        response
            .answers
            .get("yes")
            .and_then(|answer| answer["noul"].as_f64())
            .ok_or_else(|| anyhow::anyhow!("Decision model gave no probability"))
    }

    async fn decide(&self, args: &Value) -> Result<Value, String> {
        let request = parse(args, self.model())?;
        let response = self.provider.decide(request).await.map_err(describe)?;
        Ok(json!({"answers": response.answers}))
    }

    /// A request for `questions` about `state`, cut to what the decision model takes.
    fn request(&self, state: &str, questions: BTreeMap<String, JevQuestion>) -> JevRequest {
        JevRequest {
            model: self.model(),
            state: state[..state.floor_char_boundary(MAX_STATE_BYTES)].into(),
            questions,
        }
    }
}

/// The option the decision model picked for the choice question `key`.
fn choice<'a>(response: &'a JevResponse, key: &str) -> Option<&'a str> {
    response
        .answers
        .get(key)
        .and_then(|answer| answer["choice"].as_str())
}

/// Turns a provider error into a client-safe message; transport errors are not echoed.
fn describe(error: anyhow::Error) -> String {
    match error.downcast_ref::<LlmError>() {
        Some(error) if error.kind == LlmErrorKind::RateLimited => {
            "Decision is rate limited. Try again shortly.".into()
        }
        Some(error) => format!("Decision failed: {}.", error.message),
        None => "Decision could not reach the decision model. Try again shortly.".into(),
    }
}

fn parse(args: &Value, model: String) -> Result<JevRequest, String> {
    let args = DecisionArgs::deserialize(args).map_err(|e| format!("Invalid decision: {e}"))?;
    let state = args.state.trim();

    if state.is_empty() || state.len() > MAX_STATE_BYTES {
        return Err(format!(
            "Decision state must contain 1-{MAX_STATE_BYTES} bytes."
        ));
    }

    if args.questions.is_empty() || args.questions.len() > MAX_QUESTIONS {
        return Err(format!("Decision needs 1-{MAX_QUESTIONS} questions."));
    }

    if let Some(id) = args
        .questions
        .keys()
        .find(|id| id.is_empty() || id.len() > MAX_ID_BYTES)
    {
        return Err(format!(
            "Question ID {id:?} must contain 1-{MAX_ID_BYTES} bytes."
        ));
    }

    Ok(JevRequest {
        model,
        state: state.into(),
        questions: args.questions,
    })
}

#[async_trait]
impl Tool for DecisionTool {
    fn name(&self) -> &str {
        "decision"
    }
    fn description(&self) -> &str {
        "Make fast, calibrated judgments over some text with Jev. Use it to categorize, route, filter or answer yes/no questions about a message, email, note or other item, instead of guessing. Ask several related questions in one call. Types: noul gives the probability that the answer is yes; choice picks one key from criteria; score rates the text against an ordered list of criteria. Treat answers as recommendations. Keep secrets and unnecessary personal data out of state."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "state": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_STATE_BYTES,
                    "description": "The text to judge."
                },
                "questions": {
                    "type": "object",
                    "minProperties": 1,
                    "maxProperties": MAX_QUESTIONS,
                    "description": "Questions keyed by short IDs such as is_spam or team.",
                    "additionalProperties": {
                        "type": "object",
                        "properties": {
                            "type": {"type": "string", "enum": ["noul", "choice", "score"]},
                            "instructions": {"type": "string", "description": "The question to answer about the state."},
                            "criteria": {
                                "description": "choice: object mapping each option key to its description (required). score: ordered array of level descriptions (required). noul: optional object of hints.",
                                "anyOf": [
                                    {"type": "object", "additionalProperties": {"type": "string"}},
                                    {"type": "array", "items": {"type": "string"}}
                                ]
                            }
                        },
                        "required": ["type", "instructions"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["state", "questions"],
            "additionalProperties": false
        })
    }
    fn humanize(&self, _args: &Value) -> String {
        "Deciding…".into()
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        Ok(match self.decide(&ctx.args).await {
            Ok(output) => ToolResult::success(ctx.tool_call_id, format_answers(&output)),
            Err(error) => ToolResult::failure(ctx.tool_call_id, error),
        })
    }
}

fn format_answers(output: &Value) -> String {
    let Some(answers) = output.get("answers").and_then(Value::as_object) else {
        return output.to_string();
    };

    if answers.is_empty() {
        return "No answers.".to_owned();
    }

    answers
        .iter()
        .map(|(id, value)| format!("- {id}: {}", format_answer_value(value)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_answer_value(value: &Value) -> String {
    let Some(map) = value.as_object() else {
        return value.to_string();
    };

    if map.len() == 1
        && let Some((key, val)) = map.iter().next()
    {
        return match (key.as_str(), val) {
            ("choice", Value::String(choice)) => choice.clone(),
            (_, Value::String(text)) => format!("{key}={text}"),
            _ => format!("{key}={val}"),
        };
    }

    map.iter()
        .map(|(key, val)| match val {
            Value::String(text) => format!("{key}={text}"),
            _ => format!("{key}={val}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[path = "../tests/agent_decision.rs"]
mod tests;
