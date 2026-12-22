use super::*;
use crate::center::window::LABEL;

/// The bar's current chat stands in as one more window of `Shown`:
/// the real one lives in `Thingy`, which needs a network node to build.
const BAR: &str = "bar";
/// One more entry of `Shown`, to tell the windows apart.
const OTHER: &str = "other";

fn bar_on(shown: &Shown, session: &str) {
    shown.window(BAR).set_session(Some(session.into()));
}

#[test]
fn a_deleted_chat_leaves_every_window() {
    let shown = Shown::default();
    let project = OTHER;
    shown.window(LABEL).set_session(Some("a".into()));
    shown.window(project).set_session(Some("a".into()));
    bar_on(&shown, "b");
    shown.forget_session("a");
    assert_eq!(shown.get(LABEL).session, None);
    assert_eq!(shown.get(project).session, None);
    assert_eq!(shown.get(BAR).session.as_deref(), Some("b"));
}

#[test]
fn center_label_leaves_bar_chat() {
    let shown = Shown::default();
    bar_on(&shown, "a");
    remember_in(
        Holder::Center,
        &shown.window(BAR),
        &shown.window(LABEL),
        Some("b".into()),
    );
    assert_eq!(shown.get(BAR).session.as_deref(), Some("a"));
    assert_eq!(shown.get(LABEL).session.as_deref(), Some("b"));
}

#[test]
fn bar_label_moves_bar_chat() {
    let shown = Shown::default();
    bar_on(&shown, "a");
    remember_in(
        Holder::Bar,
        &shown.window(BAR),
        &shown.window(LABEL),
        Some("b".into()),
    );
    assert_eq!(shown.get(BAR).session.as_deref(), Some("b"));
    assert_eq!(shown.get(LABEL), Showing::default());
}

#[test]
fn on_screen_in_either_place() {
    let bar = Seen {
        bar: Some("a".into()),
        window: None,
    };
    assert!(on_screen(&bar, "a"));
    assert!(!on_screen(&bar, "b"));
    let window = Seen {
        bar: None,
        window: Some("b".into()),
    };
    assert!(on_screen(&window, "b"));
    assert!(!on_screen(&window, "a"));
    let nowhere = Seen::default();
    assert!(!on_screen(&nowhere, "a"));
    assert!(!on_screen(&nowhere, "b"));
}
