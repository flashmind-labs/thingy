use super::*;

fn choices() -> ModelChoices {
    let mut models = ModelChoices::only("openrouter:z-ai/glm-5.3-flash".parse().unwrap());
    models.choices.push(Choice {
        model: "openrouter:openai/gpt-6-luna".parse().unwrap(),
        name: "GPT-6 Luna".into(),
        input_price: Some(0.1),
        output_price: Some(0.5),
    });
    models
}

#[test]
fn older_apps_get_no_choices_and_the_server_pick() {
    let models = choices();
    let flash = models.default_model().clone();
    let shown = models.for_picker(&flash, ReasoningLevel::Low);

    assert!(shown.choices.is_empty());
    assert_eq!(shown.selected, flash.to_string());
    assert_eq!(shown.thinking, ReasoningLevel::Low);
    assert!(!shown.auto_available);
}
