use super::*;

fn take(said: &str) -> Option<Action> {
    Instants::default().take(said, Instant::now())
}

fn press(keys: &str) -> Option<Action> {
    Some(Action::Press(keys.parse().unwrap()))
}

#[test]
fn opens_an_app_by_its_short_name() {
    assert_eq!(take("Open Safari."), Some(Action::Open("Safari".into())));
    assert_eq!(take("please open the"), None);
    assert_eq!(
        take("open visual studio code app"),
        Some(Action::Open("Visual Studio Code".into()))
    );
    assert_eq!(
        take("can you open notes"),
        Some(Action::Open("Notes".into()))
    );
    // Phrases that read like tasks go to the assistant.
    assert_eq!(take("open the settings and turn on dark mode"), None);
    assert_eq!(take("open my last email"), None);
    assert_eq!(take("open a new window in safari"), None);
}

#[test]
fn scrolls_by_how_much_was_said() {
    assert_eq!(take("scroll down"), Some(Action::Scroll { dx: 0, dy: 5 }));
    assert_eq!(
        take("Scroll up 3 times"),
        Some(Action::Scroll { dx: 0, dy: -9 })
    );
    assert_eq!(
        take("scroll down two"),
        Some(Action::Scroll { dx: 0, dy: 6 })
    );
    assert_eq!(
        take("scroll down a lot"),
        Some(Action::Scroll { dx: 0, dy: 15 })
    );
    assert_eq!(
        take("scroll up a bit"),
        Some(Action::Scroll { dx: 0, dy: -2 })
    );
    assert_eq!(
        take("scroll down 99"),
        Some(Action::Scroll { dx: 0, dy: 50 })
    );
    assert_eq!(take("scroll down to the comments"), None);
    assert_eq!(take("scroll sideways"), None);
}

#[test]
fn presses_spoken_keys() {
    assert_eq!(take("press command shift t"), press("cmd+shift+t"));
    assert_eq!(take("press cmd+t"), press("cmd+t"));
    assert_eq!(take("press enter"), press("return"));
    assert_eq!(take("press the escape key"), press("escape"));
    assert_eq!(take("press page down"), press("pagedown"));
    assert_eq!(take("press down arrow"), press("down"));
    assert_eq!(take("press f5"), press("f5"));
    assert_eq!(take("press the button that says send"), None);
    assert_eq!(take("press hyper t"), None);
}

#[test]
fn long_or_empty_phrases_are_not_commands() {
    assert_eq!(take(""), None);
    assert_eq!(take("scroll down\nand open safari"), None);
    assert_eq!(take("what is on my calendar"), None);
    assert_eq!(take("stop"), None);
}

#[test]
fn quits_an_app_and_closes_a_site_by_name() {
    assert_eq!(take("quit Slack"), Some(Action::Quit("Slack".into())));
    assert_eq!(
        take("close spotify app"),
        Some(Action::Quit("Spotify".into()))
    );
    assert_eq!(
        take("quit visual studio code"),
        Some(Action::Quit("Visual Studio Code".into()))
    );
    assert_eq!(
        take("close YouTube"),
        Some(Action::CloseSite("https://www.youtube.com".into()))
    );
    assert_eq!(
        take("close the github tab"),
        None,
        "\"the\" reads like a task"
    );
    assert_eq!(
        take("close github tab"),
        Some(Action::CloseSite("https://github.com".into()))
    );
    assert_eq!(
        take("close example dot com"),
        Some(Action::CloseSite("https://example.com".into()))
    );
    // Never Thingy or the Finder, never a window or a tab in front.
    assert_eq!(take("quit thingy"), None);
    assert_eq!(take("quit finder"), None);
    assert_eq!(take("close it"), None);
    assert_eq!(take("close the window"), None);
    assert_eq!(take("close all windows"), None);
    // "close" ends too many sentences to take a long name.
    assert_eq!(take("close microsoft visual studio"), None);
    assert_eq!(take("quit and reopen chrome"), None);
}
