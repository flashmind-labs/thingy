//! Values: what a statement materializes to and what evaluation makes of it,
//! with the JavaScript conversions the language inherits (truthiness, loose
//! equality, `String(x)` and `Number(x)`). An action is a value too: the
//! plan of steps a button runs.

use std::cmp::Ordering;

use indexmap::IndexMap;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use crate::StatementId;
use crate::ast::{JsNumber, Node, RuntimeRefKind};
use crate::schema::Component;

/// A value in a component's props.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Value>),
    Object(IndexMap<String, Value>),
    Element(Box<Element>),
    /// An expression still to evaluate, in a materialized tree.
    Expr(Box<Node>),
    /// A prop bound to a `$variable`: reading it reads the variable, and
    /// setting it writes `expr` with `$value` as what was entered.
    Binding(Binding),
    /// The steps an action runs, in order.
    Plan(ActionPlan),
}

/// A component with its props.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub component: Component,
    pub props: IndexMap<&'static str, Value>,
    /// Parsed from a block that was still streaming.
    pub partial: bool,
    pub has_dynamic_props: bool,
    /// Where the call sits in its statement: `id`, or `id.n` for one nested in it.
    pub component_id: Option<String>,
    /// The statement the element came from, when it is a statement's whole value.
    pub statement_id: Option<StatementId>,
}

/// A prop bound to a `$variable`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Binding {
    /// The variable, with its `$`.
    pub target: String,
    /// What a new value writes: `$value` for the plain binding.
    pub expr: Node,
}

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

impl Element {
    pub fn prop(&self, name: &str) -> Option<&Value> {
        self.props.get(name)
    }
}

