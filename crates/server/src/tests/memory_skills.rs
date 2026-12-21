use super::*;

#[test]
fn reads_fenced_answers() {
    let answer = "```json\n{\"changes\":[{\"op\":\"create\",\"name\":\"Book padel\",\"description\":\"Booking a court\",\"body\":\"1. Ask\"},{\"op\":\"update\",\"name\":\"Plan trips\",\"body\":\"2. Go\"}]}\n```";
    assert_eq!(
        parse_ops(answer).unwrap(),
        [
            SkillOp::Create {
                name: "Book padel".into(),
                description: "Booking a court".into(),
                body: "1. Ask".into(),
            },
            SkillOp::Update {
                name: "Plan trips".into(),
                description: None,
                body: "2. Go".into(),
            },
        ]
    );
    assert!(parse_ops("{\"changes\":[]}").unwrap().is_empty());
    assert!(parse_ops("nothing to learn").is_err());
    assert!(parse_ops("} nothing to learn {").is_err());
}

#[test]
fn builtin_openui_skill_is_listed_on_desktop_only_and_case_insensitive() {
    let openui = builtin("OpenUI").expect("openui builtin exists");
    assert_eq!(openui.name, "openui");
    assert!(openui.body.contains("Map("));
    assert!(openui.body.contains("Pin("));
    assert!(openui.body.contains("Image("));
    assert!(builtin("unknown-skill").is_none());

    let desktop = index(INDEX_HEADER, &[], true).expect("desktop lists openui");
    assert!(desktop.contains("- openui:"));

    assert!(index(INDEX_HEADER, &[], false).is_none());
}
