//! The parser: statements classified, the entry picked, its tree
//! materialized, and state, queries and mutations collected. Also the
//! streaming parser, which keeps the statements a reply has finished.

use indexmap::{IndexMap, IndexSet};
use serde::Serialize;

use crate::StatementId;
use crate::ast::Node;
use crate::eval::{Scope, eval};
use crate::expr::parse_expression;
use crate::lexer::tokenize;
use crate::materialize::{Materializer, tag_statement};
use crate::schema::{Builtin, CallKind, ROOT_COMPONENT, is_reserved};
use crate::source::{RawStatement, auto_close, js_trim, preprocess, split};
use crate::validate::{Issue, NoRoot, Report, ValidationError};
use crate::value::{Element, Value};

/// What a block parses to.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseResult {
    /// The entry's tree, when it is a component.
    pub root: Option<Element>,
    /// The entry, when it is an expression that picks a component at
    /// runtime, such as `$big ? Card(...) : Text(...)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_expression: Option<Node>,
    pub meta: Meta,
    /// Each `$variable` with its declared value; one used but not declared is null.
    pub state_declarations: IndexMap<String, Value>,
    pub query_statements: Vec<QueryStatement>,
    pub mutation_statements: Vec<MutationStatement>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    /// The block was cut off: strings or brackets were closed to parse it.
    pub incomplete: bool,
    /// References to statements that do not exist (yet), or that loop.
    pub unresolved: Vec<String>,
    /// Statements nothing refers to, which are not drawn.
    pub orphaned: Vec<StatementId>,
    pub statement_count: usize,
    pub errors: Vec<ValidationError>,
}

/// `name = Query(tool, args, defaults, refresh)`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStatement {
    pub statement_id: StatementId,
    #[serde(rename = "toolAST")]
    pub tool: Option<Node>,
    #[serde(rename = "argsAST")]
    pub args: Option<Node>,
    /// What the query reads as until it has a result.
    #[serde(rename = "defaultsAST")]
    pub defaults: Option<Node>,
    #[serde(rename = "refreshAST")]
    pub refresh: Option<Node>,
    /// The variables its arguments read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deps: Option<Vec<String>>,
    /// The queries whose results it reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_for: Option<Vec<String>>,
    pub complete: bool,
}

/// `name = Mutation(tool, args)`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MutationStatement {
    pub statement_id: StatementId,
    #[serde(rename = "toolAST")]
    pub tool: Option<Node>,
    #[serde(rename = "argsAST")]
    pub args: Option<Node>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Value,
    State,
    Query,
    Mutation,
}

#[derive(Debug, Clone)]
struct Statement {
    kind: Kind,
    expr: Node,
}

impl Statement {
    fn new(raw: &RawStatement) -> Self {
        let expr = parse_expression(&raw.tokens);

        let kind = match &expr {
            Node::Call(call) if call.name == "Query" => Kind::Query,
            Node::Call(call) if call.name == "Mutation" => Kind::Mutation,
            _ if raw.state => Kind::State,
            _ => Kind::Value,
        };

        Self { kind, expr }
    }

    fn call_args(&self) -> &[Node] {
        match &self.expr {
            Node::Call(call) => &call.args,
            _ => &[],
        }
    }
}

impl ParseResult {
    fn empty(incomplete: bool) -> Self {
        Self {
            root: None,
            root_expression: None,
            meta: Meta {
                incomplete,
                unresolved: Vec::new(),
                orphaned: Vec::new(),
                statement_count: 0,
                errors: Vec::new(),
            },
            state_declarations: IndexMap::new(),
            query_statements: Vec::new(),
            mutation_statements: Vec::new(),
        }
    }

    /// Whether there is anything to draw.
    pub fn has_root(&self) -> bool {
        self.root.is_some() || self.root_expression.is_some()
    }
}

