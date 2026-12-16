use super::*;
use crate::center::window::LABEL;
use uuid::Uuid;

/// The bar's current chat stands in as one more window of `Shown`:
/// the real one lives in `Thingy`, which needs a network node to build.
const BAR: &str = "bar";
/// One more entry of `Shown`, to tell the windows apart.
const OTHER: &str = "other";

fn bar_on(shown: &Shown, session: &str) {
    shown.window(BAR).set_session(Some(session.into()));
}

#[test]
fn closing_the_window_forgets_its_chat() {
    let shown = Shown::default();
    shown.window(LABEL).set_session(Some("a".into()));
    shown.clear(LABEL);
    assert_eq!(shown.get(LABEL), Showing::default());
}

#[test]
fn closing_one_window_keeps_the_others_chats() {
    let shown = Shown::default();
    let project = OTHER;
    shown.window(LABEL).set_session(Some("a".into()));
    shown.window(project).set_session(Some("b".into()));
    shown.clear(project);
    assert_eq!(shown.get(project), Showing::default());
    assert_eq!(shown.get(LABEL).session.as_deref(), Some("a"));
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
fn each_window_keeps_its_own_chat() {
    let shown = Shown::default();
    let project = OTHER;
    let bar = shown.window(BAR);
    remember_in(Holder::Center, &bar, &shown.window(LABEL), Some("a".into()));
    remember_in(
        Holder::Center,
        &bar,
        &shown.window(project),
        Some("b".into()),
    );
    assert_eq!(shown.get(LABEL).session.as_deref(), Some("a"));
    assert_eq!(shown.get(project).session.as_deref(), Some("b"));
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
fn center_send_leaves_bar_session() {
    let shown = Shown::default();
    bar_on(&shown, "a");
    let sent_to = Uuid::new_v4().to_string();
    remember_in(
        Holder::Center,
        &shown.window(BAR),
        &shown.window(LABEL),
        Some(sent_to.clone()),
    );
    assert_eq!(shown.get(BAR).session.as_deref(), Some("a"));
    assert_eq!(shown.get(LABEL).session, Some(sent_to));
}

#[test]
fn holder_reads_labels() {
    assert_eq!(holder("center"), Holder::Center);
    assert_eq!(holder("bar"), Holder::Bar);
    assert_eq!(holder("avatar"), Holder::Bar);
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
