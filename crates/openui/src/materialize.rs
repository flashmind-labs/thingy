//! Materialization: references resolved, component arguments checked,
//! literals turned into values, and runtime expressions kept as expressions.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use crate::ast::{Call, Node};
use crate::schema::{Component, is_builtin, is_reserved};
use crate::validate::Report;
use crate::value::Value;

/// The state of one materialization pass over a block's statements.
pub(crate) struct Materializer<'a> {
    syms: &'a IndexMap<String, Node>,
    pub report: Report,
    pub unresolved: Vec<String>,
    /// The statements being resolved, so one that refers to itself ends.
    visited: HashSet<String>,
    values: HashMap<String, Value>,
    exprs: HashMap<String, Node>,
}

impl<'a> Materializer<'a> {
    pub(crate) fn new(syms: &'a IndexMap<String, Node>, report: Report) -> Self {
        Self {
            syms,
            report,
            unresolved: Vec::new(),
            visited: HashSet::new(),
            values: HashMap::new(),
            exprs: HashMap::new(),
        }
    }

    /// Materializes the statement `name` with `make`, once per pass: `kept`
    /// picks the results of its kind. A result that met an unresolved or
    /// cyclic reference depends on the path to it, so it is not kept.
    fn resolve<T: Clone>(
        &mut self,
        name: &str,
        runtime: impl FnOnce(Node) -> T,
        kept: impl Fn(&mut Self) -> &mut HashMap<String, T>,
        make: impl FnOnce(&mut Self, &Node) -> T,
    ) -> Option<T> {
        let syms = self.syms;
        let Some(target) = syms.get(name).filter(|_| !self.visited.contains(name)) else {
            self.unresolved.push(name.to_owned());
            return None;
        };

        if let Node::Call(call) = target
            && is_reserved(&call.name)
        {
            return Some(runtime(match call.name.as_str() {
                "Query" => Node::Query(name.to_owned()),
                _ => Node::Runtime(Vec::new()),
            }));
        }

        if let Some(made) = kept(self).get(name) {
            return Some(made.clone());
        }

        self.visited.insert(name.to_owned());
        let before = self.unresolved.len();
        let made = make(self, target);

        if self.unresolved.len() == before {
            kept(self).insert(name.to_owned(), made.clone());
        }

        self.visited.remove(name);
        Some(made)
    }

    /// A node with its references resolved, for what is read at runtime.
    pub(crate) fn expr(&mut self, node: &Node) -> Node {
        self.expr_scoped(node, &HashSet::new())
    }

    /// `scoped` holds the names of `@Each` items, which are no statements.
    fn expr_scoped(&mut self, node: &Node, scoped: &HashSet<String>) -> Node {
        let mut all = |nodes: &[Node]| -> Vec<Node> {
            nodes
                .iter()
                .map(|node| self.expr_scoped(node, scoped))
                .collect()
        };

        match node {
            Node::Runtime(operands) => Node::Runtime(all(operands)),
            Node::Array(items) => Node::Array(all(items)),
            Node::Object(fields) => Node::Object(
                fields
                    .iter()
                    .map(|(key, node)| (key.clone(), self.expr_scoped(node, scoped)))
                    .collect(),
            ),
            Node::Call(call) => self.expr_call(call, scoped),
            Node::Ref(name) if !scoped.contains(name) => self
                .resolve(name, |node| node, |this| &mut this.exprs, Self::expr)
                .unwrap_or(Node::Null),
            _ => node.clone(),
        }
    }

    fn expr_call(&mut self, call: &Call, scoped: &HashSet<String>) -> Node {
        let runtime = is_runtime_call(&call.name);

        if call.at && !runtime {
            self.unknown_function(&call.name);
            return Node::Null;
        }

        // `@Each(list, "x", template)`: `x` is no statement in it.
        let item = match call.args.as_slice() {
            [_, Node::Ref(name) | Node::Str(name), _, ..] if call.name == "Each" => Some(name),
            _ => None,
        };
        let mut inner = scoped.clone();
        inner.extend(item.cloned());

        let args = call
            .args
            .iter()
            .map(|arg| self.expr_scoped(arg, &inner))
            .collect();

        if !runtime && call.name.parse::<Component>().is_err() {
            self.report.unknown_component(&call.name);
        }

        Node::Call(Call {
            args,
            ..call.clone()
        })
    }

    /// Materializes a node into a value: elements for components, plain
    /// values for literals, and expressions for anything read at runtime.
    pub(crate) fn value(&mut self, node: &Node) -> Value {
        match node {
            Node::Ref(name) => self
                .resolve(name, Value::Expr, |this| &mut this.values, Self::value)
                .unwrap_or(Value::Null),
            Node::Str(text) => Value::Str(text.clone()),
            Node::Num(n) => Value::Num(*n),
            Node::Bool(b) => Value::Bool(*b),
            Node::Null => Value::Null,
            Node::Array(items) => {
                let mut values = Vec::new();

                for item in items {
                    let value = self.value(item);

                    // A dropped component or an unresolved reference leaves no hole.
                    if !value.is_null() || !matches!(item, Node::Call(_) | Node::Ref(_)) {
                        values.push(value);
                    }
                }

                Value::List(values)
            }
            Node::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(key, node)| (key.clone(), self.value(node)))
                    .collect(),
            ),
            Node::Call(call) => self.value_call(call),
            Node::Query(_) | Node::Runtime(_) => Value::Expr(self.expr(node)),
        }
    }

    fn value_call(&mut self, call: &Call) -> Value {
        let name = call.name.as_str();

        if is_reserved(name) {
            self.report.push(format!(
                "{name}() must be declared as a top-level statement, not used inline as a value"
            ));
            return Value::Null;
        }

        if call.at {
            self.unknown_function(name);
            return Value::Null;
        }

        if is_builtin(name) {
            return Value::Expr(self.expr_call(call, &HashSet::new()));
        }

        let Ok(component) = name.parse::<Component>() else {
            self.report.unknown_component(name);
            return Value::Null;
        };

        let params = component.params();
        // For each argument given, whether it is null.
        let mut nulls = Vec::new();
        let mut valid = true;

        for (param, arg) in params.iter().zip(&call.args) {
            let value = self.value(arg);
            let fits = self
                .report
                .check(&value, param.shape, &format!("/{}", param.name));
            valid &= fits || !param.required;
            nulls.push(value.is_null());
        }

        if call.args.len() > params.len() {
            self.report.push(format!(
                "{name} takes {} arg(s), got {} ({} excess dropped)",
                params.len(),
                call.args.len(),
                call.args.len() - params.len()
            ));
        }

        for (at, param) in params
            .iter()
            .enumerate()
            .filter(|(_, param)| param.required)
        {
            let signature = component.error_signature();
            let field = param.name;

            match nulls.get(at) {
                Some(false) => continue,
                Some(true) => self.report.push(format!(
                    "required field \"/{field}\" cannot be null \u{2014} signature: {signature}"
                )),
                None => self.report.push(format!(
                    "missing required field \"/{field}\" \u{2014} signature: {signature}"
                )),
            }

            valid = false;
        }

        if valid {
            Value::Element(component)
        } else {
            Value::Null
        }
    }

    fn unknown_function(&mut self, name: &str) {
        self.report.push(format!(
            "Unknown function \"@{name}\": not a built-in or action step. The call evaluates to null"
        ));
    }
}

/// Built-ins and reserved calls stay expressions for the runtime.
fn is_runtime_call(name: &str) -> bool {
    is_builtin(name) || is_reserved(name)
}
