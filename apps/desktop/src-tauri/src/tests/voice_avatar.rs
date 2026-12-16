use super::*;

fn point(x: f64, y: f64) -> AvatarPoint {
    AvatarPoint { x, y }
}

#[test]
fn a_page_that_loads_in_live_mode_gets_the_view_it_missed() {
    let state = AvatarState {
        native: false,
        tucked: false,
        bar: true,
        docked: true,
        notch: Some(Notch {
            width: 185.0,
            height: 32.0,
        }),
        corner: Corner::default(),
        goal: None,
        live: Some(LiveEvent::View {
            phase: "listening",
            words: "What's on".into(),
            partial: " my calendar".into(),
            steady: String::new(),
            line: None,
            prev: None,
            step: None,
            step_app: None,
            reply: String::new(),
            rows: Vec::new(),
            progress: None,
            sounds: true,
            ready: true,
            speaking: false,
            pause_sends: true,
            session: None,
            title: None,
            hold_only: false,
            finishing: false,
            sheet: false,
        }),
    };
    let json = serde_json::to_value(&state).expect("the avatar's state serializes");
    assert_eq!(json["docked"], true);
    assert_eq!(json["notch"]["width"], 185.0);
    assert_eq!(json["live"]["kind"], "view");
    assert_eq!(json["live"]["partial"], " my calendar");
}

#[test]
fn a_throw_gets_the_last_moves_of_the_drag() {
    let now = Instant::now();
    let moves: VecDeque<_> = [
        (now - Duration::from_millis(500), point(0.0, 0.0)),
        (now - Duration::from_millis(40), point(100.0, 50.0)),
        (now, point(140.0, 60.0)),
    ]
    .into_iter()
    .collect();

    let kept = samples(&moves, now);

    assert_eq!(kept.len(), 2);
    assert!((kept[0].ms + 40.0).abs() < 0.001);
    assert_eq!((kept[1].ms, kept[1].x, kept[1].y), (0.0, 140.0, 60.0));
}
