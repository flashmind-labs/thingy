use super::actions::{FieldValue, Outgoing, follow, form_message, press};
use super::block::{FieldKind, narrow};
use thingy_openui::{ButtonAction, Element, State, Value, parse};

/// The block's buttons, wherever they sit, in the order they draw.
fn buttons(source: &str, state: &State) -> Vec<Element> {
    fn collect(value: &Value, into: &mut Vec<Element>) {
        match value {
            Value::Element(element) => {
                if element.component == thingy_openui::Component::Button {
                    into.push(element.as_ref().clone());
                }
                for prop in element.props.values() {
                    collect(prop, into);
                }
            }
            Value::List(items) => items.iter().for_each(|item| collect(item, into)),
            _ => {}
        }
    }

    let result = parse(source);
    let root = state.evaluate(&result).root.expect("a root");
    let mut found = Vec::new();
    collect(&Value::Element(Box::new(root)), &mut found);
    found
}

/// Presses the button labelled `label`, as the block does.
fn click(source: &str, state: &mut State, label: &str) -> Vec<Outgoing> {
    let button = buttons(source, state)
        .into_iter()
        .find(|button| button.prop("label").and_then(Value::as_str) == Some(label))
        .expect("the button");
    press(label, ButtonAction::from(button.prop("action")), state)
}

fn message(text: &str) -> Outgoing {
    Outgoing::Message(text.into())
}

fn opens(url: &str) -> Outgoing {
    Outgoing::OpenUrl(url.into())
}

const TRIP: &str = include_str!("../../../../../crates/openui/tests/corpus/trip.oui");
const LINKS: &str = include_str!("../../../../../crates/openui/tests/corpus/links.oui");
const EACH: &str = include_str!("../../../../../crates/openui/tests/corpus/each-actions.oui");

#[test]
fn a_to_assistant_button_sends_its_message() {
    let mut state = State::new(&parse(TRIP));
    assert_eq!(
        click(TRIP, &mut state, "Show cheaper days"),
        [message("Show me cheaper days")]
    );
}

#[test]
fn a_form_sends_its_fields_one_per_line_with_booleans_as_yes_or_no() {
    let fields = [
        ("seat".to_owned(), FieldValue::Text("window".into())),
        ("name".to_owned(), FieldValue::Text("Grace".into())),
        ("bag".to_owned(), FieldValue::Flag(false)),
    ];
    assert_eq!(
        form_message("booking", &fields),
        "Form booking:\n- seat: window\n- name: Grace\n- bag: no"
    );
    assert_eq!(
        form_message("gift", &[("wrap".into(), FieldValue::Flag(true))]),
        "Form gift:\n- wrap: yes"
    );
    assert_eq!(form_message("empty", &[]), "Submitted form empty.");
}

#[test]
fn steps_run_in_order_and_context_goes_along_as_json() {
    let mut state = State::new(&parse(LINKS));
    assert_eq!(
        click(LINKS, &mut state, "Open trip"),
        [opens("https://example.com/trip")]
    );
    assert_eq!(
        click(LINKS, &mut state, "Read"),
        [
            opens("https://example.com/page"),
            message("Summarize this page\n\nContext: {\"id\":7}")
        ]
    );
    assert_eq!(click(LINKS, &mut state, "Plain"), [message("Just say it")]);
    assert_eq!(
        follow("https://example.com/docs"),
        Some(opens("https://example.com/docs"))
    );
}

#[test]
fn a_button_with_no_action_sends_its_label() {
    let source = "root = Stack([Actions([Button(\"Skip\")])])";
    let mut state = State::new(&parse(source));
    assert_eq!(click(source, &mut state, "Skip"), [message("Skip")]);
}

#[test]
fn each_buttons_set_state_then_send_with_their_item() {
    let mut state = State::new(&parse(EACH));
    assert_eq!(
        click(EACH, &mut state, "Pick Ben"),
        [message("Tell me about Ben\n\nContext: {\"age\":27}")]
    );
    assert_eq!(state.get("$picked"), Some(&Value::from("Ben")));
}

