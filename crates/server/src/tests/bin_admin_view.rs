use super::*;
use serde_json::json;

fn started(models: &[&str]) -> EvalEvent {
    EvalEvent::Started {
        prompt: "Find the invoice".to_owned(),
        chat: "chat-1".to_owned(),
        history: "the chat's history".to_owned(),
        thinking: Some(ReasoningLevel::High),
        models: models.iter().map(|model| (*model).to_owned()).collect(),
    }
}

fn totals() -> RunTotals {
    RunTotals {
        end: "replied".to_owned(),
        error: None,
        requests: 2,
        tokens_in: 1200,
        tokens_out: 80,
        cached: 1000,
        cost: Some(Decimal::new(123, 4)),
        seconds: 4.2,
    }
}

/// A board where model `a` thought, searched, tried to send and is still going.
fn busy() -> (Board, Instant) {
    let now = Instant::now();
    let mut board = Board::default();

    for event in [
        started(&["a", "b"]),
        EvalEvent::Thinking {
            model: "a".to_owned(),
            delta: "first I look\nfor the invoice in mail and then I check the date".to_owned(),
        },
        EvalEvent::Call {
            model: "a".to_owned(),
            id: "1".to_owned(),
            name: "mail_search".to_owned(),
            args: json!({"query": "invoice"}),
        },
        EvalEvent::Result {
            model: "a".to_owned(),
            id: "1".to_owned(),
            outcome: CallOutcome::Ran,
            args: json!({"query": "invoice"}),
        },
        EvalEvent::Call {
            model: "a".to_owned(),
            id: "2".to_owned(),
            name: "mail_send".to_owned(),
            args: json!({}),
        },
        EvalEvent::Result {
            model: "a".to_owned(),
            id: "2".to_owned(),
            outcome: CallOutcome::Blocked,
            args: json!({"to": "someone@example.com"}),
        },
    ] {
        board.apply(event, now);
    }

    (board, now)
}

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|line| line.text.as_str()).collect()
}

#[test]
fn a_running_block_shows_its_calls_and_dim_thinking_within_the_width() {
    let (board, now) = busy();
    let lines = board.region(30, 20, now);

    assert!(
        lines.iter().all(|line| line.text.chars().count() <= 30),
        "{lines:?}"
    );
    assert_eq!(lines[0].tone, Tone::Bold);
    assert!(lines[0].text.starts_with("a  0 s, 2 calls"), "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|line| line.text.contains("ran") && line.text.contains("mail_search"))
    );
    assert!(lines.iter().any(|line| line.text.contains("NOT DONE")));
    assert!(
        lines
            .iter()
            .any(|line| line.tone == Tone::Dim && line.text.contains("date"))
    );
    assert_eq!(
        lines.last().map(|line| line.text.as_str()),
        Some("b  waiting")
    );
}

#[test]
fn the_region_never_runs_past_the_rows() {
    let (board, now) = busy();

    for rows in 1..6 {
        assert!(board.region(40, rows, now).len() <= rows);
    }
}

#[test]
fn a_finished_run_keeps_calls_what_it_would_have_sent_and_the_reply() {
    let (mut board, now) = busy();
    board.apply(
        EvalEvent::Reply {
            model: "a".to_owned(),
            delta: "I found it.".to_owned(),
        },
        now,
    );
    board.apply(
        EvalEvent::Done {
            model: "a".to_owned(),
            totals: totals(),
        },
        now,
    );

    let block = board.final_block("a", true);
    let text = texts(&block).join("\n");
    assert!(
        text.starts_with("== a: replied, 2 calls, 1 not done"),
        "{text}"
    );
    assert!(text.contains("mail_search"), "{text}");
    assert!(text.contains("\"to\": \"someone@example.com\""), "{text}");
    assert!(text.contains("I found it."), "{text}");
    assert!(
        !text.contains("invoice in mail"),
        "the thinking is hidden: {text}"
    );
    assert!(text.contains("$0.0123, 4.2 s"), "{text}");

    let plain = texts(&board.final_block("a", false)).join("\n");
    assert!(!plain.contains("mail_search"), "{plain}");

    // Only `b` is left in the live region.
    let left = board.region(40, 10, now);
    assert_eq!(texts(&left), vec!["b  waiting"]);
}

#[test]
fn plain_output_has_no_terminal_codes() {
    let mut out = Vec::new();
    let mut view = View::new(&mut out, Mode::Plain);

    view.event(started(&["a"])).unwrap();
    view.event(EvalEvent::Thinking {
        model: "a".to_owned(),
        delta: "hmm".to_owned(),
    })
    .unwrap();
    view.event(EvalEvent::Call {
        model: "a".to_owned(),
        id: "1".to_owned(),
        name: "mail_send".to_owned(),
        args: json!({}),
    })
    .unwrap();
    view.event(EvalEvent::Result {
        model: "a".to_owned(),
        id: "1".to_owned(),
        outcome: CallOutcome::Blocked,
        args: json!({"to": "x"}),
    })
    .unwrap();
    view.event(EvalEvent::Done {
        model: "a".to_owned(),
        totals: totals(),
    })
    .unwrap();
    view.finish().unwrap();
    drop(view);

    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains('\u{1b}'), "{text:?}");
    assert!(!text.contains("hmm"), "{text}");
    assert!(text.contains("Thinking: high"), "{text}");
    assert!(
        text.contains("[a] NOT DONE mail_send {\"to\":\"x\"}"),
        "{text}"
    );
    assert!(text.contains("== a: replied"), "{text}");
}
