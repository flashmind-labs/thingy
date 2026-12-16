//! The expression tree a statement parses to, kept as is for whatever is
//! evaluated at runtime: state, operators, built-in calls and actions.

use indexmap::IndexMap;
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use strum::{AsRefStr, Display, EnumString, IntoStaticStr};

/// One node of an expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// A call: a component, a built-in (`@Count`), an action step or `Action`.
    Call(Call),
    /// A name that refers to another statement, or to an `@Each` item.
    Ref(String),
    /// A `$variable`, named with its `$`.
    StateRef(String),
    /// A reference to a `Query` or `Mutation` statement, read at runtime.
    RuntimeRef {
        name: String,
        kind: RuntimeRefKind,
    },
    Binary {
        op: BinaryOp,
        left: Box<Node>,
        right: Box<Node>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Node>,
    },
    Ternary {
        cond: Box<Node>,
        then: Box<Node>,
        otherwise: Box<Node>,
    },
    Member {
        object: Box<Node>,
        field: String,
    },
    Index {
        object: Box<Node>,
        index: Box<Node>,
    },
    /// `$name = value` inside an expression.
    Assign {
        target: String,
        value: Box<Node>,
    },
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
    /// A reference that did not resolve yet, such as a statement still streaming in.
    Placeholder(String),
}

/// A call with its arguments as written, and once materialized, its
/// arguments by parameter name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Call {
    pub name: String,
    pub args: Vec<Node>,
    pub mapped: Option<IndexMap<&'static str, Node>>,
    /// Written with `@` and not a built-in, so it is an unknown function.
    pub at: bool,
    /// Where the component call sits in its statement: `id`, or `id.n`.
    pub component_id: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, AsRefStr, IntoStaticStr, Display, EnumString,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum RuntimeRefKind {
    Query,
    Mutation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, AsRefStr, IntoStaticStr, Display, EnumString)]
pub enum BinaryOp {
    #[strum(serialize = "+")]
    Add,
    #[strum(serialize = "-")]
    Sub,
    #[strum(serialize = "*")]
    Mul,
    #[strum(serialize = "/")]
    Div,
    #[strum(serialize = "%")]
    Rem,
    #[strum(serialize = "==")]
    Eq,
    #[strum(serialize = "!=")]
    Ne,
    #[strum(serialize = ">")]
    Gt,
    #[strum(serialize = "<")]
    Lt,
    #[strum(serialize = ">=")]
    Ge,
    #[strum(serialize = "<=")]
    Le,
    #[strum(serialize = "&&")]
    And,
    #[strum(serialize = "||")]
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, AsRefStr, IntoStaticStr, Display, EnumString)]
pub enum UnaryOp {
    #[strum(serialize = "!")]
    Not,
    #[strum(serialize = "-")]
    Neg,
}

impl Node {
    /// Visits this node and every node under it, parents first.
    pub fn walk(&self, visit: &mut impl FnMut(&Node)) {
        visit(self);

        match self {
            Node::Call(call) => {
                call.args.iter().for_each(|arg| arg.walk(visit));
                call.mapped
                    .iter()
                    .flat_map(|mapped| mapped.values())
                    .for_each(|arg| arg.walk(visit));
            }
            Node::Array(items) => items.iter().for_each(|item| item.walk(visit)),
            Node::Object(entries) => entries.iter().for_each(|(_, value)| value.walk(visit)),
            Node::Binary { left, right, .. } => {
                left.walk(visit);
                right.walk(visit);
            }
            Node::Unary { operand, .. } => operand.walk(visit),
            Node::Ternary {
                cond,
                then,
                otherwise,
            } => {
                cond.walk(visit);
                then.walk(visit);
                otherwise.walk(visit);
            }
            Node::Member { object, .. } => object.walk(visit),
            Node::Index { object, index } => {
                object.walk(visit);
                index.walk(visit);
            }
            Node::Assign { value, .. } => value.walk(visit),
            _ => {}
        }
    }

    /// Visits this node and every node under it mutably, parents first, in
    /// the order of [`Node::walk`].
    pub(crate) fn walk_mut(&mut self, visit: &mut impl FnMut(&mut Node)) {
        visit(self);

        match self {
            Node::Call(call) => {
                call.args.iter_mut().for_each(|arg| arg.walk_mut(visit));
                call.mapped
                    .iter_mut()
                    .flat_map(|mapped| mapped.values_mut())
                    .for_each(|arg| arg.walk_mut(visit));
            }
            Node::Array(items) => items.iter_mut().for_each(|item| item.walk_mut(visit)),
            Node::Object(entries) => entries
                .iter_mut()
                .for_each(|(_, value)| value.walk_mut(visit)),
            Node::Binary { left, right, .. } => {
                left.walk_mut(visit);
                right.walk_mut(visit);
            }
            Node::Unary { operand, .. } => operand.walk_mut(visit),
            Node::Ternary {
                cond,
                then,
                otherwise,
            } => {
                cond.walk_mut(visit);
                then.walk_mut(visit);
                otherwise.walk_mut(visit);
            }
            Node::Member { object, .. } => object.walk_mut(visit),
            Node::Index { object, index } => {
                object.walk_mut(visit);
                index.walk_mut(visit);
            }
            Node::Assign { value, .. } => value.walk_mut(visit),
            _ => {}
        }
    }

