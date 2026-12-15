use super::*;

const SCREEN: Area = Area {
    x: 0.0,
    y: 50.0,
    width: 1000.0,
    height: 700.0,
};

#[test]
fn the_orb_sits_below_and_right_of_the_pointer() {
    assert_eq!(
        beside((100.0, 200.0), (240.0, 112.0), SCREEN, 10.0),
        (110.0, 210.0)
    );
}

#[test]
fn near_an_edge_it_flips_to_stay_on_screen() {
    assert_eq!(
        beside((900.0, 700.0), (240.0, 112.0), SCREEN, 10.0),
        (650.0, 578.0)
    );
}

#[test]
fn a_window_too_big_to_flip_stays_inside() {
    // Under the menu bar, and too tall for either side of the pointer.
    assert_eq!(
        beside((500.0, 60.0), (240.0, 690.0), SCREEN, 10.0),
        (510.0, 50.0)
    );
}
