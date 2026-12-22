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
