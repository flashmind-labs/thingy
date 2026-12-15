use super::*;
use crate::protocol::desktop::Tree;

fn browser(address: &str) -> Tree {
    Tree {
        app: "Chrome".into(),
        window: Some("Home".into()),
        text: format!(
            "window \"Home\"\n  [1] button \"Back\"\n  [2] text field \"Address and search bar\" value=\"{address}\""
        ),
        elements: 2,
        truncated: false,
        table: None,
    }
}

fn notes() -> Tree {
    Tree {
        app: "Notes".into(),
        ..browser("")
    }
}

fn opens(said: &str, screen: Option<&Tree>) -> Option<String> {
    match instant(said, screen)? {
        Instant::Run { lines, .. } => match lines.as_slice() {
            [Line::Open(target)] => Some(target.clone()),
            other => panic!("{said}: {other:?}"),
        },
        Instant::ReadPage => panic!("{said}: read page"),
    }
}

fn presses(said: &str, screen: Option<&Tree>) -> Option<String> {
    match instant(said, screen)? {
        Instant::Run { lines, .. } => match lines.as_slice() {
            [Line::Press(press)] => Some(press.to_string()),
            other => panic!("{said}: {other:?}"),
        },
        Instant::ReadPage => panic!("{said}: read page"),
    }
}

#[test]
fn opens_apps_and_sites_by_name() {
    assert_eq!(opens("Open Safari.", None).as_deref(), Some("Safari"));
    assert_eq!(
        opens("can you open visual studio code", None).as_deref(),
        Some("Visual Studio Code")
    );
    assert_eq!(
        opens("Open YouTube", None).as_deref(),
        Some("https://www.youtube.com")
    );
    assert_eq!(
        opens("go to github.com", None).as_deref(),
        Some("https://github.com/")
    );
    assert_eq!(
        opens("open news.ycombinator.com please", None).as_deref(),
        Some("https://news.ycombinator.com/")
    );
    // Tasks are the model's.
    assert_eq!(opens("open the mail from Anna", None), None);
    assert_eq!(opens("open a new tab and search", None), None);
    assert_eq!(opens("open my notes", None), None);
}

#[test]
fn closes_a_tab_and_goes_back_only_in_a_browser() {
    let chrome = browser("x.com/home");
    assert_eq!(
        presses("Close this tab.", Some(&chrome)).as_deref(),
        Some("cmd+w")
    );
    assert_eq!(presses("go back", Some(&chrome)).as_deref(), Some("cmd+["));
    assert_eq!(instant("close this tab", Some(&notes())), None);
    assert_eq!(instant("close this tab", None), None);
    assert_eq!(instant("go back", Some(&notes())), None);
}

#[test]
fn scrolls() {
    let Some(Instant::Run { lines, done }) = instant("Scroll down a lot.", None) else {
        panic!("a scroll");
    };
    assert_eq!(
        lines,
        vec![Line::Scroll {
            at: None,
            dx: 0,
            dy: 15
        }]
    );
    assert_eq!(done, "Scrolled down.");
    assert!(matches!(
        instant("scroll up", None),
        Some(Instant::Run { lines, .. }) if lines == vec![Line::Scroll { at: None, dx: 0, dy: -5 }]
    ));
}

#[test]
fn searches_the_site_in_front_or_the_one_named() {
    assert_eq!(
        opens("search for rust async", Some(&browser("x.com/home"))).as_deref(),
        Some("https://x.com/search?q=rust+async")
    );
    assert_eq!(
        opens("Search for cats on YouTube.", Some(&notes())).as_deref(),
        Some("https://www.youtube.com/results?search_query=cats")
    );
    assert_eq!(
        opens("search github for flashmind", None).as_deref(),
        Some("https://github.com/search?q=flashmind")
    );
    // A site without a known search, or no browser in front, is the model's.
    assert_eq!(
        instant("search for cats", Some(&browser("example.com/a"))),
        None
    );
    assert_eq!(instant("search for cats", Some(&notes())), None);
}

#[test]
fn reads_the_page_in_chrome() {
    assert_eq!(
        instant("Read this.", Some(&browser("x.com"))),
        Some(Instant::ReadPage)
    );
    assert_eq!(instant("read this", Some(&notes())), None);
}