    /// True for any node that only runtime evaluation can resolve.
    pub(crate) fn is_runtime(&self) -> bool {
        matches!(
            self,
            Node::StateRef(_)
                | Node::RuntimeRef { .. }
                | Node::Binary { .. }
                | Node::Unary { .. }
                | Node::Ternary { .. }
                | Node::Member { .. }
                | Node::Index { .. }
                | Node::Assign { .. }
        )
    }

    /// The node's kind as the JS tree names it (`k`).
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Node::Call(_) => "Comp",
            Node::Ref(_) => "Ref",
            Node::StateRef(_) => "StateRef",
            Node::RuntimeRef { .. } => "RuntimeRef",
            Node::Binary { .. } => "BinOp",
            Node::Unary { .. } => "UnaryOp",
            Node::Ternary { .. } => "Ternary",
            Node::Member { .. } => "Member",
            Node::Index { .. } => "Index",
            Node::Assign { .. } => "Assign",
            Node::Str(_) => "Str",
            Node::Num(_) => "Num",
            Node::Bool(_) => "Bool",
            Node::Null => "Null",
            Node::Array(_) => "Arr",
            Node::Object(_) => "Obj",
            Node::Placeholder(_) => "Ph",
        }
    }
}

/// A number the way JSON from the JS runtime writes it: whole numbers without
/// a fraction, and NaN or infinity as null.
pub(crate) struct JsNumber(pub f64);

impl Serialize for JsNumber {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let n = self.0;

        if !n.is_finite() {
            return serializer.serialize_none();
        }

        // 2^53: whole numbers below it are exact in both an f64 and an i64.
        if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a whole number below 2^53 converts exactly"
            )]
            return serializer.serialize_i64(n as i64);
        }

        serializer.serialize_f64(n)
    }
}

/// Entries serialized as `[[key, value], ...]`, the way the JS tree holds an object literal.
struct Entries<'a>(&'a [(String, Node)]);

impl Serialize for Entries<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;

        for (key, value) in self.0 {
            seq.serialize_element(&(key, value))?;
        }

        seq.end()
    }
}

/// The JSON shape of the JS runtime's tree (`{ k: "Comp", ... }`), so a
/// tree can be compared with one the JS parser made.
impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("k", self.kind())?;

        match self {
            Node::Call(call) => {
                map.serialize_entry("name", &call.name)?;
                map.serialize_entry("args", &call.args)?;

                if let Some(mapped) = &call.mapped {
                    map.serialize_entry("mappedProps", mapped)?;
                }

                if call.at {
                    map.serialize_entry("fn", &true)?;
                }

                if let Some(id) = &call.component_id {
                    map.serialize_entry("componentId", id)?;
                }
            }
            Node::Ref(name) | Node::StateRef(name) | Node::Placeholder(name) => {
                map.serialize_entry("n", name)?
            }
            Node::RuntimeRef { name, kind } => {
                map.serialize_entry("n", name)?;
                map.serialize_entry("refType", kind)?;
            }
            Node::Binary { op, left, right } => {
                map.serialize_entry("op", op.as_ref())?;
                map.serialize_entry("left", left)?;
                map.serialize_entry("right", right)?;
            }
            Node::Unary { op, operand } => {
                map.serialize_entry("op", op.as_ref())?;
                map.serialize_entry("operand", operand)?;
            }
            Node::Ternary {
                cond,
                then,
                otherwise,
            } => {
                map.serialize_entry("cond", cond)?;
                map.serialize_entry("then", then)?;
                map.serialize_entry("else", otherwise)?;
            }
            Node::Member { object, field } => {
                map.serialize_entry("obj", object)?;
                map.serialize_entry("field", field)?;
            }
            Node::Index { object, index } => {
                map.serialize_entry("obj", object)?;
                map.serialize_entry("index", index)?;
            }
            Node::Assign { target, value } => {
                map.serialize_entry("target", target)?;
                map.serialize_entry("value", value)?;
            }
            Node::Str(text) => map.serialize_entry("v", text)?,
            Node::Num(n) => map.serialize_entry("v", &JsNumber(*n))?,
            Node::Bool(b) => map.serialize_entry("v", b)?,
            Node::Null => {}
            Node::Array(items) => map.serialize_entry("els", items)?,
            Node::Object(entries) => map.serialize_entry("entries", &Entries(entries))?,
        }

        map.end()
    }
}