impl Binding {
    pub(crate) fn plain(target: String) -> Self {
        Self {
            target,
            expr: Node::StateRef("$value".into()),
        }
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Value::Str(text.into())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Value::Str(text)
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Num(n)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_element(&self) -> Option<&Element> {
        match self {
            Value::Element(element) => Some(element),
            _ => None,
        }
    }

    /// JavaScript truthiness: `null`, `false`, `0`, NaN and `""` are false.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(text) => !text.is_empty(),
            _ => true,
        }
    }

    /// The runtime's number reading: numbers as they are, numeric text as
    /// its number, booleans as 1 or 0, and anything else as 0.
    pub fn to_number(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Str(text) => {
                let n = js_parse_number(text);
                if n.is_nan() { 0.0 } else { n }
            }
            Value::Bool(b) => f64::from(u8::from(*b)),
            _ => 0.0,
        }
    }

    /// What JavaScript's `String(value)` gives.
    pub fn to_js_string(&self) -> String {
        match self {
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => js_number_to_string(*n),
            Value::Str(text) => text.clone(),
            Value::List(items) => join(items),
            Value::Object(_)
            | Value::Element(_)
            | Value::Expr(_)
            | Value::Binding(_)
            | Value::Plan(_) => "[object Object]".into(),
        }
    }

    /// JavaScript's `typeof`, with `"array"` for a list.
    pub(crate) fn js_type(&self) -> &'static str {
        match self {
            Value::Null => "object",
            Value::Bool(_) => "boolean",
            Value::Num(_) => "number",
            Value::Str(_) => "string",
            Value::List(_) => "array",
            _ => "object",
        }
    }

    /// JavaScript's loose equality (`==`). Two objects are never equal: each
    /// evaluation makes new ones.
    pub fn loose_eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Null, _) | (_, Value::Null) => false,
            (Value::Num(a), Value::Num(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Num(n), Value::Str(text)) | (Value::Str(text), Value::Num(n)) => {
                *n == js_parse_number(text)
            }
            (Value::Bool(b), other) | (other, Value::Bool(b)) => {
                Value::Num(f64::from(u8::from(*b))).loose_eq(other)
            }
            (object, primitive @ (Value::Num(_) | Value::Str(_)))
            | (primitive @ (Value::Num(_) | Value::Str(_)), object) => {
                Value::Str(object.to_js_string()).loose_eq(primitive)
            }
            _ => false,
        }
    }

    /// `value[field]` as the runtime reads it; absent is null.
    pub(crate) fn field(&self, field: &str) -> Value {
        match self {
            Value::Object(entries) => entries.get(field).cloned().unwrap_or_default(),
            Value::Str(text) if field == "length" => Value::Num(utf16_len(text)),
            Value::List(items) if field == "length" => Value::Num(len_f64(items.len())),
            Value::List(items) => field
                .parse::<usize>()
                .ok()
                .and_then(|at| items.get(at))
                .cloned()
                .unwrap_or_default(),
            Value::Str(text) => field
                .parse::<usize>()
                .ok()
                .and_then(|at| text.chars().nth(at))
                .map(|c| Value::Str(c.into()))
                .unwrap_or_default(),
            Value::Element(element) => match field {
                "props" => Value::Object(
                    element
                        .props
                        .iter()
                        .map(|(key, value)| ((*key).to_owned(), value.clone()))
                        .collect(),
                ),
                "typeName" => Value::Str(Into::<&'static str>::into(element.component).into()),
                _ => Value::Null,
            },
            _ => Value::Null,
        }
    }

    /// `value.a.b` for a dotted path, as `@Sort` and `@Filter` read fields.
    pub(crate) fn path(&self, path: &str) -> Value {
        if path.is_empty() || self.is_null() {
            return Value::Null;
        }

        let mut current = self.clone();

        for part in path.split('.') {
            if current.is_null() {
                return Value::Null;
            }

            current = current.field(part);
        }

        current
    }

    /// The value as an expression of literals, as `@Each` writes its item into its template.
    pub(crate) fn to_literal(&self) -> Node {
        match self {
            Value::Null => Node::Null,
            Value::Bool(b) => Node::Bool(*b),
            Value::Num(n) => Node::Num(*n),
            Value::Str(text) => Node::Str(text.clone()),
            Value::List(items) => Node::Array(items.iter().map(Value::to_literal).collect()),
            Value::Object(entries) => Node::Object(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), value.to_literal()))
                    .collect(),
            ),
            Value::Element(element) => {
                let mut entries = vec![
                    ("type".to_owned(), Node::Str("element".into())),
                    (
                        "typeName".to_owned(),
                        Node::Str(Into::<&'static str>::into(element.component).into()),
                    ),
                    (
                        "props".to_owned(),
                        Node::Object(
                            element
                                .props
                                .iter()
                                .map(|(key, value)| ((*key).to_owned(), value.to_literal()))
                                .collect(),
                        ),
                    ),
                    ("partial".to_owned(), Node::Bool(element.partial)),
                    (
                        "hasDynamicProps".to_owned(),
                        Node::Bool(element.has_dynamic_props),
                    ),
                ];

                if let Some(id) = &element.component_id {
                    entries.push(("componentId".into(), Node::Str(id.clone())));
                }

                if let Some(id) = &element.statement_id {
                    entries.push(("statementId".into(), Node::Str(id.to_string())));
                }

                Node::Object(entries)
            }
            // An expression or a binding read as data is an object the template cannot use.
            Value::Expr(_) | Value::Binding(_) => Node::Object(Vec::new()),
            Value::Plan(plan) => Node::Object(vec![(
                "steps".into(),
                Node::Array(
                    plan.steps
                        .iter()
                        .map(|step| step.to_value().to_literal())
                        .collect(),
                ),
            )]),
        }
    }

    /// True when the value holds something only evaluation can resolve.
    pub(crate) fn is_dynamic(&self) -> bool {
        match self {
            Value::Expr(_) | Value::Plan(_) | Value::Binding(_) => true,
            Value::List(items) => items.iter().any(Value::is_dynamic),
            Value::Element(element) => element.has_dynamic_props,
            Value::Object(entries) => {
                matches!(entries.get("steps"), Some(Value::List(_)))
                    || entries.values().any(Value::is_dynamic)
            }
            _ => false,
        }
    }
}

