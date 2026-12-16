//! Evaluation of expressions and element props against state, with the
//! built-in functions and action steps.

use indexmap::IndexMap;

use crate::action::{ActionPlan, ActionStep};
use crate::ast::{BinaryOp, Call, Node, UnaryOp};
use crate::schema::{Builtin, Component};
use crate::value::{Binding, Element, Value, len_f64, locale_compare};

/// What evaluation reads: `$variables` and the statements resolved only at
/// runtime (queries and `@Each` items).
pub trait Scope {
    /// A variable's value, named with its `$`; null when it has none.
    fn state(&self, name: &str) -> Value;

    /// A runtime reference: a query's result, or an `@Each` item.
    fn resolve(&self, name: &str) -> Value;
}

/// A scope with an `@Each` item in it.
struct ItemScope<'a> {
    parent: &'a dyn Scope,
    name: &'a str,
    item: &'a Value,
}

impl Scope for ItemScope<'_> {
    fn state(&self, name: &str) -> Value {
        self.parent.state(name)
    }

    fn resolve(&self, name: &str) -> Value {
        if name == self.name {
            self.item.clone()
        } else {
            self.parent.resolve(name)
        }
    }
}

/// A scope where `$value` is what was just entered in a bound field.
pub(crate) struct EnteredScope<'a> {
    pub parent: &'a dyn Scope,
    pub value: &'a Value,
}

impl Scope for EnteredScope<'_> {
    fn state(&self, name: &str) -> Value {
        if name == "$value" && !self.value.is_null() {
            self.value.clone()
        } else {
            self.parent.state(name)
        }
    }

    fn resolve(&self, name: &str) -> Value {
        self.parent.resolve(name)
    }
}

/// Evaluates an expression to a value.
pub fn evaluate(node: &Node, scope: &dyn Scope) -> Value {
    eval(node, scope, false)
}

/// Evaluates an expression. With `library`, a component it makes gets its
/// props evaluated too, and a prop that takes a binding keeps it.
pub(crate) fn eval(node: &Node, scope: &dyn Scope, library: bool) -> Value {
    match node {
        Node::Str(text) => Value::Str(text.clone()),
        Node::Num(n) => Value::Num(*n),
        Node::Bool(b) => Value::Bool(*b),
        Node::Null | Node::Placeholder(_) => Value::Null,
        Node::StateRef(name) => scope.state(name),
        Node::Ref(name) | Node::RuntimeRef { name, .. } => scope.resolve(name),
        Node::Array(items) => {
            Value::List(items.iter().map(|item| eval(item, scope, false)).collect())
        }
        Node::Object(entries) => {
            let mut object = IndexMap::new();

            for (key, value) in entries {
                object.insert(key.clone(), eval(value, scope, false));
            }

            Value::Object(object)
        }
        Node::Call(call) => eval_call(call, scope, library),
        Node::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => {
            let left = eval(left, scope, false);
            if left.truthy() {
                eval(right, scope, false)
            } else {
                left
            }
        }
        Node::Binary {
            op: BinaryOp::Or,
            left,
            right,
        } => {
            let left = eval(left, scope, false);
            if left.truthy() {
                left
            } else {
                eval(right, scope, false)
            }
        }
        Node::Binary { op, left, right } => {
            binary(*op, &eval(left, scope, false), &eval(right, scope, false))
        }
        Node::Unary {
            op: UnaryOp::Not,
            operand,
        } => Value::Bool(!eval(operand, scope, false).truthy()),
        Node::Unary {
            op: UnaryOp::Neg,
            operand,
        } => Value::Num(-eval(operand, scope, false).to_number()),
        Node::Ternary {
            cond,
            then,
            otherwise,
        } => {
            if eval(cond, scope, false).truthy() {
                eval(then, scope, false)
            } else {
                eval(otherwise, scope, false)
            }
        }
        Node::Member { object, field } => match eval(object, scope, false) {
            Value::Null => Value::Null,
            Value::List(items) if field == "length" => Value::Num(len_f64(items.len())),
            Value::List(items) => Value::List(items.iter().map(|item| item.field(field)).collect()),
            object => object.field(field),
        },
        Node::Index { object, index } => {
            let object = eval(object, scope, false);
            let index = eval(index, scope, false);

            match (&object, &index) {
                (Value::Null, _) | (_, Value::Null) => Value::Null,
                (Value::List(items), index) => {
                    let at = index.to_number();
                    if at >= 0.0 && at.fract() == 0.0 {
                        #[allow(
                            clippy::cast_possible_truncation,
                            clippy::cast_sign_loss,
                            reason = "a whole, non-negative index"
                        )]
                        items.get(at as usize).cloned().unwrap_or_default()
                    } else {
                        Value::Null
                    }
                }
                (object, index) => object.field(&index.to_js_string()),
            }
        }
        Node::Assign { target, value } => Value::Binding(Binding {
            target: target.clone(),
            expr: (**value).clone(),
        }),
    }
}

