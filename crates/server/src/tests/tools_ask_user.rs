use super::*;

fn args(value: Value) -> Result<ChoiceAsk, String> {
    ask(serde_json::from_value(value).expect("args"))
}

#[test]
fn the_card_takes_two_to_six_distinct_labels() {
    let one = args(json!({ "question": "Which?", "options": [{ "label": "A" }] }));
    assert!(one.is_err());
    let seven: Vec<Value> = (0..7)
        .map(|i| json!({ "label": format!("Option {i}") }))
        .collect();
    assert!(args(json!({ "question": "Which?", "options": seven })).is_err());
    let twins = args(
        json!({ "question": "Which?", "options": [{ "label": "Work" }, { "label": "work" }] }),
    );
    assert!(twins.is_err());
    let blank = args(json!({ "question": " ", "options": [{ "label": "A" }, { "label": "B" }] }));
    assert!(blank.is_err());
    let empty_label =
        args(json!({ "question": "Which?", "options": [{ "label": " " }, { "label": "B" }] }));
    assert!(empty_label.is_err());

    let card = args(json!({
        "question": " Which account? ",
        "options": [{ "label": "  Work   mail ", "description": " Office " }, { "label": "Personal" }]
    }))
    .expect("a card");
    assert_eq!(card.question, "Which account?");
    assert_eq!(card.options[0].label, "Work mail");
    assert_eq!(card.options[0].description, "Office");
    assert_eq!(card.options[1].description, "");
    assert!(!card.multi_select);
}

#[test]
fn its_step_names_the_options_for_apps_without_cards() {
    let line = step_line(&json!({
        "question": "Which account?",
        "options": [{ "label": "Work" }, { "label": "Personal" }]
    }));
    assert_eq!(line, "Asking: Which account? (Work, Personal)");
    assert_eq!(step_line(&json!({})), "Asking you");
}

#[test]
fn the_result_keeps_the_card_and_its_answer() {
    let card = ChoiceAsk {
        question: "Which?".into(),
        options: vec![
            ChoiceOption {
                label: "A".into(),
                description: "first".into(),
            },
            ChoiceOption {
                label: "B".into(),
                description: String::new(),
            },
        ],
        multi_select: false,
    };
    let text = output(card, Chosen::Picked(vec!["A".into()]));
    assert_eq!(
        serde_json::from_str::<Value>(&text).expect("JSON"),
        json!({
            "type": "choice",
            "question": "Which?",
            "options": [{ "label": "A", "description": "first" }, { "label": "B" }],
            "multi_select": false,
            "picked": ["A"],
            "typed": null
        })
    );
}
