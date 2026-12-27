//! The parser: a block's statements, the entry picked and its tree
//! materialized, with every problem found on the way.

use indexmap::{IndexMap, IndexSet};

use crate::ast::Node;
use crate::expr::parse_expression;
use crate::lexer::tokenize;
use crate::materialize::Materializer;
use crate::schema::{ROOT_COMPONENT, is_builtin, is_reserved};
use crate::source::{auto_close, preprocess, split};
use crate::validate::Report;
use crate::value::Value;

/// What checking a block finds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parsed {
    /// Whether there is anything to draw: a component, or an expression
    /// that picks one at runtime, such as `$big ? Card(...) : Text(...)`.
    pub has_root: bool,
    /// The block was cut off: strings or brackets were closed to parse it.
    pub incomplete: bool,
    /// References to statements that do not exist, or that loop.
    pub unresolved: Vec<String>,
    pub errors: Vec<String>,
}

/// Parses a block. Text cut off mid-statement parses too, marked incomplete.
pub fn parse(input: &str) -> Parsed {
    let text = preprocess(input);

    if text.is_empty() {
        return Parsed {
            incomplete: true,
            ..Parsed::default()
        };
    }

    let (text, incomplete) = auto_close(&text);
    let mut statements = IndexMap::new();

    for raw in split(&tokenize(&text)) {
        statements.insert(raw.id, parse_expression(&raw.tokens));
    }

    if statements.is_empty() {
        return Parsed {
            incomplete,
            ..Parsed::default()
        };
    }

    let entry = if statements.contains_key("root") {
        Some("root")
    } else {
        fallback_entry(&statements)
    };
    let mut m = Materializer::new(
        &statements,
        Report {
            errors: Vec::new(),
            partial: incomplete,
        },
    );

    let drawn = entry.map(|id| m.value(&statements[id]));
    let has_component = matches!(drawn, Some(Value::Element(_)));
    let has_root = match &drawn {
        Some(Value::Expr(node)) => contains_component(node),
        _ => has_component,
    };

    check_runtime(&statements, &mut m);

    match entry {
        Some(id) if !has_root && !resolves_to_component(&statements[id], &statements) => {
            m.report.push("root does not evaluate to a component");
        }
        Some("root") => {}
        Some(_) if has_component => m.report.push(format!(
            "No root statement. Rendering the first statement that calls the root component {ROOT_COMPONENT}"
        )),
        _ => m.report.push(format!(
            "No root statement, and no statement calls the root component {ROOT_COMPONENT}"
        )),
    }

    Parsed {
        has_root,
        incomplete,
        unresolved: m.unresolved,
        errors: m.report.errors,
    }
}

fn is_component_call(node: &Node) -> bool {
    matches!(node, Node::Call(call) if !call.at && !is_builtin(&call.name) && !is_reserved(&call.name))
}

/// The statement drawn without a `root`: the first that calls the root component.
fn fallback_entry(statements: &IndexMap<String, Node>) -> Option<&str> {
    statements
        .iter()
        .find(|(id, node)| {
            !id.starts_with('$')
                && matches!(node, Node::Call(call) if !call.at && call.name == ROOT_COMPONENT.as_ref())
        })
        .map(|(id, _)| id.as_str())
}

/// Follows references to the entry's value: a component call there that did
/// not draw was dropped by its checks.
fn resolves_to_component(node: &Node, statements: &IndexMap<String, Node>) -> bool {
    let mut seen = IndexSet::new();
    let mut node = Some(node);

    while let Some(Node::Ref(name)) = node {
        if !seen.insert(name) {
            break;
        }
        node = statements.get(name);
    }

    node.is_some_and(is_component_call)
}

fn contains_component(node: &Node) -> bool {
    let mut found = false;
    node.walk(&mut |node| found |= is_component_call(node));
    found
}

/// Checks the statements only read at runtime: variables, queries and mutations.
fn check_runtime(statements: &IndexMap<String, Node>, m: &mut Materializer<'_>) {
    // The queries whose results each query reads.
    let mut queries: IndexMap<&str, IndexSet<String>> = IndexMap::new();

    for (id, node) in statements {
        match node {
            Node::Call(call) if is_reserved(&call.name) => {
                let args: Vec<Node> = call.args.iter().map(|arg| m.expr(arg)).collect();

                if call.name != "Query" {
                    continue;
                }

                let mut reads = IndexSet::new();

                // The tool and its arguments; the rest does not hold it back.
                for arg in args.iter().take(2) {
                    arg.walk(&mut |node| {
                        if let Node::Query(name) = node {
                            reads.insert(name.clone());
                        }
                    });
                }

                queries.insert(id, reads);
            }
            node if id.starts_with('$') => {
                m.value(node);
            }
            _ => {}
        }
    }

    for cycle in query_cycles(&queries) {
        m.report.push(format!(
            "Queries {} read each other's results, so none of them can run first. They do not run",
            cycle.join(", ")
        ));
    }
}

/// Loops of queries that read each other's results, each in statement order.
fn query_cycles<'q>(queries: &'q IndexMap<&'q str, IndexSet<String>>) -> Vec<Vec<&'q str>> {
    fn visit<'q>(
        id: &'q str,
        queries: &'q IndexMap<&'q str, IndexSet<String>>,
        path: &mut Vec<&'q str>,
        done: &mut IndexSet<&'q str>,
        cycles: &mut Vec<Vec<&'q str>>,
    ) {
        path.push(id);

        for read in queries.get(id).into_iter().flatten() {
            if let Some(at) = path.iter().position(|step| step == read) {
                let mut cycle = path[at..].to_vec();
                cycle.sort_by_key(|step| queries.get_index_of(step));
                cycles.push(cycle);
            } else if !done.contains(read.as_str()) {
                visit(read, queries, path, done, cycles);
            }
        }

        path.pop();
        done.insert(id);
    }

    let mut done = IndexSet::new();
    let mut cycles = Vec::new();

    for id in queries.keys() {
        if !done.contains(id) {
            visit(id, queries, &mut Vec::new(), &mut done, &mut cycles);
        }
    }

    cycles
}
