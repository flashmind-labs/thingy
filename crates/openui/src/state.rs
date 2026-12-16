//! A block's state at runtime: its variables and its queries' results, and
//! what running an action does to them.

use indexmap::IndexMap;
use serde::Serialize;

use crate::action::{ActionPlan, ActionStep};
use crate::ast::RuntimeRefKind;
use crate::eval::{EnteredScope, Scope, eval, evaluate_element};
use crate::parser::ParseResult;
use crate::value::{Binding, Element, Value};

/// The variables of one block, and what its queries read as. Nothing runs
/// queries here, so a query reads as its defaults.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    values: IndexMap<String, Value>,
    declared: IndexMap<String, Value>,
    queries: IndexMap<String, Value>,
}

/// What an action asks of the host, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum HostAction {
    /// Send this message as the user's next one, with what the button passes along.
    ToAssistant {
        message: String,
        context: Option<Value>,
    },
    OpenUrl {
        url: String,
    },
    /// Fetch a query again or fire a mutation.
    Run {
        statement_id: String,
        kind: RuntimeRefKind,
    },
    /// A data step written into `Action([...])`, for the host to read.
    Data(IndexMap<String, Value>),
}

/// The evaluated tree of a block.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Evaluated {
    pub root: Option<Element>,
    pub errors: Vec<RuntimeError>,
}

/// A problem evaluating a block.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeError {
    /// The entry expression picked no component.
    NoRoot,
}

impl Serialize for RuntimeError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(4))?;
        map.serialize_entry("source", "runtime")?;
        map.serialize_entry("code", "no-root")?;
        map.serialize_entry("statementId", "root")?;
        map.serialize_entry("message", "root does not evaluate to a component")?;
        map.end()
    }
}

impl State {
    /// The state a parse declares: variables at their declared values, and
    /// queries at their defaults.
    pub fn new(result: &ParseResult) -> Self {
        let mut state = Self::default();
        state.update(result);
        state
    }

    /// Takes in a new parse of the same block, as it streams on: new
    /// variables start at their declared values, and ones never changed
    /// follow their declaration; values the user changed are kept.
    pub fn update(&mut self, result: &ParseResult) {
        for (name, value) in &result.state_declarations {
            let pristine = self
                .values
                .get(name)
                .is_none_or(|current| self.declared.get(name) == Some(current));

            if pristine {
                self.values.insert(name.clone(), value.clone());
            }
        }

        self.declared = result.state_declarations.clone();
        self.queries.clear();

        for query in &result.query_statements {
            let defaults = query
                .defaults
                .as_ref()
                .map_or(Value::Null, |node| eval(node, &*self, false));
            self.queries
                .insert(query.statement_id.to_string(), defaults);
        }
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    pub fn set(&mut self, name: &str, value: Value) {
        self.values.insert(name.to_owned(), value);
    }

    /// Writes what was entered in a bound field to its variable.
    pub fn write(&mut self, binding: &Binding, entered: &Value) {
        let value = eval(
            &binding.expr,
            &EnteredScope {
                parent: &*self,
                value: entered,
            },
            false,
        );
        self.set(&binding.target, value);
    }

    /// The block's tree with its props evaluated against this state.
    pub fn evaluate(&self, result: &ParseResult) -> Evaluated {
        if let Some(root) = &result.root {
            return Evaluated {
                root: Some(evaluate_element(root, self)),
                errors: Vec::new(),
            };
        }

        let Some(expression) = &result.root_expression else {
            return Evaluated {
                root: None,
                errors: Vec::new(),
            };
        };

        match eval(expression, self, true) {
            Value::Element(element) => Evaluated {
                root: Some(evaluate_element(&element, self)),
                errors: Vec::new(),
            },
            _ => Evaluated {
                root: None,
                errors: vec![RuntimeError::NoRoot],
            },
        }
    }

    /// Runs an action's steps in order: state steps change this state, the
    /// rest are returned for the host. A `@Set` value is read when it runs.
    pub fn run(&mut self, plan: &ActionPlan) -> Vec<HostAction> {
        let mut host = Vec::new();

        for step in &plan.steps {
            match step {
                ActionStep::Set { target, value } => {
                    let value = eval(value, &*self, false);
                    self.set(target, value);
                }
                ActionStep::Reset { targets } => {
                    for target in targets {
                        let value = self.declared.get(target).cloned().unwrap_or_default();
                        self.set(target, value);
                    }
                }
                ActionStep::ToAssistant { message, context } => {
                    host.push(HostAction::ToAssistant {
                        message: message.clone(),
                        context: context.clone(),
                    })
                }
                ActionStep::OpenUrl { url } => host.push(HostAction::OpenUrl { url: url.clone() }),
                ActionStep::Run { statement_id, kind } => host.push(HostAction::Run {
                    statement_id: statement_id.clone(),
                    kind: *kind,
                }),
                ActionStep::Data(entries) => host.push(HostAction::Data(entries.clone())),
            }
        }

        host
    }
}

impl Scope for State {
    fn state(&self, name: &str) -> Value {
        self.values.get(name).cloned().unwrap_or_default()
    }

    fn resolve(&self, name: &str) -> Value {
        self.queries.get(name).cloned().unwrap_or_default()
    }
}
