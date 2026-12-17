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
fn reads_what_models_write_around_commands() {
    let twelve = Line::Click {
        at: Spot::Element(12),
        button: MouseButton::Left,
        count: 1,
    };
    assert_eq!(line("- click #12"), twelve);
    assert_eq!(line("2. click #12"), twelve);
    assert_eq!(line("`click #12`"), twelve);
    assert_eq!(line("click(#12)"), twelve);
    assert_eq!(
        line("type \u{201c}hello\u{201d}"),
        Line::Type {
            into: None,
            text: "hello".into()
        }
    );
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
fn seeing_and_opening_end_a_pass() {
    assert!(line("open Notes").ends_pass());
    assert!(line("find \"x\"").ends_pass());
    assert!(!line("click #1").ends_pass());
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
fn a_say_line_is_a_command_not_streamed_words() {
    let mut reader = LineReader::default();

    assert_eq!(said(&reader.push("say \"Open")), "");
    let pieces = reader.push("ing Safari \\\"now\\\"\"\n");
    assert_eq!(said(&pieces), "");
    assert_eq!(
        lines(&pieces),
        vec![Line::Say("Opening Safari \"now\"".into())]
    );
}

#[test]
fn streams_prose_and_skips_fences() {
    let mut reader = LineReader::default();
    let mut all = Vec::new();

    for delta in [
        "```\n",
        "Sure",
        ", it is ",
        "3 pm.\n",
        "```\n",
        "click #2\n",
    ] {
        all.extend(reader.push(delta));
    }

    assert_eq!(said(&all), "Sure, it is 3 pm.");
    assert_eq!(
        lines(&all),
        vec![Line::Click {
            at: Spot::Element(2),
            button: MouseButton::Left,
            count: 1
        }]
    );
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
fn a_mangled_block_after_words_on_the_same_line_is_read_too() {
    // As the chat saved it: the calls tag lost a word and the parameter tag.
    let text = "Checking what's actually addressed to you first…<｜DSML｜ calls> <｜DSML｜ invoke name=\"screenshot\" string=\"true\">notifications list, whether the \"Review requested\" filter is active or empty</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>";

    for size in [1, 2, 3] {
        let pieces = stream(text, size);
        let said = said(&pieces);
        no_markup(&said);
        assert_eq!(said, "Checking what's actually addressed to you first…");
        assert_eq!(lines(&pieces), vec![review_screenshot()]);
    }
}

#[test]
fn ascii_bars_and_mac_tool_names_map_to_commands() {
    let text = "<|DSML|function_calls>\n<|DSML|invoke name=\"mac_click\">\n<|DSML|parameter name=\"element\" string=\"false\">12</|DSML|parameter>\n<|DSML|parameter name=\"button\" string=\"true\">right</|DSML|parameter>\n</|DSML|invoke>\n<|DSML|invoke name=\"mac_type\">\n<|DSML|parameter name=\"text\" string=\"true\">say \"hi\"</|DSML|parameter>\n</|DSML|invoke>\n</|DSML|function_calls>\n";
    let pieces = stream(text, 2);

    assert_eq!(said(&pieces), "");
    assert_eq!(
        lines(&pieces),
        vec![
            Line::Click {
                at: Spot::Element(12),
                button: MouseButton::Right,
                count: 1
            },
            Line::Type {
                into: None,
                text: "say \"hi\"".into()
            },
        ]
    );
}

#[test]
fn an_unknown_call_and_stray_tags_are_dropped() {
    let text = "Looking<｜end▁of▁sentence｜> now\n<｜DSML｜function_calls><｜DSML｜invoke name=\"chrome_read\"><｜DSML｜parameter name=\"tab\">3</｜DSML｜parameter></｜DSML｜invoke></｜DSML｜function_calls>\nsay \"a < b\"\n";
    let pieces = stream(text, 3);

    assert_eq!(said(&pieces), "Looking now");
    assert_eq!(lines(&pieces), vec![Line::Say("a < b".into())]);
}

#[test]
fn the_history_keeps_command_lines_not_markup() {
    let mut reader = LineReader::default();
    reader.push("<｜DSML｜invoke name=\"look\"></｜DSML｜invoke>");
    reader.finish();

    assert_eq!(reader.written().trim(), "look");
    assert_eq!(
        plain(
            "Done.<｜DSML｜function_calls><｜DSML｜invoke name=\"look\"></｜DSML｜invoke></｜DSML｜function_calls>"
        ),
        "Done.\n"
    );
}

#[test]
fn reads_page_lines() {
    assert_eq!(line("page"), Line::Page);
    assert_eq!(line("page click #7"), Line::PageClick(Spot::Element(7)));
    assert_eq!(
        line("page click \"Sign in\""),
        Line::PageClick(Spot::Named("Sign in".into()))
    );
    assert_eq!(
        line("page type #3 \"rust\" submit"),
        Line::PageType {
            at: Spot::Element(3),
            text: "rust".into(),
            submit: true
        }
    );
    assert_eq!(
        line("page type #3 \"rust\""),
        Line::PageType {
            at: Spot::Element(3),
            text: "rust".into(),
            submit: false
        }
    );
    assert!(line("page").ends_pass());
    assert!(!line("page click #7").ends_pass());
    assert!("page type #3".parse::<Line>().is_err());
    assert!("page scroll".parse::<Line>().is_err());
}

#[test]
fn reads_look_more_and_bracketed_numbers() {
    assert_eq!(line("look more"), Line::LookMore);
    assert_eq!(line("look all"), Line::LookMore);
    assert!(line("look more").ends_pass());
    assert!("look at the tweet".parse::<Line>().is_err());
    assert_eq!(
        line("click [55]"),
        Line::Click {
            at: Spot::Element(55),
            button: MouseButton::Left,
            count: 1
        }
    );
}

#[test]
fn run_takes_a_shell_command_and_ends_the_pass() {
    let run = line("run \"ls -la ~/Downloads\"");
    assert_eq!(run, Line::Run("ls -la ~/Downloads".into()));
    assert!(run.ends_pass());
    assert!("run".parse::<Line>().is_err());
}

#[test]
fn server_takes_a_command_for_thingys_own_server() {
    let server = line("server \"agent-browser open https://example.com\"");
    assert_eq!(
        server,
        Line::Server("agent-browser open https://example.com".into())
    );
    assert!(server.ends_pass());
    assert!("server".parse::<Line>().is_err());
}

#[test]
fn background_and_foreground_say_where_the_task_works() {
    assert_eq!(line("background"), Line::Work(Work::Background));
    assert_eq!(line("Foreground"), Line::Work(Work::Foreground));
    assert!(!line("background").ends_pass());
    assert!("background please".parse::<Line>().is_err());
}
