use super::*;
use crate::protocol::desktop::{TableId, Tree};
use std::sync::Arc;

fn update(
    app: &str,
    window: Option<&str>,
    url: Option<&str>,
    focused: Option<&str>,
) -> ScreenUpdate {
    ScreenUpdate {
        seq: 1,
        tree: Tree {
            app: app.into(),
            window: window.map(Into::into),
            text: "[1] button \"Back\" @10,10".into(),
            elements: 1,
            truncated: false,
            table: Some(TableId(1)),
        },
        focused: focused.map(Into::into),
        url: url.map(Into::into),
        loading: false,
        noticed: Vec::new(),
        frame: None,
        held: None,
    }
}

const BAR: &str = "text field \"Address and search bar\" = \"github.com\"";

fn new_tab() -> ScreenUpdate {
    update(
        "Google Chrome",
        Some("New Tab"),
        Some("chrome://newtab/"),
        Some(BAR),
    )
}

fn github(loading: bool) -> ScreenUpdate {
    ScreenUpdate {
        loading,
        ..update(
            "Google Chrome",
            Some("GitHub"),
            Some("https://github.com/"),
            None,
        )
    }
}

fn wait(limit: u64, until: Until) -> Wait {
    Wait {
        limit: Duration::from_millis(limit),
        settle: Duration::from_millis(300),
        until,
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_load_waits_past_the_first_change_until_the_page_opened() {
    let screens = Arc::new(Screens::default());
    screens.push(new_tab());
    let before = screens.newest();
    let pushing = screens.clone();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        // The bar loses focus first: not yet the page.
        pushing.push(update(
            "Google Chrome",
            Some("New Tab"),
            Some("chrome://newtab/"),
            None,
        ));
        tokio::time::sleep(Duration::from_millis(600)).await;
        pushing.push(github(true));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        pushing.push(github(false));
    });

    let waited = screens
        .after(
            before.as_ref(),
            Action::Return.wait(before.as_ref().map(|s| &s.update)),
        )
        .await;

    assert_eq!(waited.how, How::Navigated);
    assert_eq!(waited.after.unwrap().update, github(false));
    // Loaded at 2000 ms, then 300 ms quiet.
    assert_eq!(waited.took.as_millis(), 2300);
}

#[tokio::test(start_paused = true)]
async fn changes_close_together_are_taken_as_one_once_the_screen_is_quiet() {
    let screens = Arc::new(Screens::default());
    screens.push(update("Notes", Some("Notes"), None, None));
    let before = screens.newest();
    let pushing = screens.clone();

    tokio::spawn(async move {
        for title in ["A", "B", "C"] {
            tokio::time::sleep(Duration::from_millis(100)).await;
            pushing.push(update("Notes", Some(title), None, None));
        }
    });

    let waited = screens.after(before.as_ref(), wait(1500, Until::Any)).await;

    assert_eq!(waited.how, How::Navigated);
    assert_eq!(
        waited.after.unwrap().update.tree.window.as_deref(),
        Some("C")
    );
    assert_eq!(waited.took.as_millis(), 600);
}

#[tokio::test(start_paused = true)]
async fn nothing_pushed_waits_out_the_limit_and_reads_as_nothing() {
    let screens = Screens::default();
    screens.push(new_tab());
    let before = screens.newest();

    let waited = screens.after(before.as_ref(), wait(800, Until::Any)).await;

    assert_eq!(waited.how, How::Nothing);
    assert!(waited.after.is_none());
    assert_eq!(waited.took.as_millis(), 800);
}

#[tokio::test(start_paused = true)]
async fn a_push_that_came_before_the_wait_began_counts() {
    let screens = Screens::default();
    screens.push(new_tab());
    let before = screens.newest();
    screens.push(github(false));

    let waited = screens
        .after(before.as_ref(), wait(5000, Until::Navigated))
        .await;

    assert_eq!(waited.how, How::Navigated);
    assert_eq!(waited.took.as_millis(), 300);
}

#[tokio::test(start_paused = true)]
async fn a_page_still_loading_at_the_limit_reads_as_loading() {
    let screens = Arc::new(Screens::default());
    screens.push(update(
        "Google Chrome",
        Some("GitHub"),
        Some("https://github.com/"),
        None,
    ));
    let before = screens.newest();
    let pushing = screens.clone();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        pushing.push(ScreenUpdate {
            loading: true,
            ..update(
                "Google Chrome",
                Some("GitHub"),
                Some("https://github.com/"),
                None,
            )
        });
    });

    // A click that started a load gets a page's time, not a click's.
    let waited = screens.after(before.as_ref(), wait(1500, Until::Any)).await;

    assert_eq!(waited.how, How::Loading);
    assert_eq!(waited.took, PAGE_LIMIT);
}

