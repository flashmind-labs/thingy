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
fn auto_takes_only_offered_models_in_choice_order() {
    let luna: Model = "openrouter:openai/gpt-6-luna".parse().unwrap();
    let flash: Model = "openrouter:z-ai/glm-5.3-flash".parse().unwrap();
    let gone: Model = "openrouter:retired/model".parse().unwrap();
    let models = choices().with_auto(HashMap::from([
        (luna.clone(), "Demanding work".to_owned()),
        (flash.clone(), "Quick lookups".to_owned()),
        (gone, "Anything".to_owned()),
    ]));
    let auto: Vec<_> = models.auto().iter().map(|a| &a.model).collect();
    assert_eq!(auto, [&flash, &luna]);
    assert_eq!(models.auto()[1].name, "GPT-6 Luna");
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