#[test]
fn text_context_goes_as_it_is() {
    let source = "root = Stack([Button(\"Ask\", @ToAssistant(\"Book it\", \"seat 12A\"))])";
    let mut state = State::new(&parse(source));
    assert_eq!(
        click(source, &mut state, "Ask"),
        [message("Book it\n\nContext: seat 12A")]
    );
}

#[test]
fn action_objects_written_as_data_are_read_by_type() {
    let source = "root = Stack([a, b, c])\na = Button(\"Go\", {type: \"open_url\", url: \"https://example.com/a\"})\nb = Button(\"Tell\", {type: \"continue_conversation\", context: {n: 1}})\nc = Button(\"Both\", Action([{type: \"open_url\", url: \"https://example.com/c\"}, @ToAssistant(\"Then this\")]))";
    let mut state = State::new(&parse(source));
    assert_eq!(
        click(source, &mut state, "Go"),
        [opens("https://example.com/a")]
    );
    assert_eq!(
        click(source, &mut state, "Tell"),
        [message("Tell\n\nContext: {\"n\":1}")]
    );
    assert_eq!(
        click(source, &mut state, "Both"),
        [opens("https://example.com/c"), message("Then this")]
    );
}

#[test]
fn only_web_links_open_and_empty_messages_send_nothing() {
    let source = "root = Stack([a, b])\na = Button(\"Files\", @OpenUrl(\"file:///etc/hosts\"))\nb = Button(\"Quiet\", @ToAssistant(\"\"))";
    let mut state = State::new(&parse(source));
    assert!(click(source, &mut state, "Files").is_empty());
    assert!(click(source, &mut state, "Quiet").is_empty());
    assert_eq!(follow("javascript:alert(1)"), None);
}

#[test]
fn fields_read_their_values_as_the_web_components_do() {
    let choice = FieldKind::Choice {
        options: vec!["aisle".into(), "window".into()],
    };
    let line = FieldKind::Line {
        placeholder: "".into(),
    };

    assert_eq!(narrow(&choice, None), FieldValue::Text("aisle".into()));
    assert_eq!(
        narrow(&choice, Some(&Value::from("middle"))),
        FieldValue::Text("aisle".into())
    );
    assert_eq!(
        narrow(&choice, Some(&Value::from("window"))),
        FieldValue::Text("window".into())
    );
    assert_eq!(
        narrow(&line, Some(&Value::Num(1200.))),
        FieldValue::Text("1200".into())
    );
    assert_eq!(
        narrow(&line, Some(&Value::Bool(true))),
        FieldValue::Text("".into())
    );
    assert_eq!(
        narrow(&FieldKind::Flag, Some(&Value::from("yes"))),
        FieldValue::Flag(false)
    );
}

mod blocks {
    use super::super::actions::FieldValue;
    use super::super::block::FieldKey;
    use super::super::{OnMessage, OpenUiBlock};
    use crate::theme::{Detail, SkinId, Tokens};
    use gpui_kit::{TestAppContext, WindowHandle};
    use std::{cell::RefCell, rc::Rc};