fn binary(op: BinaryOp, left: &Value, right: &Value) -> Value {
    let (l, r) = (left.to_number(), right.to_number());
    let text = |value: &Value| {
        if value.is_null() {
            String::new()
        } else {
            value.to_js_string()
        }
    };

    match op {
        BinaryOp::Add if matches!(left, Value::Str(_)) || matches!(right, Value::Str(_)) => {
            Value::Str(text(left) + &text(right))
        }
        BinaryOp::Add => Value::Num(l + r),
        BinaryOp::Sub => Value::Num(l - r),
        BinaryOp::Mul => Value::Num(l * r),
        BinaryOp::Div => Value::Num(if r == 0.0 { 0.0 } else { l / r }),
        BinaryOp::Rem => Value::Num(if r == 0.0 { 0.0 } else { l % r }),
        BinaryOp::Eq => Value::Bool(left.loose_eq(right)),
        BinaryOp::Ne => Value::Bool(!left.loose_eq(right)),
        BinaryOp::Gt => Value::Bool(l > r),
        BinaryOp::Lt => Value::Bool(l < r),
        BinaryOp::Ge => Value::Bool(l >= r),
        BinaryOp::Le => Value::Bool(l <= r),
        BinaryOp::And | BinaryOp::Or => Value::Null,
    }
}