/// Parses a whole block in one pass. Text cut off mid-statement parses too,
/// marked incomplete.
pub fn parse(input: &str) -> ParseResult {
    let text = preprocess(input);

    if text.is_empty() {
        return ParseResult::empty(true);
    }

    let (text, incomplete) = auto_close(&text);
    let raws = split(&tokenize(&text));

    if raws.is_empty() {
        return ParseResult::empty(incomplete);
    }

    let mut statements = IndexMap::new();

    for raw in &raws {
        statements.insert(raw.id.clone(), Statement::new(raw));
    }

    let count = statements.len();
    build(statements, incomplete, count, None)
}

/// A `$name` still being typed at the end of a streaming block, and the
/// statements it appears in, which do not declare it yet.
struct PartialRef {
    name: String,
    statements: IndexSet<String>,
}

fn is_component_call(node: &Node) -> bool {
    matches!(node, Node::Call(call) if !call.at && Builtin::find(&call.name).is_none() && !is_reserved(&call.name))
}

/// Numbers the component calls of a statement: the statement's own call is
/// `id`, the ones nested in it `id.0`, `id.1`, ...
fn stamp(id: &str, expr: &mut Node) {
    let mut n = 0;
    let mut first = true;

    expr.walk_mut(&mut |node| {
        let top = std::mem::take(&mut first);

        if is_component_call(node)
            && let Node::Call(call) = node
        {
            call.component_id = Some(if top {
                id.to_owned()
            } else {
                n += 1;
                format!("{id}.{}", n - 1)
            });
        }
    });
}

fn build(
    mut statements: IndexMap<String, Statement>,
    incomplete: bool,
    count: usize,
    partial: Option<PartialRef>,
) -> ParseResult {
    let entry = pick_entry(&statements);

    for (id, statement) in &mut statements {
        stamp(id, &mut statement.expr);
    }

    let syms: IndexMap<String, Node> = statements
        .iter()
        .map(|(id, statement)| (id.clone(), statement.expr.clone()))
        .collect();
    let unreached = statements
        .iter()
        .filter(|(id, statement)| {
            entry.as_ref().is_none_or(|(entry, _)| entry != *id) && statement.kind == Kind::Value
        })
        .map(|(id, _)| id.clone())
        .collect();
    let entry_id = entry.as_ref().map(|(id, _)| id.clone());
    let report = Report {
        errors: Vec::new(),
        statement: entry_id.clone(),
        partial: incomplete,
    };
    let mut m = Materializer::new(&syms, report, unreached);

    let mut root = None;
    let mut root_expression = None;

    if let Some((id, _)) = &entry {
        match m.value(&syms[id]) {
            Value::Element(mut element) => {
                tag_statement(&mut element, id);
                root = Some(*element);
            }
            Value::Expr(node) if contains_component(&node) => root_expression = Some(*node),
            _ => {}
        }
    }

    let (state_declarations, query_statements, mutation_statements) =
        extract(&statements, &mut m, partial.as_ref());
    m.report.statement = entry_id;
    let component = ROOT_COMPONENT.as_ref();

    match &entry {
        None => m.report.push(component, "", Issue::NoRoot(NoRoot::Missing)),
        Some((id, _))
            if root.is_none()
                && root_expression.is_none()
                && !resolves_to_component(&syms[id], &syms) =>
        {
            m.report
                .push(component, "", Issue::NoRoot(NoRoot::NotComponent));
        }
        Some((_, true)) => {
            let reason = if root.is_some() {
                NoRoot::Fallback
            } else {
                NoRoot::Missing
            };
            m.report.push(component, "", Issue::NoRoot(reason));
        }
        Some(_) => {}
    }

    let orphaned = if entry.is_some() {
        m.unreached
            .iter()
            .map(|id| StatementId::from(id.as_str()))
            .collect()
    } else {
        Vec::new()
    };

    ParseResult {
        root,
        root_expression,
        meta: Meta {
            incomplete,
            unresolved: m.unresolved,
            orphaned,
            statement_count: count,
            errors: m.report.errors,
        },
        state_declarations,
        query_statements,
        mutation_statements,
    }
}

