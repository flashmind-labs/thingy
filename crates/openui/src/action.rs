//! What a button does: an action plan of steps run in order.

use indexmap::IndexMap;
use serde::{Serialize, Serializer};

use crate::ast::{Node, RuntimeRefKind};
use crate::value::Value;

/// The steps of an action, in order. `@ToAssistant(...)` is a plan of one
/// step and `Action([...])` joins several.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct ActionPlan {
    pub steps: Vec<ActionStep>,
}

/// One step of an action.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionStep {
    /// `@Run(query)`: fetch a query again or fire a mutation.
    Run {
        statement_id: String,
        kind: RuntimeRefKind,
    },
    /// `@ToAssistant(message, context)`: send the message as the user's next one.
    ToAssistant {
        message: String,
        context: Option<Value>,
    },
    /// `@OpenUrl(url)`: open a web page.
    OpenUrl { url: String },
    /// `@Set($name, value)`: write the variable, with `value` evaluated when the step runs.
    Set { target: String, value: Node },
    /// `@Reset($a, $b)`: put the variables back to their declared values.
    Reset { targets: Vec<String> },
    /// An object with a `type` written as data in `Action([...])`, such as
    /// `{type: "open_url", url: "..."}`, kept for the host to read.
    Data(IndexMap<String, Value>),
}

impl ActionStep {
    /// The step as the JS runtime's plain object.
    pub(crate) fn to_value(&self) -> Value {
        let entry = |key: &str, value: Value| (key.to_owned(), value);

        let entries: IndexMap<String, Value> = match self {
            ActionStep::Run { statement_id, kind } => [
                entry("type", "run".into()),
                entry("statementId", statement_id.as_str().into()),
                entry("refType", Into::<&'static str>::into(*kind).into()),
            ]
            .into_iter()
            .collect(),
            ActionStep::ToAssistant { message, context } => {
                let mut entries: IndexMap<String, Value> = [
                    entry("type", "continue_conversation".into()),
                    entry("message", message.as_str().into()),
                ]
                .into_iter()
                .collect();

                if let Some(context) = context {
                    entries.insert("context".into(), context.clone());
                }

                entries
            }
            ActionStep::OpenUrl { url } => [
                entry("type", "open_url".into()),
                entry("url", url.as_str().into()),
            ]
            .into_iter()
            .collect(),
            ActionStep::Set { target, value } => [
                entry("type", "set".into()),
                entry("target", target.as_str().into()),
                entry("valueAST", Value::Expr(Box::new(value.clone()))),
            ]
            .into_iter()
            .collect(),
            ActionStep::Reset { targets } => [
                entry("type", "reset".into()),
                entry(
                    "targets",
                    Value::List(
                        targets
                            .iter()
                            .map(|target| target.as_str().into())
                            .collect(),
                    ),
                ),
            ]
            .into_iter()
            .collect(),
            ActionStep::Data(entries) => entries.clone(),
        };

        Value::Object(entries)
    }

    /// A data step posing as a library's custom action, which only a real call may make.
    pub(crate) fn is_foreign_custom(&self) -> bool {
        matches!(self, ActionStep::Data(entries) if entries.get("type").and_then(Value::as_str) == Some("custom_action"))
    }
}

impl Serialize for ActionStep {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(serializer)
    }
}

/// What a button's `action` prop asks for, read the way the desktop reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum ButtonAction {
    /// Steps to run.
    Plan(ActionPlan),
    /// A plain string where an action belongs: the message to send.
    Message(String),
    /// A legacy action object such as `{type: "open_url", url: "..."}`.
    Legacy(IndexMap<String, Value>),
    /// No action: the button sends its label.
    Label,
}

impl From<Option<&Value>> for ButtonAction {
    fn from(value: Option<&Value>) -> Self {
        match value {
            Some(Value::Plan(plan)) => ButtonAction::Plan(plan.clone()),
            Some(Value::Str(message)) => ButtonAction::Message(message.clone()),
            Some(Value::Object(entries)) => ButtonAction::Legacy(entries.clone()),
            _ => ButtonAction::Label,
        }
    }
}
