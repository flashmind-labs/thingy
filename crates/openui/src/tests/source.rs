use super::*;
use crate::lexer::tokenize;

#[test]
fn auto_close_closes_strings_then_brackets() {
    assert_eq!(
        auto_close("a = X([\"hi"),
        ("a = X([\"hi\"])".to_owned(), true)
    );
    assert_eq!(auto_close("a = \"x\\"), ("a = \"x\\\\\"".to_owned(), true));
    assert_eq!(auto_close("a = X()"), ("a = X()".to_owned(), false));
}

#[test]
fn fences_and_comments_are_stripped() {
    let reply = "Sure:\n```openui\nroot = Stack([t]) // the root\nt = Text(\"a # b\")\n```\nDone.";
    assert_eq!(preprocess(reply), "root = Stack([t])\nt = Text(\"a # b\")");
}

#[test]
fn a_ternary_on_the_next_line_continues_its_statement() {
    let statements = split(&tokenize("a = $x\n  ? 1\n  : 2\nb = 3"));
    let ids: Vec<&str> = statements
        .iter()
        .map(|statement| statement.id.as_str())
        .collect();
    assert_eq!(ids, ["a", "b"]);
}
