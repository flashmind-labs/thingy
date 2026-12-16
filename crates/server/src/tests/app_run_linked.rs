use super::*;
use crate::protocol::desktop::{Page, TabId};
use std::cell::RefCell;

fn tab(id: i64, url: &str, window: u32, active: bool) -> Tab {
    Tab {
        id: TabId(id),
        title: String::new(),
        url: url.to_owned(),
        window,
        active,
    }
}

fn url(address: &str) -> Url {
    Url::parse(address).expect("a test address")
}

#[test]
fn links_are_the_web_addresses_in_the_message() {
    let found = links(
        "what granola is best here? https://www.shop.example/#b926/fullscreen/m=and&q=granola, \
         also see (https://example.com/a). mailto:x@example.com ftp://example.com/f",
    );
    let found: Vec<&str> = found.iter().map(Url::as_str).collect();
    assert_eq!(
        found,
        [
            "https://www.shop.example/#b926/fullscreen/m=and&q=granola",
            "https://example.com/a"
        ]
    );
    assert!(links("no link here").is_empty());
}

#[test]
fn the_tab_at_the_exact_address_wins_over_the_same_page() {
    let tabs = [
        tab(1, "https://shop.example/#home", 1, true),
        tab(2, "https://www.shop.example/#b926/list?q=granola", 2, false),
    ];
    let link = url("https://www.shop.example/#b926/list?q=granola");
    assert_eq!(open_tab(&tabs, &link).map(|t| t.id), Some(TabId(2)));
}

#[test]
fn the_same_page_with_another_fragment_matches_the_active_tab_first() {
    let tabs = [
        tab(1, "https://example.com/docs/#setup", 2, false),
        tab(2, "http://www.example.com/docs#intro", 1, true),
        tab(3, "https://example.com/other", 1, false),
    ];
    let link = url("https://example.com/docs");
    assert_eq!(open_tab(&tabs, &link).map(|t| t.id), Some(TabId(2)));
    assert!(open_tab(&tabs, &url("https://example.com/docs?page=2")).is_none());
    assert!(open_tab(&[tab(4, "chrome://newtab/", 1, true)], &link).is_none());
}

fn page() -> Page {
    Page {
        tab: TabId(2),
        title: "Granola".to_owned(),
        url: "https://shop.example/#b926".to_owned(),
        text: "[1] link \"Granola One Day 300g\"".to_owned(),
        truncated: false,
    }
}

#[tokio::test]
async fn a_linked_page_open_in_chrome_is_read_from_its_tab() {
    let asked = RefCell::new(Vec::new());
    let ask = |request: Request, wait: Duration| {
        asked.borrow_mut().push((request.clone(), wait));
        async move {
            Ok(match request {
                Request::BrowserTabs {} => Reply::Tabs {
                    tabs: vec![
                        tab(1, "https://mail.example.com/", 1, true),
                        tab(2, "https://shop.example/#b926", 1, false),
                    ],
                },
                _ => Reply::Page(page()),
            })
        }
    };

    let part = read("is this one good? https://shop.example/#b926", ask).await;

    let Some(ContentPart::Text { text }) = part else {
        panic!("expected the page as text, got {part:?}");
    };
    assert!(text.contains("open in their Chrome"), "{text}");
    assert!(text.contains("Tab 2: \"Granola\""), "{text}");
    assert!(text.contains("Granola One Day 300g"), "{text}");
    assert_eq!(
        asked.into_inner(),
        [
            (Request::BrowserTabs {}, TABS_WAIT),
            (
                Request::BrowserRead {
                    tab: Some(TabId(2)),
                    max_chars: PAGE_CHARS
                },
                READ_WAIT
            )
        ]
    );
}

#[tokio::test]
async fn nothing_is_asked_without_a_link_and_nothing_is_read_when_it_is_not_open() {
    let asked = RefCell::new(0);
    let ask = |_: Request, _: Duration| {
        *asked.borrow_mut() += 1;
        async {
            Ok(Reply::Tabs {
                tabs: vec![tab(1, "https://mail.example.com/", 1, true)],
            })
        }
    };

    assert!(read("what about this page?", &ask).await.is_none());
    assert_eq!(*asked.borrow(), 0);
    assert!(read("see https://shop.example/", &ask).await.is_none());
    assert_eq!(*asked.borrow(), 1);
}

#[tokio::test]
async fn a_chrome_that_cannot_be_read_leaves_the_page_to_the_model() {
    let failing = |request: Request, _: Duration| async move {
        match request {
            Request::BrowserTabs {} => Ok(Reply::Tabs {
                tabs: vec![tab(2, "https://shop.example/", 1, true)],
            }),
            _ => Ok(Reply::Failed {
                reason: "Chrome's Allow JavaScript from Apple Events is off.".to_owned(),
                missing: None,
            }),
        }
    };
    assert!(read("https://shop.example/", failing).await.is_none());

    let lost = |_: Request, _: Duration| async {
        Err(MacError::Lost("the Mac did not answer in time".to_owned()))
    };
    assert!(read("https://shop.example/", lost).await.is_none());
}
