//! OpenUI Lang, the language of the `openui` blocks in the assistant's
//! replies, ported from `@openuidev/lang-core` 1.3.0 with Thingy's
//! component library. [`parse`] reads a block, [`StreamParser`] reads one
//! as it streams in, and [`State`] evaluates its tree and runs its actions.
//!
//! ```
//! use thingy_openui::{Component, State, parse};
//!
//! let result = parse("root = Stack([Text(\"Hi \" + $name)])\n$name = \"Ada\"");
//! let tree = State::new(&result).evaluate(&result);
//! let root = tree.root.expect("a root");
//! assert_eq!(root.component, Component::Stack);
//! ```

mod action;
mod ast;
mod eval;
mod expr;
mod lexer;
mod materialize;
mod parser;
mod schema;
mod source;
mod state;
mod validate;
mod value;

use std::fmt;

use serde::Serialize;

pub use action::{ActionPlan, ActionStep, ButtonAction};
pub use ast::{BinaryOp, Call, Node, RuntimeRefKind, UnaryOp};
pub use eval::{Scope, evaluate, evaluate_element};
pub use parser::{Meta, MutationStatement, ParseResult, QueryStatement, StreamParser, parse};
pub use schema::{Component, Param, ROOT_COMPONENT, Shape, TONES};
pub use state::{Evaluated, HostAction, RuntimeError, State};
pub use validate::{ErrorCode, Severity, ValidationError};
pub use value::{Binding, Element, Value, js_number_to_string};

/// The name of a statement in a block (`name = ...`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct StatementId(String);

impl From<&str> for StatementId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

impl From<String> for StatementId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl AsRef<str> for StatementId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StatementId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
