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
