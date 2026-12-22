use super::*;

fn run(ahead: &mut Ahead, said: &str) -> Vec<String> {
    match ahead.hear(said) {
        Heard::Run(run) => run,
        Heard::Retract(c) => panic!("expected clauses to run, got a retract ({c:?})"),
    }
}

#[test]
fn whole_instant_clauses_run_in_order_as_heard() {
    let mut ahead = Ahead::default();
    assert!(run(&mut ahead, "open the calculator").is_empty());
    assert_eq!(
        run(&mut ahead, "open the calculator, then"),
        vec!["open the calculator"]
    );
    assert!(run(&mut ahead, "open the calculator, then open Chess").is_empty());
    assert_eq!(
        run(
            &mut ahead,
            "open the calculator, then open Chess, then scroll down, then"
        ),
        vec!["open Chess", "scroll down"]
    );
    // Words settling with punctuation are the same clauses: nothing again.
    assert!(
        run(
            &mut ahead,
            "Open the calculator, then open Chess, then scroll down,"
        )
        .is_empty()
    );
}

#[test]
fn a_clause_that_is_no_instant_command_holds_the_rest() {
    let mut ahead = Ahead::default();
    // Clicking a named button may need the user's OK: it and all after it
    // wait for the end of the turn, in order.
    assert_eq!(
        run(
            &mut ahead,
            "open Mail, then click send, then open Notes, then"
        ),
        vec!["open Mail"]
    );
    assert!(
        run(
            &mut ahead,
            "open Mail, then click send, then open Notes, then zoom in."
        )
        .is_empty()
    );
}

#[test]
fn questions_and_requests_never_run_ahead() {
    for said in [
        "what is on my calendar today? then",
        "reply to Anna that I am late, then",
        "delete the last email, then",
        "type hello world, then",
        "send it, then",
    ] {
        let mut ahead = Ahead::default();
        assert!(run(&mut ahead, said).is_empty(), "{said}");
        assert!(!ahead.any());
    }
}

#[test]
fn a_correction_takes_back_what_has_not_run() {
    let mut ahead = Ahead::default();
    assert_eq!(
        run(&mut ahead, "open the calculator, then"),
        vec!["open the calculator"]
    );
    assert_eq!(
        ahead.hear("open the calculator, then open Chess no wait"),
        Heard::Retract(Correction::Replace)
    );
    // Nothing more runs ahead in this turn.
    assert!(
        run(
            &mut ahead,
            "open the calculator, then open Chess no wait, Notes instead, then zoom in, then"
        )
        .is_empty()
    );
}

#[test]
fn the_rest_leaves_out_what_ran() {
    let done = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();

    assert_eq!(
        rest(
            "Open the calculator, then open Chess.",
            &done(&["open the calculator", "open Chess"]),
            None
        ),
        Rest::Nothing
    );
    assert_eq!(
        rest("Open Mail, then click send.", &done(&["open Mail"]), None),
        Rest::Send("click send.".into())
    );
    assert_eq!(
        rest(
            "abre Safari y luego busca el tiempo",
            &done(&["abre Safari"]),
            None
        ),
        Rest::Send("busca el tiempo".into())
    );
    assert_eq!(
        rest("Open Safari, then stop.", &done(&["open Safari"]), None),
        Rest::Stopped
    );
    assert_eq!(
        rest("What time is it?", &[], None),
        Rest::Send("What time is it?".into())
    );
}
