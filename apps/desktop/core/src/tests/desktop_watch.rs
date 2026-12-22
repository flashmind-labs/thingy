use super::*;

#[test]
fn at_most_four_looks_a_second_however_much_is_noticed() {
    let start = Instant::now();
    let mut throttle = Throttle::new(PUSH_GAP);
    let mut looks = 0;

    for ms in (0..1000).step_by(10) {
        throttle.note(Noticed::Pixels);

        if throttle.due(start + Duration::from_millis(ms)).is_some() {
            looks += 1;
        }
    }

    assert_eq!(looks, 4);
}
