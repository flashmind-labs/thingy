use super::*;
use strum::VariantArray;

fn base_args<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "eval-models",
        "--user",
        "u1",
        "--chat",
        "c1",
        "--prompt",
        "hi",
        "--models",
        "openrouter:vendor/model",
        "--out",
        "-",
    ];
    args.extend_from_slice(extra);
    args
}

#[test]
fn thinking_defaults_to_none_when_omitted() {
    let parsed = EvalArgs::try_parse_from(base_args(&[])).expect("parses");
    assert_eq!(parsed.thinking, None);
}

#[test]
fn thinking_accepts_every_reasoning_level() {
    for &level in ReasoningLevel::VARIANTS {
        let name = level.to_string();
        let parsed = EvalArgs::try_parse_from(base_args(&["--thinking", &name])).expect("parses");
        assert_eq!(parsed.thinking, Some(level));
    }
}

#[test]
fn thinking_rejects_unknown_levels() {
    let error = EvalArgs::try_parse_from(base_args(&["--thinking", "turbo"]))
        .err()
        .expect("unknown thinking level fails")
        .to_string();
    assert!(error.contains("possible values"), "{error}");
}