/// The entry: `root`, else the first statement that calls the root
/// component, marked as a fallback.
fn pick_entry(statements: &IndexMap<String, Statement>) -> Option<(String, bool)> {
    if statements.contains_key("root") {
        return Some(("root".into(), false));
    }

    statements
        .iter()
        .find(|(_, statement)| {
            statement.kind == Kind::Value && is_component_call(&statement.expr) && matches!(&statement.expr, Node::Call(call) if call.name == ROOT_COMPONENT.as_ref())
        })
        .map(|(id, _)| (id.clone(), true))
}

/// Follows references to the entry's value: a component call there that did
/// not draw was dropped by validation.
fn resolves_to_component(node: &Node, syms: &IndexMap<String, Node>) -> bool {
    let mut seen = IndexSet::new();
    let mut node = Some(node);

    while let Some(Node::Ref(name)) = node {
        if !seen.insert(name.clone()) {
            break;
        }
        node = syms.get(name);
    }

    node.is_some_and(is_component_call)
}

fn contains_component(node: &Node) -> bool {
    let mut found = false;
    node.walk(&mut |node| found |= is_component_call(node));
    found
}

fn state_refs(node: &Node) -> Vec<String> {
    let mut refs = IndexSet::new();

    node.walk(&mut |node| {
        if let Node::StateRef(name) = node {
            refs.insert(name.clone());
        }
    });

    refs.into_iter().collect()
}

fn query_reads(nodes: &[Option<&Node>]) -> Vec<String> {
    let mut reads = IndexSet::new();

    for node in nodes.iter().flatten() {
        node.walk(&mut |node| {
            if let Node::RuntimeRef {
                name,
                kind: crate::ast::RuntimeRefKind::Query,
            } = node
            {
                reads.insert(name.clone());
            }
        });
    }

    reads.into_iter().collect()
}

type Extracted = (
    IndexMap<String, Value>,
    Vec<QueryStatement>,
    Vec<MutationStatement>,
);

fn extract(
    statements: &IndexMap<String, Statement>,
    m: &mut Materializer<'_>,
    partial: Option<&PartialRef>,
) -> Extracted {
    let mut declarations: IndexMap<String, Value> = IndexMap::new();
    let mut queries = Vec::new();
    let mut mutations = Vec::new();

    for (id, statement) in statements {
        match statement.kind {
            Kind::State => {
                let value = m.value(&statement.expr);
                let value = state_default(value, &declarations);
                declarations.insert(id.clone(), value);
            }
            Kind::Query => {
                let args: Vec<Node> = m.within(id, |m| {
                    statement
                        .call_args()
                        .iter()
                        .map(|arg| m.expr(arg))
                        .collect()
                });
                let deps = args.get(1).map(state_refs).unwrap_or_default();
                let wait_for = query_reads(&[args.first(), args.get(1)]);
                queries.push(QueryStatement {
                    statement_id: StatementId::from(id.as_str()),
                    tool: args.first().cloned(),
                    args: args.get(1).cloned(),
                    defaults: args.get(2).cloned(),
                    refresh: args.get(3).cloned(),
                    deps: (!deps.is_empty()).then_some(deps),
                    wait_for: (!wait_for.is_empty()).then_some(wait_for),
                    complete: true,
                });
            }
            Kind::Mutation => {
                let args: Vec<Node> = m.within(id, |m| {
                    statement
                        .call_args()
                        .iter()
                        .map(|arg| m.expr(arg))
                        .collect()
                });
                mutations.push(MutationStatement {
                    statement_id: StatementId::from(id.as_str()),
                    tool: args.first().cloned(),
                    args: args.get(1).cloned(),
                });
            }
            Kind::Value => {}
        }
    }

    for cycle in query_cycles(&queries) {
        let first = cycle[0].clone();
        m.within(&first, |m| {
            m.report.push("Query", "", Issue::QueryCycle(cycle))
        });
    }

    for (id, statement) in statements {
        let nodes: Vec<&Node> = match statement.kind {
            Kind::State | Kind::Value => vec![&statement.expr],
            Kind::Query | Kind::Mutation => statement.call_args().iter().collect(),
        };

        for node in nodes {
            for dep in state_refs(node) {
                if partial
                    .is_some_and(|partial| partial.name == dep && partial.statements.contains(id))
                {
                    continue;
                }

                declarations.entry(dep).or_insert(Value::Null);
            }
        }
    }

    (declarations, queries, mutations)
}