fn eval_call(call: &Call, scope: &dyn Scope, library: bool) -> Value {
    if let Some(builtin) = Builtin::find(&call.name) {
        return match builtin {
            Builtin::Each => each(&call.args, scope, library),
            Builtin::Run
            | Builtin::ToAssistant
            | Builtin::OpenUrl
            | Builtin::Set
            | Builtin::Reset
            | Builtin::Action => Value::Plan(action_call(builtin, call, scope)),
            function => call_function(function, &named_args(call, builtin.params(), scope)),
        };
    }

    let Some(mapped) = &call.mapped else {
        // An unknown component inside an expression draws nothing.
        return Value::Null;
    };

    let Ok(component) = call.name.parse::<Component>() else {
        return Value::Null;
    };

    let mut props = IndexMap::new();

    for (key, value) in mapped {
        let prop = match value {
            Node::StateRef(name) if library && component.is_reactive(key) => {
                Value::Binding(Binding::plain(name.clone()))
            }
            Node::StateRef(name) if library => scope.state(name),
            Node::StateRef(_) => Value::Expr(Box::new(value.clone())),
            value => eval(value, scope, library),
        };
        props.insert(*key, prop);
    }

    if library {
        for prop in props.values_mut() {
            match prop {
                Value::Element(element) => **element = evaluate_element(element, scope),
                Value::List(items) => {
                    for item in items.iter_mut() {
                        if let Value::Element(element) = item {
                            **element = evaluate_element(element, scope);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    Value::Element(Box::new(Element {
        component,
        props,
        partial: false,
        has_dynamic_props: true,
        component_id: call.component_id.clone(),
        statement_id: None,
    }))
}

/// A call's arguments by parameter name, evaluated.
fn named_args(
    call: &Call,
    params: &[&'static str],
    scope: &dyn Scope,
) -> IndexMap<&'static str, Value> {
    match &call.mapped {
        Some(mapped) => mapped
            .iter()
            .map(|(key, node)| (*key, eval(node, scope, false)))
            .collect(),
        None => params
            .iter()
            .copied()
            .zip(&call.args)
            .map(|(key, node)| (key, eval(node, scope, false)))
            .collect(),
    }
}

/// An action step is a plan of one step, an invalid one an empty plan, and
/// `Action([...])` joins the plans in its list.
fn action_call(builtin: Builtin, call: &Call, scope: &dyn Scope) -> ActionPlan {
    let args = &call.args;

    let step = match builtin {
        Builtin::Action => {
            let list = args
                .first()
                .map_or(Value::List(Vec::new()), |list| eval(list, scope, false));
            let items = match list {
                Value::List(items) => items,
                _ => Vec::new(),
            };
            return flatten(items);
        }
        Builtin::ToAssistant => {
            let named = named_args(call, builtin.params(), scope);
            let message = named
                .get("message")
                .filter(|value| !value.is_null())
                .map_or_else(String::new, Value::to_js_string);
            let context = named
                .get("context")
                .filter(|value| !value.is_null())
                .cloned();
            Some(ActionStep::ToAssistant { message, context })
        }
        Builtin::OpenUrl => {
            let named = named_args(call, builtin.params(), scope);
            let url = named
                .get("url")
                .filter(|value| !value.is_null())
                .map_or_else(String::new, Value::to_js_string);
            Some(ActionStep::OpenUrl { url })
        }
        Builtin::Run => match args.first() {
            Some(Node::RuntimeRef { name, kind }) => Some(ActionStep::Run {
                statement_id: name.clone(),
                kind: *kind,
            }),
            _ => None,
        },
        Builtin::Set => match args.as_slice() {
            [Node::StateRef(target), value, ..] => Some(ActionStep::Set {
                target: target.clone(),
                value: value.clone(),
            }),
            _ => None,
        },
        Builtin::Reset => {
            let targets: Vec<String> = args
                .iter()
                .filter_map(|arg| match arg {
                    Node::StateRef(name) => Some(name.clone()),
                    _ => None,
                })
                .collect();
            (!targets.is_empty()).then_some(ActionStep::Reset { targets })
        }
        _ => None,
    };

    ActionPlan {
        steps: step.into_iter().collect(),
    }
}

/// Joins plans, and stray objects with a `type`, into one plan; anything
/// else in the list is dropped.
fn flatten(items: Vec<Value>) -> ActionPlan {
    let steps = items
        .into_iter()
        .flat_map(|item| match item {
            Value::Plan(plan) => plan.steps,
            Value::Object(entries) if entries.contains_key("type") => {
                vec![ActionStep::Data(entries)]
            }
            _ => Vec::new(),
        })
        .collect();

    own_steps(ActionPlan { steps })
}

/// Drops custom steps no real call made, so data cannot pose as one.
fn own_steps(mut plan: ActionPlan) -> ActionPlan {
    plan.steps.retain(|step| !step.is_foreign_custom());
    plan
}

/// `@Each(list, "x", template)`: the template once per item, with `x` as the item.
fn each(args: &[Node], scope: &dyn Scope, library: bool) -> Value {
    let [list, var, template, ..] = args else {
        return Value::List(Vec::new());
    };

    let Value::List(items) = eval(list, scope, false) else {
        return Value::List(Vec::new());
    };

    let name = match var {
        Node::Ref(name) | Node::Str(name) => name,
        _ => return Value::List(Vec::new()),
    };

    let results = items
        .iter()
        .map(|item| {
            // The item is written into the template, so a step evaluated at click time still has it.
            let substituted = substitute(template, name, item);
            let inner = ItemScope {
                parent: scope,
                name,
                item,
            };
            let result = eval(&substituted, &inner, library);

            match result {
                Value::Element(element) if library => {
                    Value::Element(Box::new(evaluate_element(&element, &inner)))
                }
                result => result,
            }
        })
        .collect();

    Value::List(results)
}

/// The node with references to `name` replaced by `value` as a literal.
fn substitute(node: &Node, name: &str, value: &Value) -> Node {
    let sub = |node: &Node| Box::new(substitute(node, name, value));

    match node {
        Node::Ref(n) if n == name => value.to_literal(),
        Node::Member { object, field } => {
            let object = substitute(object, name, value);

            if let Node::Object(entries) = &object
                && let Some((_, found)) = entries.iter().find(|(key, _)| key == field)
            {
                return found.clone();
            }

            Node::Member {
                object: Box::new(object),
                field: field.clone(),
            }
        }
        Node::Index { object, index } => Node::Index {
            object: sub(object),
            index: sub(index),
        },
        Node::Binary { op, left, right } => Node::Binary {
            op: *op,
            left: sub(left),
            right: sub(right),
        },
        Node::Unary { op, operand } => Node::Unary {
            op: *op,
            operand: sub(operand),
        },
        Node::Ternary {
            cond,
            then,
            otherwise,
        } => Node::Ternary {
            cond: sub(cond),
            then: sub(then),
            otherwise: sub(otherwise),
        },
        Node::Array(items) => Node::Array(
            items
                .iter()
                .map(|item| substitute(item, name, value))
                .collect(),
        ),
        Node::Object(entries) => Node::Object(
            entries
                .iter()
                .map(|(key, item)| (key.clone(), substitute(item, name, value)))
                .collect(),
        ),
        Node::Call(call) => Node::Call(Call {
            args: call
                .args
                .iter()
                .map(|arg| substitute(arg, name, value))
                .collect(),
            mapped: call.mapped.as_ref().map(|mapped| {
                mapped
                    .iter()
                    .map(|(key, arg)| (*key, substitute(arg, name, value)))
                    .collect()
            }),
            ..call.clone()
        }),
        Node::Assign {
            target,
            value: assigned,
        } => Node::Assign {
            target: target.clone(),
            value: sub(assigned),
        },
        node => node.clone(),
    }
}

fn call_function(function: Builtin, args: &IndexMap<&'static str, Value>) -> Value {
    let arg = |key: &str| args.get(key).cloned().unwrap_or_default();
    let numbers = || match arg("numbers") {
        Value::List(items) => Some(items),
        _ => None,
    };

    match function {
        Builtin::Count => Value::Num(
            arg("array")
                .as_list()
                .map_or(0.0, |items| len_f64(items.len())),
        ),
        Builtin::First => arg("array")
            .as_list()
            .and_then(|items| items.first().cloned())
            .unwrap_or_default(),
        Builtin::Last => arg("array")
            .as_list()
            .and_then(|items| items.last().cloned())
            .unwrap_or_default(),
        Builtin::Sum => {
            Value::Num(numbers().map_or(0.0, |items| items.iter().map(Value::to_number).sum()))
        }
        Builtin::Avg => Value::Num(match numbers() {
            Some(items) if !items.is_empty() => {
                items.iter().map(Value::to_number).sum::<f64>() / len_f64(items.len())
            }
            _ => 0.0,
        }),
        Builtin::Min | Builtin::Max => Value::Num(match numbers() {
            Some(items) if !items.is_empty() => {
                let pick = |a: f64, b: f64| match function {
                    _ if a.is_nan() || b.is_nan() => f64::NAN,
                    Builtin::Min => a.min(b),
                    _ => a.max(b),
                };
                items
                    .iter()
                    .map(Value::to_number)
                    .fold(items[0].to_number(), pick)
            }
            _ => 0.0,
        }),
        Builtin::Sort => sort(arg("array"), &arg("field"), &arg("direction")),
        Builtin::Filter => filter(arg("array"), &arg("field"), &arg("operator"), &arg("value")),
        Builtin::Round => {
            let decimals = arg("decimals");
            let digits = if decimals.is_null() {
                0.0
            } else {
                decimals.to_number()
            };
            let factor = 10f64.powf(digits);
            elementwise(&arg("number"), &|n| js_round(n * factor) / factor)
        }
        Builtin::Abs => elementwise(&arg("number"), &f64::abs),
        Builtin::Floor => elementwise(&arg("number"), &f64::floor),
        Builtin::Ceil => elementwise(&arg("number"), &f64::ceil),
        _ => Value::Null,
    }
}

/// `Math.round`: halves round up, toward positive infinity.
fn js_round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// A numeric function of a number, or of each number in a list, nested lists too.
fn elementwise(value: &Value, f: &dyn Fn(f64) -> f64) -> Value {
    match value {
        Value::List(items) => Value::List(items.iter().map(|item| elementwise(item, f)).collect()),
        value => Value::Num(f(value.to_number())),
    }
}

fn text_or_empty(value: &Value) -> String {
    if value.is_null() {
        String::new()
    } else {
        value.to_js_string()
    }
}

fn sort(list: Value, field: &Value, direction: &Value) -> Value {
    let Value::List(mut items) = list else {
        return list;
    };

    let field = text_or_empty(field);
    let descending = !direction.is_null() && direction.to_js_string() == "desc";
    let read = |item: &Value| {
        if field.is_empty() {
            item.clone()
        } else {
            item.path(&field)
        }
    };
    let numeric = |value: &Value| match value {
        Value::Num(_) => true,
        Value::Str(text) => !text.is_empty() && !crate::value::js_parse_number(text).is_nan(),
        _ => false,
    };

    items.sort_by(|a, b| {
        let (a, b) = (read(a), read(b));

        let order = if numeric(&a) && numeric(&b) {
            a.to_number()
                .partial_cmp(&b.to_number())
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            locale_compare(&text_or_empty(&a), &text_or_empty(&b))
        };

        if descending { order.reverse() } else { order }
    });

    Value::List(items)
}

fn filter(list: Value, field: &Value, operator: &Value, wanted: &Value) -> Value {
    let Value::List(items) = list else {
        return Value::List(Vec::new());
    };

    let field = text_or_empty(field);
    let operator = if operator.is_null() {
        "==".to_owned()
    } else {
        operator.to_js_string()
    };
    let wanted_number = wanted.to_number();

    let kept = items
        .into_iter()
        .filter(|item| {
            let value = if field.is_empty() {
                item.clone()
            } else {
                item.path(&field)
            };
            match operator.as_str() {
                "==" => value.loose_eq(wanted),
                "!=" => !value.loose_eq(wanted),
                ">" => value.to_number() > wanted_number,
                "<" => value.to_number() < wanted_number,
                ">=" => value.to_number() >= wanted_number,
                "<=" => value.to_number() <= wanted_number,
                "contains" => text_or_empty(&value).contains(&text_or_empty(wanted)),
                _ => false,
            }
        })
        .collect();

    Value::List(kept)
}

/// An element with its props evaluated: expressions resolved, bindings
/// kept for the props that take them, nested elements evaluated too.
pub fn evaluate_element(element: &Element, scope: &dyn Scope) -> Element {
    if !element.has_dynamic_props {
        return element.clone();
    }

    let props = element
        .props
        .iter()
        .map(|(key, value)| {
            (
                *key,
                evaluate_prop(value, scope, element.component.is_reactive(key)),
            )
        })
        .collect();
    Element {
        props,
        ..element.clone()
    }
}

fn evaluate_prop(value: &Value, scope: &dyn Scope, reactive: bool) -> Value {
    match prop_value(value, scope, reactive) {
        Value::Plan(plan) => Value::Plan(own_steps(plan)),
        Value::Object(mut entries) if matches!(entries.get("steps"), Some(Value::List(_))) => {
            if let Some(Value::List(steps)) = entries.get_mut("steps") {
                steps.retain(|step| !matches!(step, Value::Object(step) if step.get("type").and_then(Value::as_str) == Some("custom_action")));
            }
            Value::Object(entries)
        }
        value => value,
    }
}

fn prop_value(value: &Value, scope: &dyn Scope, reactive: bool) -> Value {
    match value {
        Value::Null | Value::Bool(_) | Value::Num(_) | Value::Str(_) | Value::Plan(_) => {
            value.clone()
        }
        Value::Binding(binding) if reactive => Value::Binding(binding.clone()),
        Value::Binding(binding) => scope.state(&binding.target),
        Value::Expr(node) => {
            if let Node::StateRef(name) = &**node
                && reactive
            {
                return Value::Binding(Binding::plain(name.clone()));
            }

            match eval(node, scope, true) {
                Value::Element(element) => {
                    Value::Element(Box::new(evaluate_element(&element, scope)))
                }
                Value::List(items) => Value::List(
                    items
                        .into_iter()
                        .map(|item| match item {
                            Value::Element(element) => {
                                Value::Element(Box::new(evaluate_element(&element, scope)))
                            }
                            item => item,
                        })
                        .collect(),
                ),
                Value::Binding(binding) if !reactive => scope.state(&binding.target),
                result => result,
            }
        }
        Value::List(items) => Value::List(
            items
                .iter()
                .map(|item| evaluate_prop(item, scope, reactive))
                .collect(),
        ),
        Value::Element(element) => Value::Element(Box::new(evaluate_element(element, scope))),
        Value::Object(entries) if matches!(entries.get("steps"), Some(Value::List(_))) => {
            value.clone()
        }
        Value::Object(entries) => {
            let nested = entries.values().any(|value| {
                !matches!(
                    value,
                    Value::Null | Value::Bool(_) | Value::Num(_) | Value::Str(_)
                )
            });

            if !nested {
                return value.clone();
            }

            Value::Object(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), evaluate_prop(value, scope, reactive)))
                    .collect(),
            )
        }
    }
}

#[cfg(test)]
#[path = "tests/eval.rs"]
mod tests;
