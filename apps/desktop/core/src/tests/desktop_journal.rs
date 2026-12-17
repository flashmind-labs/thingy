use super::*;
use thingy_proto::desktop::{ActTiming, Acted};

fn opened(url: &str) -> Entry {
    Entry::OpenedPage { url: url.into() }
}

#[test]
fn a_rewind_takes_back_the_last_task_newest_step_first() {
    let mut journal = Journal::default();
    journal.begin(Some(7));
    journal.record(opened("https://github.com"));
    journal.record(Entry::Typed { pid: 9, chars: 5 });
    journal.end();

    assert_eq!(
        journal.rewind(),
        vec![
            Undo::UndoTyping { pid: 9 },
            Undo::ClosePage {
                url: "https://github.com".into()
            },
            Undo::BringBack { pid: 7 },
        ]
    );
    // It is taken back once.
    assert_eq!(journal.rewind(), Vec::new());
}

#[test]
fn rewinding_again_goes_a_task_further_back() {
    let mut journal = Journal::default();
    journal.record(Entry::Quit {
        app: "Slack".into(),
    });
    journal.begin(None);
    journal.record(opened("https://x.com"));
    // A new task ends the one going on.
    journal.begin(Some(3));
    let frame = Rect {
        x: 0.0,
        y: 25.0,
        width: 800.0,
        height: 600.0,
    };
    journal.record(Entry::Moved { pid: 3, frame });

    assert_eq!(
        journal.rewind(),
        vec![Undo::MoveBack { pid: 3, frame }, Undo::BringBack { pid: 3 }]
    );
    assert_eq!(
        journal.rewind(),
        vec![Undo::ClosePage {
            url: "https://x.com".into()
        }]
    );
    assert_eq!(
        journal.rewind(),
        vec![Undo::Reopen {
            app: "Slack".into()
        }]
    );
}

#[test]
fn a_task_that_only_looked_is_not_kept() {
    let mut journal = Journal::default();
    journal.record(opened("https://x.com"));
    journal.begin(Some(4));
    journal.end();

    // The rewind skips the task that changed nothing.
    assert_eq!(
        journal.rewind(),
        vec![Undo::ClosePage {
            url: "https://x.com".into()
        }]
    );
}

#[test]
fn only_pages_opened_and_text_typed_are_noted() {
    let done = |detail: &str| Reply::Done {
        detail: detail.into(),
    };
    let open = Request::Open {
        target: "https://github.com".into(),
    };

    assert_eq!(
        entry(&open, &done("Opened https://github.com."), None),
        Some(opened("https://github.com"))
    );
    // A tab brought forward was open already.
    assert_eq!(
        entry(
            &open,
            &done(
                "https://github.com was already open in Chrome, so its tab was brought to the front."
            ),
            None
        ),
        None
    );
    // An app opened is not a page.
    let app = Request::Open {
        target: "Notes".into(),
    };
    assert_eq!(entry(&app, &done("Opened Notes."), None), None);

    let typed = Request::Type {
        text: "héllo".into(),
    };
    assert_eq!(
        entry(&typed, &done("Typed 5 characters."), Some(2)),
        Some(Entry::Typed { pid: 2, chars: 5 })
    );
    assert_eq!(entry(&typed, &done("Typed."), None), None);
    let failed = Reply::Failed {
        reason: "no".into(),
        missing: None,
    };
    assert_eq!(entry(&typed, &failed, Some(2)), None);

    // Inside `Act`, by its detail.
    let act = Request::Act {
        action: Box::new(open),
        settle_ms: 100,
        max_elements: 10,
    };
    let acted = Reply::Acted(Acted {
        detail: "Opened https://github.com.".into(),
        screen: None,
        changed: true,
        timing: ActTiming::default(),
    });
    assert_eq!(
        entry(&act, &acted, None),
        Some(opened("https://github.com"))
    );
}