/// Loops of queries that read each other's results, each in statement order.
fn query_cycles(queries: &[QueryStatement]) -> Vec<Vec<String>> {
    let order: IndexMap<&str, usize> = queries
        .iter()
        .enumerate()
        .map(|(at, query)| (query.statement_id.as_ref(), at))
        .collect();
    let reads: IndexMap<&str, &[String]> = queries
        .iter()
        .map(|query| {
            (
                query.statement_id.as_ref(),
                query.wait_for.as_deref().unwrap_or_default(),
            )
        })
        .collect();
    let mut done = IndexSet::new();
    let mut path: Vec<&str> = Vec::new();
    let mut cycles = Vec::new();

    fn visit<'q>(
        id: &'q str,
        reads: &IndexMap<&'q str, &'q [String]>,
        order: &IndexMap<&str, usize>,
        path: &mut Vec<&'q str>,
        done: &mut IndexSet<&'q str>,
        cycles: &mut Vec<Vec<String>>,
    ) {
        path.push(id);

        for dep in reads.get(id).copied().unwrap_or_default() {
            if let Some(at) = path.iter().position(|step| step == dep) {
                let mut cycle: Vec<&str> = path[at..].to_vec();
                cycle.sort_by_key(|step| order.get(step).copied().unwrap_or(usize::MAX));
                cycles.push(cycle.into_iter().map(str::to_owned).collect());
            } else if let Some((key, _)) = reads.get_key_value(dep.as_str())
                && !done.contains(key)
            {
                visit(key, reads, order, path, done, cycles);
            }
        }

        path.pop();
        done.insert(id);
    }

    for query in queries {
        let id = query.statement_id.as_ref();
        if !done.contains(id) {
            visit(id, &reads, &order, &mut path, &mut done, &mut cycles);
        }
    }

    cycles
}

/// A variable's declared value, evaluated once with the variables declared
/// above it. An expression calling anything but built-in functions is null.
fn state_default(value: Value, declared: &IndexMap<String, Value>) -> Value {
    match value {
        Value::Expr(node) => {
            let mut builtin_only = true;
            node.walk(&mut |node| {
                if let Node::Call(call) = node
                    && Builtin::find(&call.name)
                        .is_none_or(|builtin| builtin.kind() != CallKind::Function)
                {
                    builtin_only = false;
                }
            });

            if builtin_only {
                eval(&node, &Declared(declared), false)
            } else {
                Value::Null
            }
        }
        Value::List(items) => Value::List(
            items
                .into_iter()
                .map(|item| state_default(item, declared))
                .collect(),
        ),
        Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key, state_default(value, declared)))
                .collect(),
        ),
        value => value,
    }
}

struct Declared<'a>(&'a IndexMap<String, Value>);

impl Scope for Declared<'_> {
    fn state(&self, name: &str) -> Value {
        self.0.get(name).cloned().unwrap_or_default()
    }

    fn resolve(&self, _name: &str) -> Value {
        Value::Null
    }
}

/// Parses a block as it streams in. Statements a reply has finished are
/// parsed once and kept; only the one still being written is parsed again.
#[derive(Debug, Default)]
pub struct StreamParser {
    buffer: String,
    cleaned: String,
    completed_end: usize,
    completed: IndexMap<String, Statement>,
    completed_count: usize,
}

