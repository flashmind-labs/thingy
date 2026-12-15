use super::*;

/// Chrome with `title` in front at `address`.
fn chrome(title: &str, address: &str) -> Tree {
    Tree {
        app: "Chrome".into(),
        window: Some(format!("{title} - Google Chrome")),
        text: format!(
            "window \"{title} - Google Chrome\"\n  [5] text field \"Address and search bar\" \
             value=\"{address}\" @543,93\n  [36] radio button \"GitHub\" @166,50"
        ),
        elements: 2,
        truncated: false,
        table: None,
    }
}

fn press(keys: &str) -> KeyPress {
    keys.parse().unwrap()
}

fn closing<'a>(words: &'a str, front: &'a Tree) -> Closing<'a> {
    Closing {
        words,
        front: Some(front),
        closed: 0,
        closed_before: false,
    }
}

#[test]
fn keys_that_close_more_than_a_tab_need_the_words() {
    let front = chrome("Explore / X", "x.com/explore");

    for keys in ["cmd+q", "cmd+shift+w", "cmd+option+w", "cmd+shift+q"] {
        for words in ["Close it. Okay.", "Close GitHub.", "Now close this screen."] {
            let refused = refusal(&press(keys), &closing(words, &front));
            assert!(
                refused.is_some_and(|why| why.starts_with("refused")),
                "{keys} {words}"
            );
        }
    }

    assert_eq!(
        refusal(&press("cmd+q"), &closing("quit Chrome", &front)),
        None
    );
    assert_eq!(
        refusal(&press("cmd+shift+w"), &closing("close this window", &front)),
        None
    );
    // Other keys are not this guard's business.
    assert_eq!(refusal(&press("cmd+shift+t"), &closing("", &front)), None);
}

#[test]
fn a_named_tab_closes_only_when_it_is_in_front() {
    let github = chrome("Notifications", "github.com/notifications");
    let x = chrome("Home / X", "x.com/home");

    // The address names GitHub even where the title does not.
    assert_eq!(
        refusal(&press("cmd+w"), &closing("Close GitHub.", &github)),
        None
    );
    // A tab strip listing GitHub is not GitHub in front.
    let refused = refusal(&press("cmd+w"), &closing("Close GitHub.", &x)).unwrap();
    assert!(refused.contains("Home / X"), "{refused}");
    // Each tab it names may go, checked each time.
    let second = Closing {
        closed: 1,
        ..closing("Close GitHub.", &github)
    };
    assert_eq!(refusal(&press("cmd+w"), &second), None);
}

#[test]
fn close_it_after_a_close_asks_instead() {
    let front = chrome("OpenAI Platform", "platform.openai.com");
    let after = Closing {
        closed_before: true,
        ..closing("Close it. Okay.", &front)
    };

    let refused = refusal(&press("cmd+w"), &after).unwrap();
    assert!(refused.contains("ask the user"), "{refused}");

    // Without a close before, "close this" is the front tab, once.
    let fresh = closing("Now close this screen.", &front);
    assert_eq!(refusal(&press("cmd+w"), &fresh), None);
    let again = Closing { closed: 1, ..fresh };
    // "that one too" names no tab either.
    assert_eq!(
        refusal(&press("cmd+w"), &closing("close that one too", &front)),
        None
    );
    assert!(refusal(&press("cmd+w"), &again).is_some());
    // Unless they asked for several.
    let several = Closing {
        closed: 1,
        ..closing("close these tabs", &front)
    };
    assert_eq!(refusal(&press("cmd+w"), &several), None);
}

#[test]
fn close_this_tab_closes_the_front_tab_whatever_else_was_said() {
    let front = chrome("Home / Example", "example.com/home");

    for words in [
        "No, close this tab.",
        "Wait, actually close the current tab",
        "No, cierra esta pestaña.",
        "Nee, sluit dit tabblad.",
    ] {
        assert_eq!(
            refusal(&press("cmd+w"), &closing(words, &front)),
            None,
            "{words}"
        );
        // An explicit "this tab" is no bare "close it", even after a close.
        let after = Closing {
            closed_before: true,
            ..closing(words, &front)
        };
        assert_eq!(refusal(&press("cmd+w"), &after), None, "{words}");
        // Still one tab.
        let again = Closing {
            closed: 1,
            ..closing(words, &front)
        };
        assert!(refusal(&press("cmd+w"), &again).is_some(), "{words}");
    }

    // A reply word before an unnamed close names no tab either.
    assert_eq!(
        refusal(&press("cmd+w"), &closing("No, close it.", &front)),
        None
    );
}

#[test]
fn only_cmd_w_closes_a_tab() {
    assert!(closes_tab(&press("cmd+w")));
    assert!(!closes_tab(&press("cmd+shift+w")));
    assert!(!closes_tab(&press("w")));
}
