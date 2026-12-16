//! Materialization: references resolved, component arguments named and
//! checked, literals turned into values, and runtime expressions kept as
//! expressions for evaluation.

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};

use crate::StatementId;
use crate::ast::{Call, Node, RuntimeRefKind};
use crate::schema::{Builtin, CallKind, Component, is_reserved};
use crate::validate::{Issue, Report};
use crate::value::{Element, Value};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mode {
    Value,
    Expr,
}

/// The state of one materialization pass over a block's statements.
pub(crate) struct Materializer<'a> {
    pub syms: &'a IndexMap<String, Node>,
    pub report: Report,
    pub unresolved: Vec<String>,
    /// Value statements nothing has referred to yet.
    pub unreached: IndexSet<String>,
    visited: HashSet<String>,
    values: HashMap<String, Value>,
    exprs: HashMap<String, Node>,
}

impl<'a> Materializer<'a> {
    pub(crate) fn new(
        syms: &'a IndexMap<String, Node>,
        report: Report,
        unreached: IndexSet<String>,
    ) -> Self {
        Self {
            syms,
            report,
            unresolved: Vec::new(),
            unreached,
            visited: HashSet::new(),
            values: HashMap::new(),
            exprs: HashMap::new(),
        }
    }

    /// Runs `f` with problems naming the statement `id`.
    pub(crate) fn within<T>(&mut self, id: &str, f: impl FnOnce(&mut Self) -> T) -> T {
        let previous = self.report.statement.replace(id.to_owned());
        let result = f(self);
        self.report.statement = previous;
        result
    }

    /// A statement's value, materialized once per pass. A result that met
    /// an unresolved or cyclic reference depends on the path to it, so it is
    /// not kept.
    fn resolve(&mut self, name: &str, mode: Mode) -> Resolved {
        let syms = self.syms;
        let Some(target) = syms.get(name).filter(|_| !self.visited.contains(name)) else {
            self.unresolved.push(name.to_owned());
            return match mode {
                Mode::Value => Resolved::Value(Value::Null),
                Mode::Expr => Resolved::Expr(Node::Placeholder(name.to_owned())),
            };
        };

        self.unreached.shift_remove(name);

        if let Node::Call(call) = target
            && is_reserved(&call.name)
        {
            let kind = if call.name == "Mutation" {
                RuntimeRefKind::Mutation
            } else {
                RuntimeRefKind::Query
            };
            let node = Node::RuntimeRef {
                name: name.to_owned(),
                kind,
            };
            return match mode {
                Mode::Value => Resolved::Value(Value::Expr(Box::new(node))),
                Mode::Expr => Resolved::Expr(node),
            };
        }

        match mode {
            Mode::Value if let Some(value) = self.values.get(name) => {
                return Resolved::Value(value.clone());
            }
            Mode::Expr if let Some(node) = self.exprs.get(name) => {
                return Resolved::Expr(node.clone());
            }
            _ => {}
        }

        self.visited.insert(name.to_owned());

        let resolved = self.within(name, |this| {
            let before = this.unresolved.len();

            let resolved = match mode {
                Mode::Value => {
                    let mut value = this.value(target);
                    if let Value::Element(element) = &mut value {
                        tag_statement(element, name);
                    }
                    Resolved::Value(value)
                }
                Mode::Expr => Resolved::Expr(this.expr(target)),
            };

            if this.unresolved.len() == before {
                match &resolved {
                    Resolved::Value(value) => {
                        this.values.insert(name.to_owned(), value.clone());
                    }
                    Resolved::Expr(node) => {
                        this.exprs.insert(name.to_owned(), node.clone());
                    }
                }
            }

            resolved
        });

        self.visited.remove(name);
        resolved
    }

    fn resolve_value(&mut self, name: &str) -> Value {
        match self.resolve(name, Mode::Value) {
            Resolved::Value(value) => value,
            Resolved::Expr(node) => Value::Expr(Box::new(node)),
        }
    }

    fn resolve_expr(&mut self, name: &str) -> Node {
        match self.resolve(name, Mode::Expr) {
            Resolved::Expr(node) => node,
            Resolved::Value(_) => Node::Null,
        }
    }

    /// Normalizes a node for runtime evaluation: references resolved, and
    /// arguments named for components and built-ins.
    pub(crate) fn expr(&mut self, node: &Node) -> Node {
        self.expr_scoped(node, &HashSet::new())
    }

