use super::*;
use crate::voice::VoiceConfig;

#[test]
fn spoken_turns_and_their_resumptions_are_voice_turns() {
    let config = VoiceConfig::default();
    let model = &config.turn_model;
    assert_eq!(
        model.to_string(),
        "openrouter:deepseek/deepseek-v4.1-flash-1214"
    );
    assert_eq!(config.turn_thinking, ReasoningLevel::Low);
    assert_eq!(config.planner_thinking, ReasoningLevel::Off);

    assert_eq!(turn_kind(model, true, None), TurnKind::Voice);
    assert_eq!(turn_kind(model, false, None), TurnKind::Chat);
    assert_eq!(
        turn_kind(model, false, Some("openrouter:other/model")),
        TurnKind::Chat
    );
    assert_eq!(
        turn_kind(model, false, Some(&model.to_string())),
        TurnKind::Voice
    );
}

#[test]
fn the_voice_model_comes_from_the_config() {
    let config: VoiceConfig =
        toml::from_str("turn_model = \"openrouter:vendor/fast\"\nturn_thinking = \"off\"")
            .expect("a voice table");
    assert_eq!(config.turn_model.to_string(), "openrouter:vendor/fast");
    assert_eq!(config.turn_thinking, ReasoningLevel::Off);
}
