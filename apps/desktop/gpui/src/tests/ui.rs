use super::scale::{cubic_bezier, keyframes};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_cubic_bezier_starts_and_ends_where_css_does() {
    let ease = cubic_bezier([0.2, 0.8, 0.2, 1.]);
    assert!(close(ease(0.), 0.));
    assert!(close(ease(1.), 1.));
    assert!(close(ease(-1.), 0.));
    assert!(close(ease(2.), 1.));
}

#[test]
fn a_linear_bezier_is_linear() {
    let linear = cubic_bezier([0.25, 0.25, 0.75, 0.75]);
    for t in [0.1, 0.3, 0.5, 0.9] {
        assert!(close(linear(t), t), "{t}");
    }
}

#[test]
fn the_ease_out_curve_runs_ahead_of_time() {
    // `--glide` covers most of the way early on.
    let glide = cubic_bezier([0.22, 1., 0.36, 1.]);
    assert!(glide(0.25) > 0.6);
    assert!(glide(0.25) < glide(0.5));
}

#[test]
fn keyframes_hold_between_equal_stops_and_ease_each_step() {
    let linear = |p: f32| p;
    let blink = [(0., 1.), (0.92, 1.), (0.95, 0.1), (1., 1.)];
    assert!(close(keyframes(&blink, 0.5, &linear), 1.));
    assert!(close(keyframes(&blink, 0.95, &linear), 0.1));
    assert!(close(keyframes(&blink, 0.975, &linear), 0.55));
    assert!(close(keyframes(&blink, 1., &linear), 1.));

    let square = |p: f32| p * p;
    assert!(close(keyframes(&[(0., 0.), (1., 10.)], 0.5, &square), 2.5));
}

#[test]
fn keyframes_without_stops_are_zero() {
    assert!(close(keyframes(&[], 0.5, &|p| p), 0.));
}
