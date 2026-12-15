use super::*;

const DONE: &[(&str, &str)] = &[("done", "Is the request done?")];

#[test]
fn reads_the_first_json_object_and_keeps_chances_within_bounds() {
    let judged = parse(
        "Sure: {\"done\": 0.82, \"why\": \"the post shows as liked\"} ok",
        DONE,
    )
    .unwrap();
    assert_eq!(judged.chance("done"), 0.82);
    assert_eq!(judged.why, "the post shows as liked");

    let judged = parse("{\"done\": 3, \"other\": 1}", DONE).unwrap();
    assert_eq!(judged.chance("done"), 1.0);
    assert_eq!(judged.chance("other"), 0.0);
    assert_eq!(judged.why, "");

    // A yes or no reads as certain.
    assert_eq!(
        parse("{\"done\": false}", DONE).unwrap().chance("done"),
        0.0
    );
}

#[test]
fn a_reply_without_the_answers_fails() {
    assert!(parse("I think it is done", DONE).is_err());
    assert!(parse("{\"why\": \"nothing\"}", DONE).is_err());
    assert!(parse("{\"done\": }", DONE).is_err());
}
