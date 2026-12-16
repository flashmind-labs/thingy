use super::*;
use crate::schema::Component;

#[test]
fn the_stream_parser_keeps_finished_statements() {
    let mut stream = StreamParser::new();
    // The text is trimmed, so the last line waits for the next one.
    stream.set("root = Stack([a, b])\na = Text(\"one\")\n", false);
    assert_eq!(stream.completed.len(), 1);

    let result = stream.set(
        "root = Stack([a, b])\na = Text(\"one\")\nb = Text(\"tw",
        false,
    );
    assert!(result.meta.incomplete);
    assert_eq!(stream.completed.len(), 2);

    let Some(Value::List(children)) = result.root.as_ref().and_then(|root| root.prop("children"))
    else {
        panic!("children");
    };
    assert_eq!(children.len(), 2);
}

#[test]
fn text_that_does_not_continue_the_stream_starts_over() {
    let mut stream = StreamParser::new();
    stream.set("root = Stack([a])\na = Text(\"one\")\n", false);
    let result = stream.set("root = Card([b])\nb = Text(\"two\")", true);
    assert_eq!(
        result.root.map(|root| root.component),
        Some(Component::Card)
    );
    assert_eq!(result.meta.orphaned, Vec::<StatementId>::new());
}

#[test]
fn a_variable_still_being_typed_is_not_declared() {
    let mut stream = StreamParser::new();
    let result = stream.set("root = Stack([t])\nt = Text($na", false);
    assert!(!result.state_declarations.contains_key("$na"));

    let result = stream.set("root = Stack([t])\nt = Text($na", true);
    assert!(result.state_declarations.contains_key("$na"));
}
