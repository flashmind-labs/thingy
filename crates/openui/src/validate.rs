//! The problems found in a block, and the checks of a materialized argument
//! against its parameter's shape. The messages are the JS runtime's.

use crate::schema::{Component, Shape};
use crate::value::Value;

/// Collects the problems of one block.
#[derive(Debug)]
pub(crate) struct Report {
    pub errors: Vec<String>,
    /// The block was cut off: an enum value may not be written out yet.
    pub partial: bool,
}

impl Report {
    pub(crate) fn push(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn mismatch(&mut self, path: &str, expected: &str, actual: &str) {
        self.push(format!(
            "field \"{path}\" expects {expected} but got {actual}"
        ));
    }

    pub(crate) fn unknown_component(&mut self, name: &str) {
        let available: Vec<&str> = Component::ALL
            .iter()
            .map(|component| component.as_ref())
            .collect();
        self.push(format!(
            "Unknown component \"{name}\" \u{2014} not found in catalog or builtins. Available components: {}",
            available.join(", ")
        ));
    }

    /// Whether a materialized value fits its shape. An invalid list item is
    /// reported but does not make its list invalid.
    pub(crate) fn check(&mut self, value: &Value, shape: Shape, path: &str) -> bool {
        let actual = match value {
            Value::Null | Value::Expr(_) => return true,
            Value::Element(component) => {
                let Some(expected) = shape.data_type() else {
                    return true;
                };
                self.mismatch(path, expected, &format!("component \"{component}\""));
                return false;
            }
            value => value.js_type(),
        };

        match shape {
            Shape::Any | Shape::Scalar | Shape::Union => true,
            Shape::Components(names) => {
                let expected: Vec<&str> = names.iter().map(|name| name.as_ref()).collect();
                let actual = match actual {
                    "object" => "plain object",
                    actual => actual,
                };
                self.mismatch(path, &expected.join(" | "), actual);
                false
            }
            Shape::List(items) => {
                let Value::List(list) = value else {
                    self.mismatch(path, "array", actual);
                    return false;
                };

                for (at, item) in list.iter().enumerate() {
                    self.check(item, *items, &format!("{path}/{at}"));
                }

                true
            }
            Shape::Object(params) => {
                let Value::Object(fields) = value else {
                    self.mismatch(path, "object", actual);
                    return false;
                };

                for param in params {
                    // A key written twice keeps its last value.
                    if let Some((key, value)) =
                        fields.iter().rev().find(|(key, _)| key == param.name)
                    {
                        self.check(value, param.shape, &format!("{path}/{key}"));
                    }
                }

                true
            }
            Shape::Enum(values) => {
                let written = match value {
                    _ if self.partial => return true,
                    Value::Str(text) if values.contains(&text.as_str()) => return true,
                    Value::Str(text) => serde_json::Value::from(text.as_str()).to_string(),
                    Value::Num(n) => json_number(*n),
                    Value::Bool(b) => b.to_string(),
                    _ => return true,
                };
                let expected: Vec<String> =
                    values.iter().map(|value| format!("\"{value}\"")).collect();
                self.mismatch(path, &format!("one of [{}]", expected.join(", ")), &written);
                false
            }
            Shape::Str | Shape::Num | Shape::Bool => {
                let expected = shape.data_type().unwrap_or_default();

                if actual == expected {
                    return true;
                }

                self.mismatch(path, expected, actual);
                false
            }
        }
    }
}

impl Shape {
    /// The type a component in this slot is reported against, when the slot
    /// takes plain data only.
    fn data_type(self) -> Option<&'static str> {
        match self {
            Shape::Str | Shape::Enum(_) => Some("string"),
            Shape::Num => Some("number"),
            Shape::Bool => Some("boolean"),
            Shape::List(_) => Some("array"),
            Shape::Object(_) => Some("object"),
            Shape::Any | Shape::Scalar | Shape::Components(_) | Shape::Union => None,
        }
    }
}

/// A number the way JavaScript writes it as JSON: a whole one without a
/// fraction, and infinity as null.
fn json_number(n: f64) -> String {
    // 2^53: whole numbers below it are exact in both an f64 and an i64.
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a whole number below 2^53 converts exactly"
        )]
        return (n as i64).to_string();
    }

    serde_json::Value::from(n).to_string()
}
