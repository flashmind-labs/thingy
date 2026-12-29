//! The expression tree a statement parses to, with what checking it needs:
//! operators and the names of members and keys are left out.

/// One node of an expression.
#[derive(Debug, Clone)]
pub(crate) enum Node {
    /// A call: a component, a built-in (`@Count`), an action step or `Action`.
    Call(Call),
    /// A name that refers to another statement, or to an `@Each` item.
    Ref(String),
    /// A reference to a `Query` statement, whose result is read at runtime.
    Query(String),
    /// Anything else that only has a value at runtime, such as a
    /// `$variable` or an operator, by its operands.
    Runtime(Vec<Node>),
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Array(Vec<Node>),
    /// An object literal.
    Object(Vec<(String, Node)>),
}

/// A call with its arguments.
#[derive(Debug, Clone)]
pub(crate) struct Call {
    pub name: String,
    pub args: Vec<Node>,
    /// Written with `@` and not a built-in, so it is an unknown function.
    pub at: bool,
}

impl Node {
    /// Visits this node and every node under it, parents first.
    pub(crate) fn walk(&self, visit: &mut impl FnMut(&Node)) {
        visit(self);

        match self {
            Node::Call(Call { args: nodes, .. }) | Node::Runtime(nodes) | Node::Array(nodes) => {
                nodes.iter().for_each(|node| node.walk(visit));
            }
            Node::Object(fields) => fields.iter().for_each(|(_, node)| node.walk(visit)),
            _ => {}
        }
    }
}