#[test]
fn return_in_a_browser_waits_for_a_page_and_elsewhere_for_a_key() {
    let chrome = new_tab();
    let notes = update("Notes", Some("Notes"), None, None);

    assert_eq!(Action::Return.wait(Some(&chrome)).limit, PAGE_LIMIT);
    assert_eq!(Action::Return.wait(Some(&chrome)).until, Until::Navigated);
    assert_eq!(Action::Return.wait(Some(&notes)).until, Until::Any);
    assert_eq!(Action::Open.wait(None).limit, PAGE_LIMIT);
    assert!(Action::Type.wait(Some(&notes)).limit < Duration::from_secs(1));
    assert_eq!(Action::key(&"return".parse().unwrap()), Action::Return);
    assert_eq!(Action::key(&"cmd+return".parse().unwrap()), Action::Key);
}

#[test]
fn the_address_bar_and_what_it_holds_are_read_from_the_focused_line() {
    assert_eq!(address_bar(&new_tab()), Some("github.com"));
    assert_eq!(
        address_bar(&update(
            "Notes",
            None,
            None,
            Some("text field \"Search\" = \"github.com\"")
        )),
        None
    );
    assert_eq!(web_address("github.com"), Some("https://github.com".into()));
    assert_eq!(
        web_address("https://github.com/x"),
        Some("https://github.com/x".into())
    );
    assert_eq!(web_address("rust traits"), None);
    assert_eq!(web_address("v1.2"), None);
}

#[test]
fn return_that_opened_nothing_is_tried_again_then_the_address_is_opened() {
    let before = Seen {
        version: 1,
        update: new_tab(),
        frame: None,
    };
    let nothing = Waited {
        after: None,
        took: PAGE_LIMIT,
        how: How::Nothing,
    };

    assert_eq!(retry(Some(&before), &nothing, 0), Some(Retry::Return));
    assert_eq!(
        retry(Some(&before), &nothing, 1),
        Some(Retry::Open("https://github.com".into()))
    );
    assert_eq!(retry(Some(&before), &nothing, 2), None);

    let opened = Waited {
        after: Some(Seen {
            version: 2,
            update: github(false),
            frame: None,
        }),
        took: Duration::from_millis(900),
        how: How::Navigated,
    };
    assert_eq!(retry(Some(&before), &opened, 0), None);

    // The suggestion list took the Return: the bar holds something else.
    let picked = Waited {
        after: Some(Seen {
            version: 2,
            update: update(
                "Google Chrome",
                Some("New Tab"),
                Some("chrome://newtab/"),
                Some("text field \"Address and search bar\" = \"github.com/login\""),
            ),
            frame: None,
        }),
        took: PAGE_LIMIT,
        how: How::Changed,
    };
    assert_eq!(retry(Some(&before), &picked, 0), None);
}

#[test]
fn the_feedback_says_what_changed() {
    let before = Seen {
        version: 1,
        update: new_tab(),
        frame: None,
    };
    let waited = Waited {
        after: Some(Seen {
            version: 2,
            update: github(false),
            frame: None,
        }),
        took: Duration::from_millis(1240),
        how: How::Navigated,
    };

    assert_eq!(
        feedback(Action::Return, Some(&before), &waited),
        "after 1240 ms the window is \"GitHub\"; the page is https://github.com/"
    );

    let finder = update("Finder", Some("Downloads"), None, None);
    let opened = Waited {
        after: Some(Seen {
            version: 2,
            update: ScreenUpdate {
                focused: Some("text field \"Search\"".into()),
                ..finder
            },
            frame: None,
        }),
        took: Duration::from_millis(400),
        how: How::Navigated,
    };
    assert_eq!(
        feedback(Action::Open, Some(&before), &opened),
        "after 400 ms Finder is in front (was Google Chrome); the window is \"Downloads\"; \
         focus is on text field \"Search\""
    );
}

