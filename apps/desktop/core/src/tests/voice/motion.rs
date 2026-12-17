use super::*;

fn desktop() -> Desktop {
    Desktop {
        top: 800.0,
        screens: vec![(
            Area {
                x: 0.0,
                y: 0.0,
                width: 1200.0,
                height: 800.0,
            },
            2.0,
        )],
    }
}

#[test]
fn a_paused_release_has_no_momentum() {
    let at = Point { x: 100.0, y: 200.0 };
    let samples = VecDeque::from([(0.0, Point { x: 50.0, ..at }), (0.01, at), (0.07, at)]);
    assert_eq!(velocity(&samples), Point { x: 0.0, y: 0.0 });
}

#[test]
fn free_flight_slows_to_the_same_spot_at_both_refresh_rates() {
    for fps in [60, 120] {
        let mut flight = Flight {
            at: Point { x: 200.0, y: 200.0 },
            v: Point { x: 960.0, y: 0.0 },
            landing: None,
        };
        let mut previous = 960.0;
        let screen = desktop();
        for _ in 0..fps * 4 {
            let x = flight.at.x;
            if flight.step(&screen, 1.0 / f64::from(fps)) {
                break;
            }
            let speed = (flight.at.x - x) * f64::from(fps);
            assert!(
                speed >= 0.0 && speed <= previous + 0.001,
                "{speed} after {previous}"
            );
            previous = speed;
        }
        assert!((flight.at.x - 500.0).abs() < 0.01);
    }
}

#[test]
fn a_glancing_hit_slides_along_the_edge_to_the_corner() {
    let mut flight = Flight {
        at: Point { x: 55.0, y: 200.0 },
        v: Point {
            x: -3000.0,
            y: -1200.0,
        },
        landing: None,
    };
    let screen = desktop();
    flight.step(&screen, 1.0 / 120.0);
    assert!(flight.v.y < 0.0);

    for _ in 0..360 {
        assert_eq!(flight.at.x, HALF + MARGIN);
        assert_eq!(flight.v.x, 0.0);
        assert!(flight.at.y >= HALF + MARGIN && flight.v.y <= 0.0);

        if flight.step(&screen, 1.0 / 120.0) {
            break;
        }
    }

    assert_eq!(flight.at, Point { x: INSET, y: INSET });
    assert_eq!(flight.v, Point { x: 0.0, y: 0.0 });
    assert_eq!(flight.landing, Some(flight.at));
}

#[test]
fn a_throw_crosses_a_shared_edge_and_stops_at_the_far_edge() {
    let mut screen = desktop();
    screen.screens.push((
        Area {
            x: 1200.0,
            y: 25.0,
            width: 900.0,
            height: 700.0,
        },
        1.0,
    ));
    let mut flight = Flight {
        at: Point {
            x: 1120.0,
            y: 400.0,
        },
        v: Point { x: 4000.0, y: 0.0 },
        landing: None,
    };

    for _ in 0..360 {
        if flight.step(&screen, 1.0 / 120.0) {
            break;
        }
        assert!(flight.v.x >= 0.0);
    }

    assert_eq!(flight.at.x, 2100.0 - INSET);
    assert_eq!(flight.v.x, 0.0);
}
