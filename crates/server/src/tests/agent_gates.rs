use super::*;

fn call(name: &str, success: bool) -> Call {
    Call {
        name: name.into(),
        success,
    }
}

#[test]
fn a_shown_map_or_a_schedule_settles_its_check() {
    let calls = [call("open_maps", true), call("schedule_once", false)];
    let draft = Draft {
        asked: "Where should I go?",
        reply: "Head to the Gucci flagship.",
        calls: &calls,
        scheduled: &[],
        can_map: true,
        can_schedule: true,
    };
    let settled: Vec<_> = CHECKS
        .iter()
        .filter(|check| (check.settled)(&draft))
        .map(|check| check.key)
        .collect();
    assert_eq!(settled, ["map"]);
}
