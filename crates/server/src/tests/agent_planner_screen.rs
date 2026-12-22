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
fn a_scroll_or_click_that_changed_nothing_is_unchanged() {
    assert!(unchanged(Action::Scroll, How::Nothing));
    assert!(unchanged(Action::Click, How::Nothing));
    assert!(unchanged(Action::Return, How::Nothing));
    assert!(!unchanged(Action::Type, How::Nothing));
    assert!(!unchanged(Action::Scroll, How::Changed));
    assert!(!unchanged(Action::Click, How::Navigated));
}
