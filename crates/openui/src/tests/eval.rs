use super::*;
use crate::action::ButtonAction;
use crate::parse;
use crate::state::{HostAction, State};

fn child(element: &Element, at: usize) -> Element {
    match element.prop("children") {
        Some(Value::List(children)) => children[at].as_element().cloned().expect("an element"),
        _ => panic!("no children"),
    }
}

#[test]
fn a_bound_field_writes_its_variable_and_what_reads_it_follows() {
    let result = parse(
        "root = Stack([pick, shown])\n$view = \"week\"\npick = Select(\"view\", \"Show\", [\"week\", \"month\"], $view)\nshown = Text($view == \"week\" ? \"Seven days\" : \"Thirty days\")",
    );
    let mut state = State::new(&result);
    let tree = state.evaluate(&result).root.expect("root");

    let Some(Value::Binding(binding)) = child(&tree, 0).prop("value").cloned() else {
        panic!("a binding");
    };
    assert_eq!(binding.target, "$view");
    assert_eq!(
        child(&tree, 1).prop("text"),
        Some(&Value::from("Seven days"))
    );

    state.write(&binding, &Value::from("month"));
    let tree = state.evaluate(&result).root.expect("root");
    assert_eq!(
        child(&tree, 1).prop("text"),
        Some(&Value::from("Thirty days"))
    );
}

#[test]
fn actions_set_and_reset_state_and_hand_the_rest_to_the_host() {
    let result = parse(
        "root = Stack([acts])\n$view = \"week\"\nacts = Actions([month, back, ask])\nmonth = Button(\"Month\", @Set($view, \"month\"))\nback = Button(\"Back\", Action([@Reset($view), @OpenUrl(\"https://example.com\")]))\nask = Button(\"Ask\", @ToAssistant(\"Plan the \" + $view, {id: 7}))",
    );
    let mut state = State::new(&result);
    let buttons = |state: &State| -> Vec<Element> {
        let tree = state.evaluate(&result).root.expect("root");
        match child(&tree, 0).prop("buttons") {
            Some(Value::List(buttons)) => buttons
                .iter()
                .filter_map(Value::as_element)
                .cloned()
                .collect(),
            _ => panic!("buttons"),
        }
    };
    let plan = |button: &Element| match ButtonAction::from(button.prop("action")) {
        ButtonAction::Plan(plan) => plan,
        other => panic!("not a plan: {other:?}"),
    };

    assert!(state.run(&plan(&buttons(&state)[0])).is_empty());
    assert_eq!(state.get("$view"), Some(&Value::from("month")));

    let host = state.run(&plan(&buttons(&state)[2]));
    let context = Value::Object([("id".to_owned(), Value::Num(7.0))].into_iter().collect());
    assert_eq!(
        host,
        [HostAction::ToAssistant {
            message: "Plan the month".into(),
            context: Some(context)
        }]
    );

    let host = state.run(&plan(&buttons(&state)[1]));
    assert_eq!(
        host,
        [HostAction::OpenUrl {
            url: "https://example.com".into()
        }]
    );
    assert_eq!(state.get("$view"), Some(&Value::from("week")));
}

#[test]
fn a_stream_update_keeps_what_the_user_changed() {
    let first = parse("root = Stack([])\n$a = 1\n$b = 2");
    let mut state = State::new(&first);
    state.set("$a", Value::Num(5.0));

    state.update(&parse("root = Stack([])\n$a = 1\n$b = 3\n$c = 4"));
    assert_eq!(state.get("$a"), Some(&Value::Num(5.0)));
    assert_eq!(state.get("$b"), Some(&Value::Num(3.0)));
    assert_eq!(state.get("$c"), Some(&Value::Num(4.0)));
}
