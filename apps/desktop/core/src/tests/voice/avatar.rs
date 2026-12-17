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
fn it_starts_in_the_bottom_right_corner() {
    let at = default_spot(SCREEN, 1.0);
    assert_eq!(at, point(1440.0 - 48.0, 900.0 - 48.0));
    assert_eq!(
        corner_at(at, SCREEN),
        Corner {
            side: Side::Right,
            edge: Edge::Bottom
        }
    );

    let robot = frame(at, PhysicalSize::new(CELL, CELL), 1.0, SCREEN, false);
    assert_eq!(robot, PhysicalPosition::new(1440.0 - 84.0, 900.0 - 84.0));
}

#[test]
fn the_window_grows_away_from_the_robot() {
    let at = default_spot(SCREEN, 2.0);
    let wide = PhysicalSize::new(600.0, 144.0);
    let window = frame(at, wide, 2.0, SCREEN, false);
    // The robot keeps its spot in the window's bottom right corner.
    assert_eq!(spot_of(window, wide, 2.0, corner_at(at, SCREEN)), at);

    // In the top left quarter the robot takes the top left corner.
    let top_left = point(100.0, 120.0);
    let window = frame(top_left, wide, 2.0, SCREEN, false);
    assert_eq!(window, PhysicalPosition::new(28.0, 48.0));
    assert_eq!(
        spot_of(window, wide, 2.0, corner_at(top_left, SCREEN)),
        top_left
    );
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

#[test]
fn tucked_it_is_a_tab_on_its_own_side() {
    let tab = PhysicalSize::new(18.0, 44.0);
    assert_eq!(
        frame(point(1300.0, 500.0), tab, 1.0, SCREEN, true),
        PhysicalPosition::new(1422.0, 478.0)
    );
    assert_eq!(
        frame(point(200.0, 500.0), tab, 1.0, SCREEN, true),
        PhysicalPosition::new(0.0, 478.0)
    );
}

/// A Retina screen 1440 by 875 points, in pixels.
const RETINA: Area = Area {
    x: 0.0,
    y: 50.0,
    width: 2880.0,
    height: 1750.0,
};

#[test]
fn a_spot_in_pixels_finds_its_retina_screen() {
    let main = Screen {
        area: RETINA,
        scale: 2.0,
    };
    let side = Screen {
        area: Area {
            x: 2880.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        },
        scale: 1.0,
    };

    // Past 1440 by 900, where a lookup in points finds no screen.
    assert_eq!(screen_at(point(2000.0, 1200.0), [main, side]), Some(main));
    assert_eq!(screen_at(point(3000.0, 500.0), [main, side]), Some(side));
    assert_eq!(screen_at(point(5000.0, 500.0), [main, side]), None);
}

#[test]
fn a_dragged_robot_keeps_its_spot_as_the_window_grows() {
    let at = point(2000.0, 1200.0);
    let corner = corner_at(at, RETINA);
    for size in [
        PhysicalSize::new(CELL * 2.0, CELL * 2.0),
        PhysicalSize::new(600.0, 144.0),
        PhysicalSize::new(760.0, 520.0),
    ] {
        let window = frame(at, size, 2.0, RETINA, false);
        assert_eq!(spot_of(window, size, 2.0, corner), at);
    }
}

#[test]
fn docked_it_hugs_the_top_centre_under_the_menu_bar() {
    let at = dock_frame(PhysicalSize::new(460.0, 52.0), SCREEN);
    assert_eq!(at, PhysicalPosition::new(490.0, 25.0));

    // Wider than the screen it starts at its left edge.
    let wide = dock_frame(PhysicalSize::new(2000.0, 52.0), SCREEN);
    assert_eq!(wide, PhysicalPosition::new(0.0, 25.0));
}

#[test]
fn a_glide_starts_where_it_was_and_lands_where_it_goes() {
    let from = PhysicalPosition::new(1300.0, 800.0);
    let to = PhysicalPosition::new(490.0, 25.0);
    assert_eq!(glide_step(from, to, 0.0), from);
    assert_eq!(glide_step(from, to, 1.0), to);

    // Eased out: past halfway by the middle of it.
    let mid = glide_step(from, to, 0.5);
    assert!(mid.x < (from.x + to.x) / 2.0 && mid.y < (from.y + to.y) / 2.0);
}

#[test]
fn live_mode_always_docks_and_a_voice_note_stays_at_its_spot() {
    assert_eq!(live_place(false), LivePlace::Dock);
    assert_eq!(live_place(true), LivePlace::Spot);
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

#[test]
fn a_press_that_catches_a_flying_robot_is_no_click() {
    let now = Instant::now();
    let pressed = press(now + Duration::from_millis(200));

    // The throw's last frame came just before the press.
    let caught = Release {
        thrown: Some(now + Duration::from_millis(150)),
        ..release(now + Duration::from_millis(260))
    };
    assert!(!is_click(pressed, caught, 1.0));

    // A throw long before is not this press's.
    let old = Release {
        thrown: Some(now),
        ..release(now + Duration::from_millis(260))
    };
    assert!(is_click(pressed, old, 1.0));
}

#[test]
fn the_docked_window_centres_on_the_notch_and_stays_on_screen() {
    let air = DockScreen {
        x: 0.0,
        width: 1470.0,
        top: 956.0,
        notch: Some((
            640.0,
            Notch {
                width: 190.0,
                height: 32.0,
            },
        )),
    };
    // Its centre is the notch's, 735 points in.
    assert_eq!(dock_left(air, 430.0), 520.0);

    let plain = DockScreen {
        x: -1920.0,
        width: 1920.0,
        top: 1080.0,
        notch: None,
    };
    assert_eq!(dock_left(plain, 400.0), -1920.0 + 760.0);
    // Wider than the screen, it starts at its left edge.
    assert_eq!(dock_left(plain, 2400.0), -1920.0);

    let off_centre = DockScreen {
        notch: Some((
            20.0,
            Notch {
                width: 100.0,
                height: 32.0,
            },
        )),
        ..air
    };
    assert_eq!(dock_left(off_centre, 430.0), 0.0);
}

#[test]
fn a_second_click_soon_after_makes_a_double_click() {
    let now = Instant::now();
    let ms = Duration::from_millis;
    let interval = ms(500);
    let mut run = ClickRun::default();

    assert_eq!(run.at(now, interval), Clicks::Single);
    assert_eq!(run.click(now, now + ms(80), interval), Clicks::Single);
    // The press of the second click already knows, so the microphone can
    // open for the live mode it starts.
    assert_eq!(run.at(now + ms(300), interval), Clicks::Double);
    assert_eq!(
        run.click(now + ms(300), now + ms(380), interval),
        Clicks::Double
    );
    // A third click starts over.
    assert_eq!(
        run.click(now + ms(500), now + ms(580), interval),
        Clicks::Single
    );
}

#[test]
fn clicks_far_apart_or_a_drag_between_are_single() {
    let now = Instant::now();
    let ms = Duration::from_millis;
    let interval = ms(500);
    let mut run = ClickRun::default();

    run.click(now, now + ms(80), interval);
    assert_eq!(
        run.click(now + ms(700), now + ms(780), interval),
        Clicks::Single
    );

    run.break_off();
    assert_eq!(
        run.click(now + ms(900), now + ms(980), interval),
        Clicks::Single
    );
}

#[test]
fn beside_the_bar_the_robot_sits_left_of_its_field() {
    let at = beside_bar(PhysicalPosition::new(400.0, 200.0), 2.0);
    assert_eq!(
        at,
        point(400.0 - (BAR_GAP + CELL / 2.0) * 2.0, 200.0 + 64.0)
    );

    // The robot's square ends the gap short of the bar, level with its field.
    let robot = frame(
        at,
        PhysicalSize::new(CELL * 2.0, CELL * 2.0),
        2.0,
        SCREEN_2X,
        false,
    );
    assert_eq!(robot.x + CELL * 2.0, 400.0 - BAR_GAP * 2.0);
    assert_eq!(robot.y + CELL, 200.0 + BAR_FIELD);
}

const SCREEN_2X: Area = Area {
    x: 0.0,
    y: 50.0,
    width: 2880.0,
    height: 1750.0,
};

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

/// A Mac Studio's display: no housing, no menu bar areas beside one.
fn studio() -> Display {
    Display {
        frame: Area {
            x: 0.0,
            y: 0.0,
            width: 2560.0,
            height: 1440.0,
        },
        visible: Area {
            x: 0.0,
            y: 0.0,
            width: 2560.0,
            height: 1440.0 - 25.0,
        },
        inset: 0.0,
        left: 0.0,
        right: 0.0,
    }
}

#[test]
fn the_notch_is_found_on_a_screen_with_one_and_none_elsewhere() {
    assert_eq!(
        air().notch(),
        Some((
            640.0,
            Notch {
                width: 190.0,
                height: 32.0,
            },
        ))
    );
    assert_eq!(studio().notch(), None);

    // A screen in a mode that hides the housing reports areas but no inset.
    let hidden = Display {
        inset: 0.0,
        ..air()
    };
    assert_eq!(hidden.notch(), None);
}

#[test]
fn a_screen_without_a_notch_keeps_what_the_menu_bar_leaves() {
    let studio = studio();
    assert_eq!(studio.safe_top(), 1415.0);
    assert_eq!(
        studio.safe_area(1440.0),
        Area {
            x: 0.0,
            y: 25.0,
            width: 2560.0,
            height: 1415.0,
        }
    );

    // With the menu bar hidden it may reach the top: nothing covers it.
    let hidden = Display {
        visible: Area {
            height: 1440.0,
            ..studio.visible
        },
        ..studio
    };
    assert_eq!(hidden.safe_top(), 1440.0);
    assert_eq!(hidden.safe_area(1440.0).y, 0.0);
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

#[test]
fn a_notched_screen_beside_the_main_one_keeps_below_its_own_housing() {
    // The Air is to the left of a taller main display, its bottom level
    // with the main one's, its menu bar hidden.
    let air = Display {
        frame: Area {
            x: -1470.0,
            ..air().frame
        },
        visible: Area {
            x: -1470.0,
            y: 0.0,
            width: 1470.0,
            height: 956.0,
        },
        ..air()
    };
    let area = air.safe_area(1440.0);
    assert_eq!(area.x, -1470.0);
    // From the main display's top: 1440 - 956 to the Air's top, then 32.
    assert_eq!(area.y, 1440.0 - 956.0 + 32.0);
    assert_eq!(area.height, 924.0);

    let dock = air.dock();
    assert_eq!(dock.top, 956.0);
    assert_eq!(dock_left(dock, 430.0), -1470.0 + 520.0);
}
