//! What a statement materializes to, as its checks see it.

use crate::ast::Node;
use crate::schema::Component;

/// An argument of a component.
#[derive(Debug, Clone)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
    Element(Component),
    /// An expression that only has a value at runtime.
    Expr(Node),
}

impl Value {
    pub(crate) fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// JavaScript's `typeof`, with `"array"` for a list.
    pub(crate) fn js_type(&self) -> &'static str {
        match self {
            Value::Bool(_) => "boolean",
            Value::Num(_) => "number",
            Value::Str(_) => "string",
            Value::List(_) => "array",
            _ => "object",
        }
    }
}