impl StreamParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds text to the block. `complete` says the block has ended.
    pub fn push(&mut self, chunk: &str, complete: bool) -> ParseResult {
        self.buffer.push_str(chunk);
        self.result(complete)
    }

    /// Sets the whole block so far. Text that does not continue what was
    /// given before starts over.
    pub fn set(&mut self, text: &str, complete: bool) -> ParseResult {
        match text.strip_prefix(self.buffer.as_str()) {
            Some(delta) => self.buffer.push_str(delta),
            None => {
                *self = Self::default();
                self.buffer.push_str(text);
            }
        }

        self.result(complete)
    }

    /// The block so far.
    pub fn result(&mut self, complete: bool) -> ParseResult {
        self.refresh();
        let pending_start = self.scan_completed();
        let pending = js_trim(&self.cleaned[pending_start..]).to_owned();

        if pending.is_empty() {
            if self.completed_count == 0 {
                return ParseResult::empty(true);
            }
            return build(self.completed.clone(), false, self.completed_count, None);
        }

        let (closed, incomplete) = auto_close(&pending);
        let raws = split(&tokenize(&closed));

        if raws.is_empty() {
            if self.completed_count == 0 {
                return ParseResult::empty(incomplete);
            }
            return build(
                self.completed.clone(),
                incomplete,
                self.completed_count,
                None,
            );
        }

        let mut all = self.completed.clone();
        let mut pending_ids = IndexSet::new();

        for raw in &raws {
            if self.completed.contains_key(&raw.id) && incomplete {
                continue;
            }

            all.insert(raw.id.clone(), Statement::new(raw));
            pending_ids.insert(raw.id.clone());
        }

        let partial = if complete {
            None
        } else {
            tail_variable(&self.buffer, &pending)
        }
        .map(|name| PartialRef {
            name,
            statements: pending_ids,
        });
        build(all, incomplete, self.completed_count + raws.len(), partial)
    }

    fn refresh(&mut self) {
        let next = preprocess(&self.buffer);

        if !next.starts_with(&self.cleaned[..self.completed_end]) {
            self.completed_end = 0;
            self.completed.clear();
            self.completed_count = 0;
        }

        self.cleaned = next;
    }

    /// Finds the statements finished since the last scan: those ended by a
    /// newline outside brackets, strings and ternaries. Returns where the
    /// unfinished text starts.
    fn scan_completed(&mut self) -> usize {
        let bytes = self.cleaned.as_bytes();
        let mut depth: usize = 0;
        let mut ternary: usize = 0;
        let mut quote: Option<u8> = None;
        let mut escaped = false;
        let mut start = self.completed_end;
        let mut finished = Vec::new();

        for i in self.completed_end..bytes.len() {
            let c = bytes[i];

            if escaped {
                escaped = false;
                continue;
            }

            if c == b'\\' && quote.is_some() {
                escaped = true;
                continue;
            }

            if let Some(open) = quote {
                if c == open {
                    quote = None;
                }
                continue;
            }

            match c {
                b'"' | b'\'' => quote = Some(c),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b'?' if depth == 0 => ternary += 1,
                b':' if depth == 0 && ternary > 0 => ternary -= 1,
                b'\n' if depth == 0 && ternary == 0 => {
                    let next = bytes[i + 1..]
                        .iter()
                        .find(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'));

                    if matches!(next, Some(b'?')) || (matches!(next, Some(b':')) && ternary > 0) {
                        continue;
                    }

                    finished.push((start, i));
                    start = i + 1;
                    self.completed_end = i + 1;
                }
                _ => {}
            }
        }

        for (from, to) in finished {
            let text = js_trim(&self.cleaned[from..to]).to_owned();

            if !text.is_empty() {
                for raw in split(&tokenize(&text)) {
                    self.completed.insert(raw.id.clone(), Statement::new(&raw));
                    self.completed_count += 1;
                }
            }
        }

        start
    }
}

/// A `$name` the buffer ends with, when the pending text ends with it and
/// does not use it before.
fn tail_variable(buffer: &str, pending: &str) -> Option<String> {
    let word_len = buffer
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();

    if word_len == 0 || buffer.as_bytes().get(buffer.len() - word_len - 1) != Some(&b'$') {
        return None;
    }

    let tail = &buffer[buffer.len() - word_len - 1..];
    let before = pending.strip_suffix(tail)?;
    let used = before.match_indices(tail).any(|(at, _)| {
        !before[at + tail.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    });

    (!used).then(|| tail.to_owned())
}

#[cfg(test)]
#[path = "tests/parser.rs"]
mod tests;
