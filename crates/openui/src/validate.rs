//! What the parser reports about a block, and the checks of a materialized
//! argument against its parameter's shape. An invalid list item is dropped;
//! an invalid optional argument is left out; an invalid required one drops
//! its component.

use serde::Serialize;
use strum::{AsRefStr, Display, EnumString, IntoStaticStr};

use crate::StatementId;
use crate::schema::{Component, Shape};
use crate::value::Value;

/// A problem the parser found, with the message the JS runtime gives for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationError {
    pub code: ErrorCode,
    /// The component, function or call the problem is in.
    pub component: String,
    /// A JSON pointer to the argument, such as `/rows/0`; empty for the call.
    pub path: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_id: Option<StatementId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, AsRefStr, IntoStaticStr, Display, EnumString,
)]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab-case")]
pub enum ErrorCode {
    TypeMismatch,
    MissingRequired,
    NullRequired,
    UnknownComponent,
    InlineReserved,
    ExcessArgs,
    UnknownFunction,
    QueryCycle,
    NoRoot,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, AsRefStr, IntoStaticStr, Display, EnumString,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Severity {
    Warning,
}

/// Why a block has no root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoRoot {
    Missing,
    NotComponent,
    /// No `root` statement, so the first `Stack` statement is drawn.
    Fallback,
}

/// A problem, before it becomes a [`ValidationError`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Issue {
    TypeMismatch { expected: String, actual: String },
    MissingRequired { signature: String },
    NullRequired { signature: String },
    UnknownComponent,
    InlineReserved,
    ExcessArgs { declared: usize, got: usize },
    UnknownFunction,
    QueryCycle(Vec<String>),
    NoRoot(NoRoot),
}

const DASH: &str = "\u{2014}";

impl Issue {
    fn code(&self) -> ErrorCode {
        match self {
            Issue::TypeMismatch { .. } => ErrorCode::TypeMismatch,
            Issue::MissingRequired { .. } => ErrorCode::MissingRequired,
            Issue::NullRequired { .. } => ErrorCode::NullRequired,
            Issue::UnknownComponent => ErrorCode::UnknownComponent,
            Issue::InlineReserved => ErrorCode::InlineReserved,
            Issue::ExcessArgs { .. } => ErrorCode::ExcessArgs,
            Issue::UnknownFunction => ErrorCode::UnknownFunction,
            Issue::QueryCycle(_) => ErrorCode::QueryCycle,
            Issue::NoRoot(_) => ErrorCode::NoRoot,
        }
    }

    fn message(&self, component: &str, path: &str) -> String {
        match self {
            Issue::TypeMismatch { expected, actual } => {
                format!("field \"{path}\" expects {expected} but got {actual}")
            }
            Issue::MissingRequired { signature } => {
                format!("missing required field \"{path}\" {DASH} signature: {signature}")
            }
            Issue::NullRequired { signature } => {
                format!("required field \"{path}\" cannot be null {DASH} signature: {signature}")
            }
            Issue::UnknownComponent => {
                let available: Vec<&str> = Component::ALL
                    .iter()
                    .map(|component| component.as_ref())
                    .collect();
                format!(
                    "Unknown component \"{component}\" {DASH} not found in catalog or builtins. Available components: {}",
                    available.join(", ")
                )
            }
            Issue::InlineReserved => format!(
                "{component}() must be declared as a top-level statement, not used inline as a value"
            ),
            Issue::ExcessArgs { declared, got } => format!(
                "{component} takes {declared} arg(s), got {got} ({} excess dropped)",
                got - declared
            ),
            Issue::UnknownFunction => format!(
                "Unknown function \"@{component}\": not a built-in or action step. The call evaluates to null"
            ),
            Issue::QueryCycle(cycle) => format!(
                "Queries {} read each other's results, so none of them can run first. They do not run",
                cycle.join(", ")
            ),
            Issue::NoRoot(NoRoot::NotComponent) => "root does not evaluate to a component".into(),
            Issue::NoRoot(NoRoot::Fallback) => format!(
                "No root statement. Rendering the first statement that calls the root component {component}"
            ),
            Issue::NoRoot(NoRoot::Missing) if component.is_empty() => "No root statement".into(),
            Issue::NoRoot(NoRoot::Missing) => {
                format!("No root statement, and no statement calls the root component {component}")
            }
        }
    }
}

