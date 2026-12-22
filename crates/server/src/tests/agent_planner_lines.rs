use super::*;

fn line(text: &str) -> Line {
    text.parse()
        .unwrap_or_else(|e| panic!("{text:?} should parse: {e}"))
}

fn said(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Said(words) => Some(words.as_str()),
            Piece::Line { .. } => None,
        })
        .collect()
}

fn lines(pieces: &[Piece]) -> Vec<Line> {
    pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Line { line: Ok(line), .. } => Some(line.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn clicks_by_number_or_name() {
    assert_eq!(
        line("click #12"),
        Line::Click {
            at: Spot::Element(12),
            button: MouseButton::Left,
            count: 1
        }
    );
    assert_eq!(
        line("click \"Save\" right"),
        Line::Click {
            at: Spot::Named("Save".into()),
            button: MouseButton::Right,
            count: 1
        }
    );
    assert_eq!(
        line("double #3"),
        Line::Click {
            at: Spot::Element(3),
            button: MouseButton::Left,
            count: 2
        }
    );
    assert!("click".parse::<Line>().is_err());
    assert!("click #4 sideways".parse::<Line>().is_err());
}

#[test]
fn types_presses_scrolls_and_opens() {
    assert_eq!(
        line(r#"type #4 "Lunch at \"Luigi's\"\nTomorrow""#),
        Line::Type {
            into: Some(Spot::Element(4)),
            text: "Lunch at \"Luigi's\"\nTomorrow".into()
        }
    );
    assert_eq!(
        line("press cmd+shift+t"),
        Line::Press("cmd+shift+t".parse().unwrap())
    );
    assert_eq!(line("press cmd t"), Line::Press("cmd+t".parse().unwrap()));
    assert!("press hyper+t".parse::<Line>().is_err());
    assert_eq!(
        line("scroll down"),
        Line::Scroll {
            at: None,
            dx: 0,
            dy: 5
        }
    );
    assert_eq!(
        line("scroll up 3 #7"),
        Line::Scroll {
            at: Some(Spot::Element(7)),
            dx: 0,
            dy: -3
        }
    );
    assert_eq!(
        line("scroll down 900"),
        Line::Scroll {
            at: None,
            dx: 0,
            dy: 50
        }
    );
    assert!("scroll sideways".parse::<Line>().is_err());
    assert_eq!(line("open \"Safari\""), Line::Open("Safari".into()));
    assert_eq!(
        line("open https://example.com/a?b=c"),
        Line::Open("https://example.com/a?b=c".into())
    );
}

#[test]
fn reads_seeing_talking_and_ending() {
    assert_eq!(line("look"), Line::Look);
    assert_eq!(line("find \"Send\""), Line::Find("Send".into()));
    assert_eq!(line("screenshot"), Line::Screenshot(String::new()));
    assert_eq!(line("see"), Line::See(String::new()));
    assert_eq!(line("see \"the posts\""), Line::See("the posts".into()));
    assert!(line("see").ends_pass());
    assert_eq!(line("wait 300"), Line::Wait(Duration::from_millis(300)));
    assert_eq!(line("wait 99999"), Line::Wait(MAX_WAIT));
    assert_eq!(line("done"), Line::Done(None));
    assert_eq!(
        line("done \"Opened it\""),
        Line::Done(Some("Opened it".into()))
    );
    assert_eq!(
        line("task \"reply to Anna\""),
        Line::Task("reply to Anna".into())
    );
    assert!("dance".parse::<Line>().is_err());
}

#[test]
fn runs_each_line_once_its_newline_arrives() {
    let mut reader = LineReader::default();

    assert!(lines(&reader.push("click #1")).is_empty());
    let pieces = reader.push("2\npress ret");
    assert_eq!(
        lines(&pieces),
        vec![Line::Click {
            at: Spot::Element(12),
            button: MouseButton::Left,
            count: 1
        }]
    );
    assert_eq!(
        lines(&reader.push("urn\n")),
        vec![Line::Press("return".parse().unwrap())]
    );
    // The last line counts without its newline.
    reader.push("done");
    assert_eq!(lines(&reader.finish()), vec![Line::Done(None)]);
}

#[test]
fn a_bad_command_line_says_why() {
    let mut reader = LineReader::default();
    let pieces = reader.push("click nowhere\n");

    match pieces.as_slice() {
        [Piece::Line { raw, line: Err(_) }] => assert_eq!(raw, "click nowhere"),
        other => panic!("expected one rejected line, got {other:?}"),
    }
}

/// Feeds `text` to a reader a few characters at a time.
fn stream(text: &str, size: usize) -> Vec<Piece> {
    let chars: Vec<char> = text.chars().collect();
    let mut reader = LineReader::default();
    let mut pieces = Vec::new();

    for chunk in chars.chunks(size) {
        pieces.extend(reader.push(&chunk.iter().collect::<String>()));
    }

    pieces.extend(reader.finish());
    pieces
}

fn no_markup(said: &str) {
    for mark in ["<", ">", "｜", "|", "DSML"] {
        assert!(!said.contains(mark), "{said:?} shows {mark:?}");
    }
}

/// What the user saw in live mode, from the middle of its parameter tag on.
const LEAKED: &str = "string=\"true\">notifications list, whether the \"Review requested\" filter is active or empty</｜DSML｜parameter> </｜DSML｜invoke> </｜DSML｜function_calls>";

fn review_screenshot() -> Line {
    Line::Screenshot(
        "notifications list, whether the \"Review requested\" filter is active or empty".into(),
    )
}

#[test]
fn a_deepseek_call_block_becomes_its_command_and_is_never_shown() {
    let text = format!(
        "say \"Checking what's addressed to you first\"\n<｜DSML｜function_calls>\n<｜DSML｜invoke name=\"screenshot\">\n<｜DSML｜parameter name=\"looking_for\" {LEAKED}\ndone \"Nothing urgent\"\n"
    );

    for size in [1, 2, 3, 7] {
        let pieces = stream(&text, size);
        let said = said(&pieces);
        no_markup(&said);
        assert_eq!(said, "");
        assert_eq!(
            lines(&pieces),
            vec![
                Line::Say("Checking what's addressed to you first".into()),
                review_screenshot(),
                Line::Done(Some("Nothing urgent".into())),
            ],
            "chunks of {size}"
        );
    }
}

#[test]
fn an_unknown_call_and_stray_tags_are_dropped() {
    let text = "Looking<｜end▁of▁sentence｜> now\n<｜DSML｜function_calls><｜DSML｜invoke name=\"chrome_read\"><｜DSML｜parameter name=\"tab\">3</｜DSML｜parameter></｜DSML｜invoke></｜DSML｜function_calls>\nsay \"a < b\"\n";
    let pieces = stream(text, 3);

    assert_eq!(said(&pieces), "Looking now");
    assert_eq!(lines(&pieces), vec![Line::Say("a < b".into())]);
}