/// `Array.prototype.join(",")`: null items are empty.
fn join(items: &[Value]) -> String {
    items
        .iter()
        .map(|item| {
            if item.is_null() {
                String::new()
            } else {
                item.to_js_string()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn len_f64(len: usize) -> f64 {
    // Lengths of parsed text and lists stay far below 2^53.
    u32::try_from(len).map(f64::from).unwrap_or(f64::MAX)
}

/// A string's length as JavaScript counts it, in UTF-16 units.
fn utf16_len(text: &str) -> f64 {
    len_f64(text.encode_utf16().count())
}

/// JavaScript's whitespace, for `trim` and `Number(text)`.
pub(crate) fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// JavaScript's `Number(text)`: NaN when the text is not a number.
pub(crate) fn js_parse_number(text: &str) -> f64 {
    let text = text.trim_matches(is_js_space);

    if text.is_empty() {
        return 0.0;
    }

    let radix = |digits: &str, radix: u32| {
        u64::from_str_radix(digits, radix)
            .ok()
            .map_or(f64::NAN, |n| n as f64)
    };

    match text.get(..2) {
        Some("0x" | "0X") => return radix(&text[2..], 16),
        Some("0o" | "0O") => return radix(&text[2..], 8),
        Some("0b" | "0B") => return radix(&text[2..], 2),
        _ => {}
    }

    match text {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }

    // Rust also reads `inf` and `nan`, which JavaScript does not.
    let digits = text.trim_start_matches(['+', '-']);
    if !digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return f64::NAN;
    }

    text.parse().unwrap_or(f64::NAN)
}

/// JavaScript's `String(n)`: the shortest digits that read back as `n`, in
/// plain notation from 1e-7 to 1e21 and exponent notation outside.
pub fn js_number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }

    if n.is_infinite() {
        return if n > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }

    if n == 0.0 {
        return "0".into();
    }

    let sign = if n < 0.0 { "-" } else { "" };
    let scientific = format!("{:e}", n.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let k = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let point = exponent + 1;

    let body = match point {
        _ if k <= point && point <= 21 => format!(
            "{digits}{}",
            "0".repeat((point - k).unsigned_abs() as usize)
        ),
        1..=21 => {
            let (whole, fraction) = digits.split_at(point.unsigned_abs() as usize);
            format!("{whole}.{fraction}")
        }
        -5..=0 => format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize)),
        _ => {
            let (first, rest) = digits.split_at(1);
            let fraction = if rest.is_empty() {
                String::new()
            } else {
                format!(".{rest}")
            };
            let power = point - 1;
            let sign = if power < 0 { "-" } else { "+" };
            format!("{first}{fraction}e{sign}{}", power.unsigned_abs())
        }
    };

    format!("{sign}{body}")
}

/// An approximation of `localeCompare` in the root locale: letters compare
/// without case first, then lower case before upper case.
pub(crate) fn locale_compare(a: &str, b: &str) -> Ordering {
    let folded = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let case = |text: &str| text.chars().map(|c| !c.is_lowercase()).collect::<Vec<_>>();

    folded(a)
        .cmp(&folded(b))
        .then_with(|| case(a).cmp(&case(b)))
        .then_with(|| a.cmp(b))
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Null => serializer.serialize_unit(),
            Value::Bool(b) => serializer.serialize_bool(*b),
            Value::Num(n) => JsNumber(*n).serialize(serializer),
            Value::Str(text) => serializer.serialize_str(text),
            Value::List(items) => items.serialize(serializer),
            Value::Object(entries) => entries.serialize(serializer),
            Value::Element(element) => element.serialize(serializer),
            Value::Expr(node) => node.serialize(serializer),
            Value::Binding(binding) => {
                let mut map = serializer.serialize_map(Some(3))?;
                map.serialize_entry("__reactive", "assign")?;
                map.serialize_entry("target", &binding.target)?;
                map.serialize_entry("expr", &binding.expr)?;
                map.end()
            }
            Value::Plan(plan) => plan.serialize(serializer),
        }
    }
}

/// The JS runtime's element shape: `{ type: "element", typeName, props, ... }`.
impl Serialize for Element {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("type", "element")?;
        map.serialize_entry("typeName", Into::<&'static str>::into(self.component))?;
        map.serialize_entry("props", &self.props)?;
        map.serialize_entry("partial", &self.partial)?;
        map.serialize_entry("hasDynamicProps", &self.has_dynamic_props)?;

        if let Some(id) = &self.component_id {
            map.serialize_entry("componentId", id)?;
        }

        if let Some(id) = &self.statement_id {
            map.serialize_entry("statementId", id)?;
        }

        map.end()
    }
}