    fn expr_scoped(&mut self, node: &Node, scoped: &HashSet<String>) -> Node {
        match node {
            Node::Ref(name) if scoped.contains(name) => node.clone(),
            Node::Ref(name) => self.resolve_expr(name),
            Node::Call(call) => self.expr_call(call, scoped),
            Node::Array(items) => Node::Array(
                items
                    .iter()
                    .map(|item| self.expr_scoped(item, scoped))
                    .collect(),
            ),
            Node::Object(entries) => Node::Object(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), self.expr_scoped(value, scoped)))
                    .collect(),
            ),
            Node::Binary { op, left, right } => Node::Binary {
                op: *op,
                left: Box::new(self.expr_scoped(left, scoped)),
                right: Box::new(self.expr_scoped(right, scoped)),
            },
            Node::Unary { op, operand } => Node::Unary {
                op: *op,
                operand: Box::new(self.expr_scoped(operand, scoped)),
            },
            Node::Ternary {
                cond,
                then,
                otherwise,
            } => Node::Ternary {
                cond: Box::new(self.expr_scoped(cond, scoped)),
                then: Box::new(self.expr_scoped(then, scoped)),
                otherwise: Box::new(self.expr_scoped(otherwise, scoped)),
            },
            Node::Member { object, field } => Node::Member {
                object: Box::new(self.expr_scoped(object, scoped)),
                field: field.clone(),
            },
            Node::Index { object, index } => Node::Index {
                object: Box::new(self.expr_scoped(object, scoped)),
                index: Box::new(self.expr_scoped(index, scoped)),
            },
            Node::Assign { target, value } => Node::Assign {
                target: target.clone(),
                value: Box::new(self.expr_scoped(value, scoped)),
            },
            _ => node.clone(),
        }
    }

    fn expr_call(&mut self, call: &Call, scoped: &HashSet<String>) -> Node {
        let runtime = is_runtime_call(&call.name);

        if call.at && !runtime {
            self.report.push(&call.name, "", Issue::UnknownFunction);
            return Node::Null;
        }

        if let Some(node) = self.each(call, scoped) {
            return node;
        }

        if runtime {
            return self.runtime_call(call, |this, arg| this.expr_scoped(arg, scoped));
        }

        let args: Vec<Node> = call
            .args
            .iter()
            .map(|arg| self.expr_scoped(arg, scoped))
            .collect();

        let Ok(component) = call.name.parse::<Component>() else {
            self.report.push(&call.name, "", Issue::UnknownComponent);
            return Node::Call(Call {
                args,
                ..call.clone()
            });
        };

        let mapped = component
            .params()
            .iter()
            .zip(&args)
            .map(|(param, arg)| (param.name, arg.clone()))
            .collect();
        Node::Call(Call {
            args,
            mapped: Some(mapped),
            ..call.clone()
        })
    }

    /// `@Each(list, "x", template)`: the template is materialized with `x`
    /// in scope, so it is not taken for a statement.
    fn each(&mut self, call: &Call, scoped: &HashSet<String>) -> Option<Node> {
        let builtin = Builtin::find(&call.name)?;

        if builtin.kind() != CallKind::Function || !builtin.lazy() || call.args.len() < 3 {
            return None;
        }

        let var = match &call.args[1] {
            Node::Ref(name) | Node::Str(name) => name.clone(),
            _ => return None,
        };

        let mut inner = scoped.clone();
        inner.insert(var);
        let args = call
            .args
            .iter()
            .enumerate()
            .map(|(at, arg)| {
                if at == 1 {
                    arg.clone()
                } else {
                    self.expr_scoped(arg, &inner)
                }
            })
            .collect();
        Some(Node::Call(Call {
            args,
            ..call.clone()
        }))
    }

    /// A built-in call or an inline `Query`, kept as an expression; an eager
    /// built-in gets its arguments by name.
    fn runtime_call(&mut self, call: &Call, mut arg: impl FnMut(&mut Self, &Node) -> Node) -> Node {
        let args: Vec<Node> = call.args.iter().map(|node| arg(self, node)).collect();

        let mapped = match Builtin::find(&call.name) {
            Some(builtin) if !builtin.lazy() => Some(
                builtin
                    .params()
                    .iter()
                    .copied()
                    .zip(args.iter().cloned())
                    .collect(),
            ),
            _ => None,
        };

        Node::Call(Call {
            args,
            mapped,
            ..call.clone()
        })
    }

    /// Materializes a node into a value: elements for components, plain
    /// values for literals, and expressions for anything evaluated later.
    pub(crate) fn value(&mut self, node: &Node) -> Value {
        match node {
            Node::Ref(name) => self.resolve_value(name),
            Node::Str(text) => Value::Str(text.clone()),
            Node::Num(n) => Value::Num(*n),
            Node::Bool(b) => Value::Bool(*b),
            Node::Null | Node::Placeholder(_) => Value::Null,
            Node::Array(items) => {
                let mut values = Vec::new();

                for item in items {
                    if let Node::Placeholder(_) = item {
                        continue;
                    }

                    let value = self.value(item);

                    // A dropped component or an unresolved reference leaves no hole.
                    if value.is_null() && matches!(item, Node::Call(_) | Node::Ref(_)) {
                        continue;
                    }

                    values.push(value);
                }

                Value::List(values)
            }
            Node::Object(entries) => {
                let mut object = IndexMap::new();

                for (key, value) in entries {
                    let value = self.value(value);
                    object.insert(key.clone(), value);
                }

                Value::Object(object)
            }
            Node::Call(call) => self.value_call(call),
            node if node.is_runtime() => Value::Expr(Box::new(self.expr(node))),
            node => Value::Expr(Box::new(node.clone())),
        }
    }

    fn value_call(&mut self, call: &Call) -> Value {
        let name = call.name.as_str();
        let runtime = is_runtime_call(name);

        if call.at && !runtime {
            self.report.push(name, "", Issue::UnknownFunction);
            return Value::Null;
        }

        if is_reserved(name) {
            self.report.push(name, "", Issue::InlineReserved);
            return Value::Null;
        }

        if runtime {
            let node = match self.each(call, &HashSet::new()) {
                Some(node) => node,
                None => self.runtime_call(call, |this, arg| this.expr(arg)),
            };
            return Value::Expr(Box::new(node));
        }

        let Ok(component) = name.parse::<Component>() else {
            self.report.push(name, "", Issue::UnknownComponent);
            return Value::Null;
        };

        let params = component.params();
        let mut props: IndexMap<&'static str, Value> = IndexMap::new();
        let mut drop = false;

        for (param, arg) in params.iter().zip(&call.args) {
            let value = self.value(arg);
            props.insert(param.name, value.clone());

            match self
                .report
                .check(value, param.shape, name, &format!("/{}", param.name))
            {
                Some(value) => {
                    props.insert(param.name, value);
                }
                None if param.required => drop = true,
                None => {
                    props.shift_remove(param.name);
                }
            }
        }

        if call.args.len() > params.len() {
            self.report.push(
                name,
                "",
                Issue::ExcessArgs {
                    declared: params.len(),
                    got: call.args.len(),
                },
            );
        }

        let missing: Vec<_> = params
            .iter()
            .filter(|param| param.required && props.get(param.name).is_none_or(Value::is_null))
            .collect();

        if !missing.is_empty() {
            for param in missing {
                let signature = component.error_signature();
                let issue = if props.contains_key(param.name) {
                    Issue::NullRequired { signature }
                } else {
                    Issue::MissingRequired { signature }
                };
                self.report.push(name, &format!("/{}", param.name), issue);
            }
            return Value::Null;
        }

        if drop {
            return Value::Null;
        }

        let has_dynamic_props = props.values().any(Value::is_dynamic);
        Value::Element(Box::new(Element {
            component,
            props,
            partial: self.report.partial,
            has_dynamic_props,
            component_id: call.component_id.clone(),
            statement_id: None,
        }))
    }
}

enum Resolved {
    Value(Value),
    Expr(Node),
}

/// Built-ins and reserved calls stay expressions for the runtime.
fn is_runtime_call(name: &str) -> bool {
    Builtin::find(name).is_some() || is_reserved(name)
}

/// Tags an element with the statement it is the value of. One already
/// tagged with another statement was reached through an alias (`b = a`)
/// and takes the alias's name.
pub(crate) fn tag_statement(element: &mut Element, id: &str) {
    element.statement_id = Some(StatementId::from(id));
}