    /// A block in a window of its own, and what it sent.
    fn open(
        source: &str,
        streaming: bool,
        cx: &mut TestAppContext,
    ) -> (WindowHandle<OpenUiBlock>, Rc<RefCell<Vec<String>>>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Tokens::resolve(SkinId::default(), Detail::Simple, &[]).install(cx);
        });
        let sent = Rc::new(RefCell::new(Vec::new()));
        let log = sent.clone();
        let on_message: OnMessage =
            Rc::new(move |text, _, _| log.borrow_mut().push(text.to_owned()));
        let source = source.to_owned();
        let window = cx.add_window(move |window, cx| {
            OpenUiBlock::new(&source, streaming, on_message, window, cx)
        });
        (window, sent)
    }

    fn key(form: Option<&str>, name: &str) -> FieldKey {
        FieldKey {
            form: form.map(Into::into),
            name: name.to_owned().into(),
        }
    }

    const LINES: &str = "root = Stack([head, form])\nhead = Heading(\"Pick a seat\")\nform = Form(\"seat\", [Input(\"row\", \"Row\", \"12\")], \"Choose\")";

    #[gpui_kit::test]
    fn a_form_keeps_what_was_typed_while_the_reply_streams_on(cx: &mut TestAppContext) {
        let (window, sent) = open(
            "root = Stack([head, form])\nhead = Heading(\"Pick a se",
            true,
            cx,
        );
        let seat = key(Some("seat"), "row");

        window
            .update(cx, |block, window, cx| {
                block.set_source(LINES, true, window, cx);
                // Buttons wait for the block to finish.
                block.submit(&"seat".into(), window, cx);
                assert!(sent.borrow().is_empty());

                block.set_source(LINES, false, window, cx);
                block.enter(&seat, FieldValue::Text("14".into()), window, cx);
                block.set_source(&format!("{LINES}\n"), false, window, cx);

                let field = block
                    .seen
                    .iter()
                    .find(|field| field.key == seat)
                    .expect("the field")
                    .clone();
                assert_eq!(block.value_of(&field), FieldValue::Text("14".into()));
                block.submit(&"seat".into(), window, cx);
            })
            .expect("the window");

        assert_eq!(*sent.borrow(), ["Form seat:\n- row: 14"]);
    }

    #[gpui_kit::test]
    fn a_form_sends_its_fields_in_the_order_they_draw(cx: &mut TestAppContext) {
        let (window, sent) = open(super::TRIP, false, cx);

        window
            .update(cx, |block, window, cx| {
                block.enter(
                    &key(Some("booking"), "seat"),
                    FieldValue::Text("window".into()),
                    window,
                    cx,
                );
                block.enter(
                    &key(Some("booking"), "name"),
                    FieldValue::Text("Grace".into()),
                    window,
                    cx,
                );
                block.enter(
                    &key(Some("booking"), "bag"),
                    FieldValue::Flag(false),
                    window,
                    cx,
                );
                block.submit(&"booking".into(), window, cx);
            })
            .expect("the window");

        assert_eq!(
            *sent.borrow(),
            ["Form booking:\n- seat: window\n- name: Grace\n- bag: no"]
        );
    }

    #[gpui_kit::test]
    fn a_bound_field_writes_its_variable_and_what_reads_it_follows(cx: &mut TestAppContext) {
        let forms = include_str!("../../../../../crates/openui/tests/corpus/forms.oui");
        let (window, sent) = open(forms, false, cx);

        window
            .update(cx, |block, window, cx| {
                block.enter(
                    &key(Some("order"), "name"),
                    FieldValue::Text("Grace".into()),
                    window,
                    cx,
                );
                block.enter(
                    &key(Some("order"), "gift"),
                    FieldValue::Flag(false),
                    window,
                    cx,
                );
                block.submit(&"order".into(), window, cx);
            })
            .expect("the window");

        assert_eq!(
            *sent.borrow(),
            ["Form order:\n- name: Grace\n- notes: \n- size: M\n- gift: no"]
        );
    }

    #[gpui_kit::test]
    fn only_the_open_tab_has_fields(cx: &mut TestAppContext) {
        let source = "root = Stack([Tabs([Tab(\"A\", [Input(\"a\", \"A\")]), Tab(\"B\", [Input(\"b\", \"B\")])])])";
        let (window, _) = open(source, false, cx);

        window
            .update(cx, |block, window, cx| {
                let names = |block: &OpenUiBlock| -> Vec<String> {
                    block
                        .seen
                        .iter()
                        .map(|field| field.key.name.to_string())
                        .collect()
                };
                assert_eq!(names(block), ["a"]);
                block.pick_tab("root.children.0".into(), 1, window, cx);
                assert_eq!(names(block), ["b"]);
            })
            .expect("the window");
    }
}
