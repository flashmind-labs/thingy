use super::{
    frame::{Area, restore},
    keys::{ZoomStep, bindings, next_zoom},
    route::{History, Page, Route},
    sidebar::{SIDE_DEFAULT, clamp_width, rows},
};
use thingy_desktop_core::state::{LinkState, WindowFrame, Zoom};
use thingy_proto::Session;

fn chat(n: u8) -> Route {
    Route::Chat(Some(format!("chat-{n}")))
}

#[test]
fn history_steps_back_and_forward_through_visits() {
    let mut history = History::default();
    assert_eq!(history.current(), None);
    assert_eq!(history.step(false), None);

    history.visit(Route::NEW_CHAT);
    history.visit(Route::Page(Page::Memories));
    history.visit(chat(1));

    assert_eq!(history.step(false), Some(&Route::Page(Page::Memories)));
    assert_eq!(history.step(false), Some(&Route::NEW_CHAT));
    assert_eq!(history.step(false), None);
    assert_eq!(history.step(true), Some(&Route::Page(Page::Memories)));
    assert_eq!(history.step(true), Some(&chat(1)));
    assert_eq!(history.step(true), None);
}

#[test]
fn a_visit_drops_the_pages_ahead_and_the_same_page_is_no_visit() {
    let mut history = History::default();
    history.visit(Route::NEW_CHAT);
    history.visit(chat(1));
    history.visit(chat(1));
    history.step(false);
    history.visit(chat(2));

    assert_eq!(history.step(true), None);
    assert_eq!(history.step(false), Some(&Route::NEW_CHAT));
    assert_eq!(history.step(false), None);
}

#[test]
fn history_keeps_the_last_hundred_pages_back() {
    let mut history = History::default();

    for n in 0..=150 {
        history.visit(Route::Chat(Some(n.to_string())));
    }

    let mut back = 0;
    while history.step(false).is_some() {
        back += 1;
    }

    assert_eq!(back, 100);
    assert_eq!(history.current(), Some(&Route::Chat(Some("50".into()))));
}

#[test]
fn home_and_hidden_pages_follow_the_account() {
    assert_eq!(Route::home(LinkState::Linked), Route::NEW_CHAT);
    assert_eq!(Route::home(LinkState::Unlinked), Route::Page(Page::Link));
    assert_eq!(Route::home(LinkState::Revoked), Route::Page(Page::Revoked));

    assert!(Route::Page(Page::Memories).hidden(false));
    assert!(chat(1).hidden(false));
    assert!(!Route::Page(Page::Link).hidden(false));
    assert!(!Route::Page(Page::Memories).hidden(true));
}

#[test]
fn zoom_moves_a_step_from_the_nearest_step_within_range() {
    assert_eq!(next_zoom(Zoom::new(100), ZoomStep::In), Zoom::new(110));
    assert_eq!(next_zoom(Zoom::new(104), ZoomStep::Out), Zoom::new(90));
    assert_eq!(next_zoom(Zoom::new(105), ZoomStep::In), Zoom::new(120));
    assert_eq!(next_zoom(Zoom::new(200), ZoomStep::In), Zoom::new(200));
    assert_eq!(next_zoom(Zoom::new(70), ZoomStep::Out), Zoom::new(70));
    assert_eq!(next_zoom(Zoom::new(150), ZoomStep::Reset), Zoom::new(100));
}

#[test]
fn sidebar_width_stays_between_180_and_420() {
    assert_eq!(clamp_width(100.), 180.);
    assert_eq!(clamp_width(500.), 420.);
    assert_eq!(clamp_width(240.4), 240.);
    assert_eq!(clamp_width(f32::NAN), SIDE_DEFAULT);
}

#[test]
fn chat_rows_list_pinned_first_then_the_latest() {
    let session = |id: &str, title: &str, pinned: bool, at: i64| Session {
        id: id.into(),
        title: title.into(),
        pinned,
        updated_at: at,
    };
    let rows = rows(vec![
        session("a", "Old", false, 1),
        session("b", " ", false, 3),
        session("c", "Pinned", true, 0),
    ]);
    let order: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();

    assert_eq!(order, ["c", "b", "a"]);
    assert_eq!(rows[1].title.as_ref(), "New chat");
}

#[test]
fn a_saved_frame_opens_again_only_on_a_screen() {
    let screen = Area {
        left: 0.,
        top: 0.,
        width: 1440.,
        height: 900.,
    };
    let frame = |x: f64, width: f64| WindowFrame {
        x,
        y: 100.,
        width,
        height: 600.,
    };

    assert_eq!(
        restore(Some(frame(100., 900.)), &[screen]),
        Some(frame(100., 900.))
    );
    assert_eq!(restore(Some(frame(100., 500.)), &[screen]), None);
    assert_eq!(restore(Some(frame(1400., 900.)), &[screen]), None);
    assert_eq!(restore(Some(frame(f64::NAN, 900.)), &[screen]), None);
    assert_eq!(restore(None, &[screen]), None);
}

#[test]
fn every_key_binding_parses() {
    assert!(bindings().len() > 15);
}
