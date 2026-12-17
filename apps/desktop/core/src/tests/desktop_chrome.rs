use super::*;
use std::cell::RefCell;
use thingy_proto::desktop::ElementRef;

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
fn tabs_come_back_with_their_ids_and_windows() {
    let (reply, calls) = handled(
        Request::BrowserTabs {},
        r#"{"ok":true,"tabs":[{"id":41,"title":"Inbox","url":"https://mail.example.com","window":1,"active":true}]}"#,
    );
    assert_eq!(calls, [["tabs"]]);
    assert_eq!(
        reply,
        Reply::Tabs {
            tabs: vec![Tab {
                id: TabId(41),
                title: "Inbox".to_owned(),
                url: "https://mail.example.com".to_owned(),
                window: 1,
                active: true,
            }]
        }
    );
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
fn a_click_says_what_the_page_did_and_a_gone_element_says_so() {
    let click = Request::BrowserClick {
        tab: None,
        element: ElementRef(3),
    };
    let (reply, calls) = handled(
        click.clone(),
        r#"{"ok":true,"tab":7,"result":"{\"detail\":\"Clicked button \\\"Save\\\".\"}"}"#,
    );
    assert_eq!(calls[0][1], "");
    assert_eq!(
        reply,
        Reply::Done {
            detail: "Clicked button \"Save\".".to_owned()
        }
    );

    let (reply, _) = handled(
        click,
        r#"{"ok":true,"tab":7,"result":"{\"error\":\"Element 3 is no longer on the page.\"}"}"#,
    );
    assert_eq!(
        reply,
        Reply::Failed {
            reason: "Element 3 is no longer on the page.".to_owned(),
            missing: None
        }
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
fn readiness_follows_the_probe() {
    let ready = |printed: &'static str| readiness(&|_: &[String]| Ok(printed.to_owned()));
    assert_eq!(
        ready(r#"{"ok":true,"tab":1,"result":"{\"detail\":\"ready\"}"}"#),
        Readiness::Ready
    );
    assert_eq!(
        ready(r#"{"ok":false,"error":"x","number":-1743}"#),
        Readiness::Automation
    );
    assert_eq!(
        ready(r#"{"ok":false,"error":"no_window"}"#),
        Readiness::NotRunning
    );
    assert_eq!(
        ready(r#"{"ok":false,"error":"no_web_page"}"#),
        Readiness::NotRunning
    );
    // The check looks for any website, not only the front tab, which may be a new tab.
    let (calls, _) = fake("");
    readiness(&|args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(r#"{"ok":true,"tab":1,"result":"{}"}"#.to_owned())
    });
    assert_eq!(calls.into_inner()[0][1], "web");
    assert_eq!(
        readiness(&|_: &[String]| {
            Err("osascript: execution error: Not authorized to send Apple events to Google Chrome. (-1743)".to_owned())
        }),
        Readiness::Automation
    );
}

#[test]
fn the_runner_script_goes_first_and_its_arguments_after() {
    let args = osascript_args(&["tabs".to_owned()]);
    assert_eq!(args[..3], ["-l", "JavaScript", "-e"]);
    assert!(args[3].contains("function run(argv)"));
    assert_eq!(args[4], "tabs");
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
fn the_same_page_ignores_scheme_www_slash_and_fragment_only() {
    assert!(same_page(
        "https://example.com/home",
        "http://www.example.com/home/"
    ));
    assert!(same_page(
        "https://example.com/home#feed",
        "https://example.com/home"
    ));
    assert!(!same_page(
        "https://example.com/home",
        "https://example.com/explore"
    ));
    assert!(!same_page(
        "https://example.com/s?q=a",
        "https://example.com/s?q=b"
    ));
    assert!(!same_page("chrome://newtab/", "chrome://newtab/"));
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
fn a_tab_id_that_is_no_number_fails_plainly() {
    let (reply, _) = handled(
        Request::BrowserTabs {},
        r#"{"ok":true,"tabs":[{"id":"tab-7","title":"","url":"","window":1}]}"#,
    );
    let Reply::Failed { reason, .. } = reply else {
        panic!("expected a failure, got {reply:?}");
    };
    assert!(reason.contains("tab-7"), "{reason}");
}

#[test]
fn a_site_s_front_page_reuses_any_tab_on_that_site() {
    assert!(shows(
        "https://www.youtube.com/watch?v=1",
        "https://www.youtube.com"
    ));
    assert!(shows("https://m.youtube.com/", "https://youtube.com/"));
    // A page deeper in matches only itself.
    assert!(!shows(
        "https://www.youtube.com/watch?v=1",
        "https://www.youtube.com/feed"
    ));
    assert!(!shows("https://youtube.co.uk/", "https://youtube.com"));
    assert!(!same_site("chrome://newtab/", "chrome://newtab/"));
    assert!(!same_site("http://localhost/", "http://localhost/"));
}

#[test]
fn a_blank_tab_in_front_takes_the_page() {
    let calls = RefCell::new(Vec::new());
    let run = |args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(match args[0].as_str() {
            "tabs" => r#"{"ok":true,"tabs":[{"id":4,"title":"New Tab","url":"chrome://newtab/","window":1,"active":true}]}"#,
            _ => r#"{"ok":true,"tab":4}"#,
        }
        .to_owned())
    };

    assert_eq!(open_in_blank(&run, "https://github.com"), Some(TabId(4)));
    assert_eq!(calls.borrow()[1], ["open", "https://github.com", "4"]);

    let busy = |args: &[String]| {
        Ok(match args[0].as_str() {
            "tabs" => r#"{"ok":true,"tabs":[{"id":4,"title":"Mail","url":"https://mail.example.com/","window":1,"active":true}]}"#,
            _ => r#"{"ok":true}"#,
        }
        .to_owned())
    };
    assert_eq!(open_in_blank(&busy, "https://github.com"), None);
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

fn tab(id: i64, title: &str, window: u32, active: bool) -> Tab {
    Tab {
        id: TabId(id),
        title: title.into(),
        url: "https://example.com/".into(),
        window,
        active,
    }
}

#[test]
fn a_window_s_tab_is_its_active_tab_of_the_same_title() {
    let tabs = [
        tab(1, "Inbox", 1, true),
        tab(2, "Inbox (3)", 2, true),
        tab(3, "Docs", 2, false),
    ];

    assert_eq!(
        tab_for_window(&tabs, "Inbox (3) - Google Chrome"),
        Some(TabId(2))
    );
    assert_eq!(
        tab_for_window(&tabs, "Inbox - Google Chrome"),
        Some(TabId(1))
    );
    // An inactive tab's title names no window.
    assert_eq!(tab_for_window(&tabs, "Docs - Google Chrome"), None);
    // With one window, its active tab, whatever the title.
    assert_eq!(tab_for_window(&tabs[..1], "Untitled"), Some(TabId(1)));
}

#[test]
fn a_click_at_a_spot_runs_in_the_window_s_tab() {
    let calls = RefCell::new(Vec::new());
    let run = |args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(match args[0].as_str() {
            "tabs" => r#"{"ok":true,"tabs":[{"id":3,"title":"Docs","url":"https://docs.example.com/","window":1,"active":true}]}"#,
            _ => r#"{"ok":true,"tab":3,"result":"{\"title\":\"Docs\",\"url\":\"https://docs.example.com/\",\"detail\":\"Clicked button \\\"Save\\\".\"}"}"#,
        }
        .to_owned())
    };

    assert_eq!(
        click_at(&run, "Docs - Google Chrome", 0.5, 0.25),
        Ok("Clicked button \"Save\".".to_owned())
    );
    assert!(click_at(&run, "Docs", 1.5, 0.5).is_err());
    let calls = calls.borrow();
    assert_eq!(calls[1][..2], ["js", "3"]);
    assert!(
        calls[1][2].contains("\"op\":\"click_at\""),
        "{}",
        calls[1][2]
    );
}
