use super::*;
use std::cell::RefCell;

/// A runner that answers `printed` and records the arguments it was given.
fn fake(printed: &'static str) -> (RefCell<Vec<Vec<String>>>, &'static str) {
    (RefCell::new(Vec::new()), printed)
}

fn handled(request: Request, printed: &'static str) -> (Reply, Vec<Vec<String>>) {
    let (calls, printed) = fake(printed);
    let run = |args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(printed.to_owned())
    };
    let reply = handle(request, &run);
    (reply, calls.into_inner())
}

#[test]
fn a_read_runs_the_page_script_in_the_tab_and_reads_its_answer() {
    let (reply, calls) = handled(
        Request::BrowserRead {
            tab: Some(TabId(7)),
            max_chars: 500,
        },
        r#"{"ok":true,"tab":7,"result":"{\"title\":\"Pulls\",\"url\":\"https://example.com/pulls\",\"text\":\"[1] link \\\"Fix\\\"\",\"truncated\":false}"}"#,
    );
    assert_eq!(calls[0][0], "js");
    assert_eq!(calls[0][1], "7");
    assert!(calls[0][2].starts_with("// Runs in a Chrome page"));
    assert!(calls[0][2].ends_with(r#"({"max_chars":500,"op":"read"})"#));
    assert_eq!(
        reply,
        Reply::Page(Page {
            tab: TabId(7),
            title: "Pulls".to_owned(),
            url: "https://example.com/pulls".to_owned(),
            text: "[1] link \"Fix\"".to_owned(),
            truncated: false,
        })
    );
}

#[test]
fn missing_permissions_are_named() {
    let read = || Request::BrowserRead {
        tab: None,
        max_chars: 100,
    };
    let (reply, _) = handled(
        read(),
        r#"{"ok":false,"error":"Executing JavaScript through AppleScript is turned off.","number":12}"#,
    );
    assert!(matches!(
        reply,
        Reply::Failed {
            missing: Some(Permission::ChromeJavaScript),
            ..
        }
    ));
    let (reply, _) = handled(read(), r#"{"ok":true,"tab":7,"result":null}"#);
    assert!(matches!(
        reply,
        Reply::Failed {
            missing: Some(Permission::ChromeJavaScript),
            ..
        }
    ));
    let (reply, _) = handled(
        read(),
        r#"{"ok":false,"error":"Not authorized to send Apple events to Google Chrome.","number":-1743}"#,
    );
    assert!(matches!(
        reply,
        Reply::Failed {
            missing: Some(Permission::Automation),
            ..
        }
    ));
    let (reply, _) = handled(read(), r#"{"ok":false,"error":"no_web_page"}"#);
    assert!(
        matches!(reply, Reply::Failed { missing: None, ref reason } if reason.contains("not a website"))
    );
    let (reply, _) = handled(
        Request::BrowserTabs {},
        r#"{"ok":false,"error":"not_running"}"#,
    );
    assert!(
        matches!(reply, Reply::Failed { missing: None, ref reason } if reason.contains("not open"))
    );
}

#[test]
fn an_open_page_is_brought_to_the_front_instead_of_opened_again() {
    let calls = RefCell::new(Vec::new());
    let run = |args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(match args[0].as_str() {
            "tabs" => r#"{"ok":true,"tabs":[{"id":3,"title":"Docs","url":"https://docs.example.com/","window":1,"active":true},{"id":9,"title":"Home","url":"https://www.example.com/home/#top","window":2,"active":false}]}"#,
            _ => r#"{"ok":true,"tab":9}"#,
        }
        .to_owned())
    };

    assert_eq!(focus_open(&run, "https://example.com/home"), Some(TabId(9)));
    assert_eq!(calls.borrow()[1], ["focus", "9"]);

    // No tab shows it: it is opened as before.
    calls.borrow_mut().clear();
    assert_eq!(focus_open(&run, "https://example.com/explore"), None);
    assert_eq!(calls.borrow().len(), 1);

    // Chrome not running: nothing is focused.
    let closed = |_: &[String]| Ok(r#"{"ok":false,"error":"not_running"}"#.to_owned());
    assert_eq!(focus_open(&closed, "https://example.com/home"), None);
}

#[test]
fn tab_ids_that_newer_chrome_gives_as_strings_are_read() {
    let (reply, _) = handled(
        Request::BrowserTabs {},
        r#"{"ok":true,"tabs":[{"id":"223224234","title":"Shop","url":"https://shop.example.com/#b1/list","window":1,"active":true}]}"#,
    );
    assert_eq!(
        reply,
        Reply::Tabs {
            tabs: vec![Tab {
                id: TabId(223224234),
                title: "Shop".to_owned(),
                url: "https://shop.example.com/#b1/list".to_owned(),
                window: 1,
                active: true,
            }]
        }
    );

    let (reply, _) = handled(
        Request::BrowserRead {
            tab: None,
            max_chars: 500,
        },
        r#"{"ok":true,"tab":"223224234","result":"{\"title\":\"Shop\",\"url\":\"https://shop.example.com/\",\"text\":\"Granola\",\"truncated\":false}"}"#,
    );
    assert!(matches!(
        reply,
        Reply::Page(Page {
            tab: TabId(223224234),
            ..
        })
    ));

    let (reply, _) = handled(
        Request::BrowserOpen {
            url: "https://example.com".to_owned(),
            tab: None,
        },
        r#"{"ok":true,"tab":"41"}"#,
    );
    assert_eq!(
        reply,
        Reply::Done {
            detail: "Opened https://example.com in Chrome's tab 41.".to_owned()
        }
    );
}

#[test]
fn closing_a_site_closes_each_of_its_tabs() {
    let calls = RefCell::new(Vec::new());
    let run = |args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(match args[0].as_str() {
            "tabs" => r#"{"ok":true,"tabs":[{"id":1,"title":"A","url":"https://www.youtube.com/watch?v=1","window":1,"active":true},{"id":2,"title":"B","url":"https://github.com/","window":1,"active":false},{"id":3,"title":"C","url":"https://youtube.com/","window":2,"active":true}]}"#,
            _ => r#"{"ok":true}"#,
        }
        .to_owned())
    };

    let closed = close_site(&run, "https://www.youtube.com");
    assert_eq!(closed.len(), 2);
    assert_eq!(calls.borrow()[1], ["close", "1"]);
    assert_eq!(calls.borrow()[2], ["close", "3"]);
}