/// Collects the problems of one parse.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub errors: Vec<ValidationError>,
    /// The statement being materialized, named by the problems found in it.
    pub statement: Option<String>,
    /// The block is still streaming: enum values may still be typed out.
    pub partial: bool,
}

impl Report {
    pub(crate) fn push(&mut self, component: &str, path: &str, issue: Issue) {
        self.errors.push(ValidationError {
            code: issue.code(),
            component: component.to_owned(),
            path: path.to_owned(),
            message: issue.message(component, path),
            statement_id: self.statement.as_deref().map(StatementId::from),
            severity: (issue == Issue::NoRoot(NoRoot::Fallback)).then_some(Severity::Warning),
        });
    }

    /// Checks a materialized value against its shape: the value, cleaned of
    /// invalid list items, or none when it is invalid.
    pub(crate) fn check(
        &mut self,
        value: Value,
        shape: Shape,
        component: &str,
        path: &str,
    ) -> Option<Value> {
        let value = match value {
            Value::Null | Value::Expr(_) => return Some(value),
            Value::Element(element) => {
                return match shape.element_mismatch() {
                    Some(expected) => {
                        let actual = format!("component \"{}\"", element.component);
                        self.push(
                            component,
                            path,
                            Issue::TypeMismatch {
                                expected: expected.into(),
                                actual,
                            },
                        );
                        None
                    }
                    None => Some(Value::Element(element)),
                };
            }
            value => value,
        };

        match shape {
            Shape::Components(names) => {
                let expected = names
                    .iter()
                    .map(|name| name.as_ref())
                    .collect::<Vec<_>>()
                    .join(" | ");
                let actual = match &value {
                    Value::List(_) => "array",
                    Value::Str(_) => "string",
                    Value::Num(_) => "number",
                    Value::Bool(_) => "boolean",
                    _ => "plain object",
                };
                self.push(
                    component,
                    path,
                    Issue::TypeMismatch {
                        expected,
                        actual: actual.into(),
                    },
                );
                None
            }
            Shape::Any | Shape::Scalar | Shape::Union => Some(value),
            Shape::List(items) => {
                let Value::List(list) = value else {
                    self.push(
                        component,
                        path,
                        Issue::TypeMismatch {
                            expected: "array".into(),
                            actual: value.js_type().into(),
                        },
                    );
                    return None;
                };

                let kept = list
                    .into_iter()
                    .enumerate()
                    .filter_map(|(at, item)| {
                        self.check(item, *items, component, &format!("{path}/{at}"))
                    })
                    .collect();
                Some(Value::List(kept))
            }
            Shape::Enum(values) => {
                // A value still streaming in may become one of them.
                if self.partial || !matches!(value, Value::Str(_) | Value::Num(_) | Value::Bool(_))
                {
                    return Some(value);
                }

                if matches!(&value, Value::Str(text) if values.contains(&text.as_str())) {
                    return Some(value);
                }

                let expected = format!(
                    "one of [{}]",
                    values
                        .iter()
                        .map(|value| format!("\"{value}\""))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                let actual = serde_json::to_string(&value).unwrap_or_default();
                self.push(component, path, Issue::TypeMismatch { expected, actual });
                None
            }
            Shape::Str | Shape::Num | Shape::Bool => {
                let expected = shape.element_mismatch().unwrap_or_default();

                if value.js_type() == expected {
                    return Some(value);
                }

                self.push(
                    component,
                    path,
                    Issue::TypeMismatch {
                        expected: expected.into(),
                        actual: value.js_type().into(),
                    },
                );
                None
            }
        }
    }
}

impl Shape {
    /// The type a component in this slot is reported against, when the slot
    /// takes plain data only.
    fn element_mismatch(self) -> Option<&'static str> {
        match self {
            Shape::Str | Shape::Enum(_) => Some("string"),
            Shape::Num => Some("number"),
            Shape::Bool => Some("boolean"),
            Shape::List(_) => Some("array"),
            Shape::Any | Shape::Scalar | Shape::Components(_) | Shape::Union => None,
        }
    }
}
