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
fn opens_a_site_by_its_address() {
    assert_eq!(
        take("Open github.com."),
        Some(Action::Open("https://github.com".into()))
    );
    assert_eq!(
        take("please go to news.ycombinator.com"),
        Some(Action::Open("https://news.ycombinator.com".into()))
    );
    assert_eq!(take("open github.com and star it"), None);
}

#[test]
fn opens_a_site_said_by_name_as_a_page() {
    assert_eq!(
        take("Open Twitter."),
        Some(Action::Open("https://x.com".into()))
    );
    assert_eq!(
        take("open youtube website"),
        Some(Action::Open("https://www.youtube.com".into()))
    );
    assert_eq!(
        take("open twitter").map(|a| a.label()),
        Some("Opened x.com".into())
    );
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
fn knows_tabs_history_and_zoom() {
    assert_eq!(take("next tab"), press("ctrl+tab"));
    assert_eq!(take("Previous tab."), press("ctrl+shift+tab"));
    assert_eq!(take("new tab"), press("cmd+t"));
    assert_eq!(take("open a new tab"), press("cmd+t"));
    // The server closes a tab only in a browser, and checks it closed.
    assert_eq!(take("close tab please"), None);
    assert_eq!(take("close this tab"), None);
    assert_eq!(take("go back"), press("cmd+["));
    assert_eq!(take("zoom in"), press("cmd+="));
    assert_eq!(take("zoom out"), press("cmd+-"));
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
fn clicks_where_the_pointer_is() {
    let click = take("click").unwrap();
    assert_eq!(
        click.request(Some((10.0, 20.0))),
        Some(Request::Click {
            target: Target::Point { x: 10.0, y: 20.0 },
            button: MouseButton::Left,
            count: 1
        })
    );
    // Without the pointer there is nowhere to click.
    assert_eq!(click.request(None), None);
    assert_eq!(
        take("double click"),
        Some(Action::Click {
            button: MouseButton::Left,
            count: 2
        })
    );
    assert_eq!(
        take("Right-click."),
        Some(Action::Click {
            button: MouseButton::Right,
            count: 1
        })
    );
    assert_eq!(take("click the blue button"), None);
}

#[test]
fn types_quoted_or_plain_words() {
    assert_eq!(
        take("type \"Hello, World!\""),
        Some(Action::Type("Hello, World!".into()))
    );
    assert_eq!(
        take("Type hello there"),
        Some(Action::Type("hello there".into()))
    );
    assert_eq!(take("type a reply to Anna"), None);
    assert_eq!(take("type"), None);
}

#[test]
fn again_repeats_a_recent_scroll() {
    let mut instants = Instants::default();
    let start = Instant::now();

    assert_eq!(instants.take("again", start), None);
    assert_eq!(
        instants.take("scroll down", start),
        Some(Action::Scroll { dx: 0, dy: 5 })
    );
    assert_eq!(
        instants.take("again", start + Duration::from_secs(2)),
        Some(Action::Scroll { dx: 0, dy: 5 })
    );
    assert_eq!(
        instants.take("a little more", start + Duration::from_secs(3)),
        Some(Action::Scroll { dx: 0, dy: 2 })
    );
    // Too long after the last scroll, "again" is a message.
    assert_eq!(
        instants.take("again", start + Duration::from_secs(30)),
        None
    );
}

#[test]
fn every_action_becomes_a_request_and_a_label() {
    assert_eq!(
        Action::Open("Notes".into()).request(None),
        Some(Request::Open {
            target: "Notes".into()
        })
    );
    assert_eq!(
        Action::Scroll { dx: 0, dy: -3 }.request(None),
        Some(Request::Scroll {
            at: None,
            dx: 0,
            dy: -3
        })
    );
    assert_eq!(Action::Scroll { dx: 0, dy: -3 }.label(), "Scrolled up");
    assert_eq!(take("press cmd t").unwrap().label(), "Pressed cmd+t");
    assert_eq!(Action::Open("Notes".into()).label(), "Opened Notes");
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

#[test]
fn opens_with_other_verbs_and_spoken_domains() {
    assert_eq!(take("launch Notes"), Some(Action::Open("Notes".into())));
    assert_eq!(take("pull up slack"), Some(Action::Open("Slack".into())));
    assert_eq!(
        take("switch to safari"),
        Some(Action::Open("Safari".into()))
    );
    assert_eq!(
        take("open github dot com"),
        Some(Action::Open("https://github.com".into()))
    );
    assert_eq!(
        take("bring up news dot ycombinator dot com"),
        Some(Action::Open("https://news.ycombinator.com".into()))
    );
    assert_eq!(take("switch to the other tab"), None);
}

#[test]
fn moves_the_front_window() {
    assert_eq!(take("tile left"), Some(Action::Tile(Tile::LeftHalf)));
    assert_eq!(take("Snap right."), Some(Action::Tile(Tile::RightHalf)));
    assert_eq!(take("maximize this window"), Some(Action::Tile(Tile::Fill)));
    assert_eq!(take("go full screen"), Some(Action::FullScreen));
    assert_eq!(take("move the window to my other screen"), None);
}

#[test]
fn controls_the_video_in_front() {
    assert_eq!(
        take("pause the video"),
        Some(Action::Video(Video::PlayPause))
    );
    assert_eq!(take("skip ahead"), Some(Action::Video(Video::Forward)));
    assert_eq!(take("rewind 10 seconds"), Some(Action::Video(Video::Back)));
    assert_eq!(take("jump to halfway"), Some(Action::Video(Video::Seek(5))));
    assert_eq!(
        take("skip to the middle of the video"),
        Some(Action::Video(Video::Seek(5)))
    );
    assert_eq!(
        take("go to 30 percent"),
        Some(Action::Video(Video::Seek(3)))
    );
    assert_eq!(
        take("go to seventy percent"),
        Some(Action::Video(Video::Seek(7)))
    );
    assert_eq!(
        take("restart the video"),
        Some(Action::Video(Video::Seek(0)))
    );
    assert_eq!(take("go to 35 percent"), None);
    // A lone word an open microphone hears in passing is not one.
    assert_eq!(take("pause"), None);
    assert_eq!(take("rewind"), None);
    assert_eq!(take("go to the settings"), None);
}

#[test]
fn undo_takes_back_one_step_or_the_last_task() {
    assert_eq!(take("undo that"), press("cmd+z"));
    assert_eq!(take("redo that"), press("cmd+shift+z"));
    assert_eq!(take("undo all of that"), Some(Action::Rewind));
    assert_eq!(take("Undo what you just did."), Some(Action::Rewind));
    assert_eq!(take("undo"), None);
    assert_eq!(take("undo the last email I sent"), None);
}
