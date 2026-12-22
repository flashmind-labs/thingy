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
