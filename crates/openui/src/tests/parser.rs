use super::*;
use crate::schema::Component;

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
