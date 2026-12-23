use super::*;

/// A 1440 by 900 screen with a 25 point menu bar, and one to its right.
const SCREENS: [Area; 2] = [
    Area {
        left: 0.0,
        top: 25.0,
        width: 1440.0,
        height: 875.0,
    },
    Area {
        left: 1440.0,
        top: 0.0,
        width: 1920.0,
        height: 1080.0,
    },
];

fn frame_at(x: f64, y: f64, width: f64, height: f64) -> Option<WindowFrame> {
    Some(WindowFrame {
        x,
        y,
        width,
        height,
    })
}

#[test]
fn a_saved_frame_on_a_screen_is_where_the_window_opens() {
    let main = frame_at(100.0, 80.0, 1100.0, 760.0);
    assert_eq!(restore(main, &SCREENS), main);

    let second = frame_at(1600.0, 100.0, 1200.0, 800.0);
    assert_eq!(restore(second, &SCREENS), second);

    // Across both screens, or mostly off one edge, it still opens there.
    let across = frame_at(1000.0, 100.0, 960.0, 720.0);
    assert_eq!(restore(across, &SCREENS), across);
    let mostly_off = frame_at(-800.0, 100.0, 960.0, 720.0);
    assert_eq!(restore(mostly_off, &SCREENS), mostly_off);
}

#[test]
fn without_a_usable_saved_frame_the_window_opens_at_the_default() {
    assert_eq!(restore(None, &SCREENS), None);

    // On a screen that is no longer connected.
    assert_eq!(
        restore(frame_at(4000.0, 100.0, 960.0, 720.0), &SCREENS),
        None
    );
    assert_eq!(
        restore(frame_at(100.0, -2000.0, 960.0, 720.0), &SCREENS),
        None
    );
    // Only a sliver on any screen.
    assert_eq!(
        restore(frame_at(-930.0, 100.0, 960.0, 720.0), &SCREENS),
        None
    );
    // No screens at all.
    assert_eq!(restore(frame_at(100.0, 80.0, 960.0, 720.0), &[]), None);

    // Smaller than the window may be.
    assert_eq!(restore(frame_at(100.0, 80.0, 700.0, 720.0), &SCREENS), None);
    assert_eq!(restore(frame_at(100.0, 80.0, 960.0, 500.0), &SCREENS), None);

    // A hand-edited file that does not add up.
    assert_eq!(
        restore(frame_at(f64::NAN, 80.0, 960.0, 720.0), &SCREENS),
        None
    );
    assert_eq!(
        restore(frame_at(100.0, 80.0, f64::INFINITY, 720.0), &SCREENS),
        None
    );
}

#[test]
fn a_window_whose_screen_is_gone_keeps_its_size() {
    let size = |saved| {
        let size = opening_size(saved);
        (size.width, size.height)
    };

    assert_eq!(
        size(frame_at(4000.0, 100.0, 1434.0, 935.0)),
        (1434.0, 935.0)
    );
    assert_eq!(size(None), (OPEN_WIDTH, OPEN_HEIGHT));
    assert_eq!(
        size(frame_at(0.0, 0.0, 700.0, 935.0)),
        (OPEN_WIDTH, OPEN_HEIGHT)
    );
    assert_eq!(
        size(frame_at(0.0, 0.0, f64::INFINITY, 935.0)),
        (OPEN_WIDTH, OPEN_HEIGHT)
    );
}
