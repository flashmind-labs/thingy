use super::*;

fn texts(text: &str) -> Vec<(&str, bool)> {
    clauses(text)
        .into_iter()
        .map(|c| (c.text, c.closed))
        .collect()
}

fn run(ahead: &mut Ahead, said: &str) -> Vec<String> {
    match ahead.hear(said) {
        Heard::Run(run) => run,
        Heard::Retract(c) => panic!("expected clauses to run, got a retract ({c:?})"),
    }
}

#[test]
fn clauses_split_on_then_in_english() {
    assert_eq!(
        texts("open the calculator, then open Chess, then"),
        vec![("open the calculator", true), ("open Chess", true)]
    );
    assert_eq!(
        texts("Open Safari and then scroll down. Next tab"),
        vec![
            ("Open Safari", true),
            ("scroll down.", true),
            ("Next tab", false)
        ]
    );
    assert_eq!(
        texts("open Notes after that zoom in"),
        vec![("open Notes", true), ("zoom in", false)]
    );
}

#[test]
fn clauses_split_on_luego_in_spanish() {
    assert_eq!(
        texts("abre la calculadora y luego abre Notas, después"),
        vec![("abre la calculadora", true), ("abre Notas", true)]
    );
    assert_eq!(
        texts("Abre Safari. Después de eso baja"),
        vec![("Abre Safari.", true), ("baja", false)]
    );
}

#[test]
fn a_clause_is_open_until_something_ends_it() {
    assert_eq!(
        texts("open the calculator"),
        vec![("open the calculator", false)]
    );
    assert_eq!(
        texts("open the calculator."),
        vec![("open the calculator.", true)]
    );
    // "then" said last ends its own sentence: it joins nothing.
    assert_eq!(texts("and then."), vec![("and then.", true)]);
    assert_eq!(texts("then open Mail"), vec![("open Mail", false)]);
    assert_eq!(texts(""), vec![]);
}

#[test]
fn corrections_in_english_and_spanish() {
    assert_eq!(
        correction("no wait, Notes instead"),
        Some(Correction::Replace)
    );
    assert_eq!(correction("I mean Notes"), Some(Correction::Replace));
    assert_eq!(
        correction("open chess no wait notes"),
        Some(Correction::Replace)
    );
    assert_eq!(
        correction("no, espera, mejor Notas"),
        Some(Correction::Replace)
    );
    assert_eq!(correction("quiero decir Notas"), Some(Correction::Replace));
    assert_eq!(correction("stop"), Some(Correction::Stop));
    assert_eq!(correction("Cancel that."), Some(Correction::Stop));
    assert_eq!(correction("para ya"), Some(Correction::Stop));
    assert_eq!(correction("open Chess"), None);
    assert_eq!(correction("abre el meaning de la palabra"), None);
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
fn spanish_clauses_run_ahead_too() {
    let mut ahead = Ahead::default();
    assert_eq!(
        run(&mut ahead, "abre la calculadora y luego baja y luego"),
        vec!["abre la calculadora", "baja"]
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
fn stop_takes_back_what_has_not_run() {
    let mut ahead = Ahead::default();
    run(&mut ahead, "open Safari, then");
    assert_eq!(
        ahead.hear("open Safari, then stop"),
        Heard::Retract(Correction::Stop)
    );
}

#[test]
fn a_transcript_that_changed_a_clause_sent_is_a_correction() {
    let mut ahead = Ahead::default();
    run(&mut ahead, "open Notes, then");
    assert_eq!(
        ahead.hear("open Notion, then zoom in, then"),
        Heard::Retract(Correction::Replace)
    );
}

#[test]
fn a_correction_with_nothing_sent_only_holds() {
    let mut ahead = Ahead::default();
    assert!(run(&mut ahead, "no wait, open Safari, then open Notes, then").is_empty());
    assert!(!ahead.any());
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

#[test]
fn after_a_correction_the_whole_turn_goes_with_what_ran() {
    let done = vec!["open the calculator".to_owned()];
    assert_eq!(
        rest(
            "Open the calculator, then open Chess, no wait, Notes instead.",
            &done,
            Some(Correction::Replace)
        ),
        Rest::Send(
            "Open the calculator, then open Chess, no wait, Notes instead.\n\n(Already done \
             while I was speaking: open the calculator.)"
                .into()
        )
    );
    assert_eq!(
        rest(
            "Open the calculator, then stop",
            &done,
            Some(Correction::Stop)
        ),
        Rest::Stopped
    );
}