#[test]
fn focus_back_on_an_element_that_reads_as_before_is_not_taken_for_a_change_to_it() {
    let liked = "check box \"12 Likes. Liked\"";
    let page = |focused: Option<&str>| ScreenUpdate {
        tree: Tree {
            text: format!("[1] tab \"Home / Example\" @80,20\n[2] {liked} @700,640"),
            elements: 2,
            ..update("Google Chrome", Some("Home / Example"), None, None).tree
        },
        ..update("Google Chrome", Some("Home / Example"), None, focused)
    };
    let before = Seen {
        version: 1,
        update: page(None),
        frame: None,
    };
    let waited = Waited {
        after: Some(Seen {
            version: 2,
            update: page(Some(liked)),
            frame: None,
        }),
        took: Duration::from_millis(700),
        how: How::Changed,
    };

    assert_eq!(
        feedback(Action::Click, Some(&before), &waited),
        "after 700 ms focus went back to check box \"12 Likes. Liked\", which reads as it \
         did before, so the action did not change it"
    );
}

#[test]
fn the_feedback_says_when_nothing_changed_and_why_that_may_be() {
    let before = Seen {
        version: 1,
        update: new_tab(),
        frame: None,
    };
    let nothing = Waited {
        after: None,
        took: PAGE_LIMIT,
        how: How::Nothing,
    };

    assert_eq!(
        feedback(Action::Return, Some(&before), &nothing),
        "nothing on the screen changed within 5000 ms; the address bar still shows \
         \"github.com\", so no page opened; write open with the full address instead"
    );

    let notes = Seen {
        version: 1,
        update: update("Notes", Some("Notes"), None, None),
        frame: None,
    };
    assert_eq!(
        feedback(Action::Click, Some(&notes), &nothing),
        "nothing on the screen changed within 5000 ms; the click may have missed or the app \
         ignored it; try another element, or look"
    );
}

#[tokio::test(start_paused = true)]
async fn an_update_without_a_picture_keeps_the_last_one_and_pixels_alone_are_a_change() {
    use crate::protocol::desktop::{Display, Frame};
    let frame = |seq| Frame {
        seq,
        jpeg: vec![seq as u8],
        width: 2,
        height: 1,
        display: Display::default(),
    };
    let screens = Screens::default();
    screens.push(ScreenUpdate {
        frame: Some(frame(1)),
        ..update("Notes", Some("Notes"), None, None)
    });
    screens.push(ScreenUpdate {
        focused: Some("text field \"Search\"".into()),
        ..update("Notes", Some("Notes"), None, None)
    });
    let before = screens.newest().unwrap();
    assert_eq!(before.frame.as_ref().map(|frame| frame.seq), Some(1));
    assert_eq!(before.update.frame, None);

    let waiting = screens.after(Some(&before), wait(1000, Until::Any));
    let pushing = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        screens.push(ScreenUpdate {
            frame: Some(frame(2)),
            ..before.update.clone()
        });
    };
    let (waited, ()) = tokio::join!(waiting, pushing);
    assert_eq!(waited.how, How::Pictured);
    assert_eq!(
        feedback(Action::Click, Some(&before), &waited),
        "after 400 ms the picture changed, the listed elements did not, so the click may not \
         have landed; look before clicking again"
    );
    assert_eq!(
        feedback(Action::Scroll, Some(&before), &waited),
        "after 400 ms the picture changed, the listed elements did not, so it did not scroll; \
         never say it scrolled"
    );
    assert!(unchanged(Action::Scroll, waited.how));
    // A click that only changed the picture, as a hover does, may not
    // have landed: the done after it is skipped.
    assert!(unchanged(Action::Click, waited.how));
    assert!(!unchanged(Action::Type, waited.how));

    // The same update again, with the same picture, is no change.
    let before = screens.newest().unwrap();
    let waiting = screens.after(Some(&before), wait(500, Until::Any));
    let pushing = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        screens.push(before.update.clone());
    };
    let (waited, ()) = tokio::join!(waiting, pushing);
    assert_eq!(waited.how, How::Nothing);
}

#[test]
fn a_scroll_or_click_that_changed_nothing_is_unchanged() {
    assert!(unchanged(Action::Scroll, How::Nothing));
    assert!(unchanged(Action::Click, How::Nothing));
    assert!(unchanged(Action::Return, How::Nothing));
    assert!(!unchanged(Action::Type, How::Nothing));
    assert!(!unchanged(Action::Scroll, How::Changed));
    assert!(!unchanged(Action::Click, How::Navigated));
}
