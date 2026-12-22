use super::*;

const SCREEN: Area = Area {
    x: 0.0,
    y: 25.0,
    width: 1440.0,
    height: 875.0,
};

fn point(x: f64, y: f64) -> AvatarPoint {
    AvatarPoint { x, y }
}

#[test]
fn the_window_stays_on_the_screen() {
    let window = frame(
        point(1435.0, 895.0),
        PhysicalSize::new(300.0, 200.0),
        1.0,
        SCREEN,
        false,
    );
    assert_eq!(window, PhysicalPosition::new(1140.0, 700.0));
}

fn press(at: Instant) -> Press {
    Press {
        at,
        window: PhysicalPosition::new(100, 100),
        moves: 3,
    }
}

fn release(at: Instant) -> Release {
    Release {
        at,
        window: PhysicalPosition::new(100, 100),
        moves: 3,
        thrown: None,
    }
}

#[test]
fn a_short_still_press_is_a_click() {
    let now = Instant::now();
    let pressed = press(now);

    assert!(is_click(
        pressed,
        release(now + Duration::from_millis(120)),
        2.0
    ));
    // A wobble of a few pixels is still a click.
    let wobble = Release {
        window: PhysicalPosition::new(107, 99),
        ..release(now + Duration::from_millis(120))
    };
    assert!(is_click(pressed, wobble, 2.0));
    assert!(!is_click(pressed, wobble, 1.0));
}

#[test]
fn a_drag_a_throw_or_a_long_press_is_no_click() {
    let now = Instant::now();
    let pressed = press(now);
    let later = now + Duration::from_millis(120);

    // The window was dragged and came back to where it was.
    let dragged = Release {
        moves: 9,
        ..release(later)
    };
    assert!(!is_click(pressed, dragged, 1.0));

    let moved = Release {
        window: PhysicalPosition::new(180, 140),
        ..release(later)
    };
    assert!(!is_click(pressed, moved, 1.0));

    // A throw flew it after the press.
    let threw = Release {
        thrown: Some(now + Duration::from_millis(60)),
        ..release(later)
    };
    assert!(!is_click(pressed, threw, 1.0));

    assert!(!is_click(
        pressed,
        release(now + Duration::from_millis(600)),
        1.0
    ));
}

/// A MacBook Air's built-in screen, as AppKit reports it: 1470 by 956
/// points, a 32 point housing with 640 points of menu bar left of it and
/// 640 right, the menu bar shown and the Dock at the bottom.
fn air() -> Display {
    Display {
        frame: Area {
            x: 0.0,
            y: 0.0,
            width: 1470.0,
            height: 956.0,
        },
        visible: Area {
            x: 0.0,
            y: 70.0,
            width: 1470.0,
            height: 956.0 - 70.0 - 32.0,
        },
        inset: 32.0,
        left: 640.0,
        right: 640.0,
    }
}

#[test]
fn a_notched_screen_keeps_below_the_housing_with_the_menu_bar_hidden() {
    let air = air();
    // The menu bar is as tall as the housing: nothing changes.
    assert_eq!(air.safe_top(), 924.0);
    assert_eq!(air.safe_area(956.0).y, 32.0);

    // The menu bar hidden, or a full-screen app: the visible part reaches
    // the top, but the housing still covers it.
    let hidden = Display {
        visible: Area {
            height: 956.0 - 70.0,
            ..air.visible
        },
        ..air
    };
    assert_eq!(hidden.safe_top(), 924.0);
    assert_eq!(
        hidden.safe_area(956.0),
        Area {
            x: 0.0,
            y: 32.0,
            width: 1470.0,
            height: 924.0 - 70.0,
        }
    );
}
