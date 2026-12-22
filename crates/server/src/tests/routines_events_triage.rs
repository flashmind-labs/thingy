use super::*;

fn inform(urgency: Urgency) -> Triage {
    Triage::Inform {
        summary: "Ana asked for a review.".to_owned(),
        why: "A person is waiting.".to_owned(),
        urgency,
        refs: vec![1],
    }
}

#[test]
fn only_an_inform_now_with_a_wake_left_wakes() {
    assert_eq!(route(&inform(Urgency::Now), true), Route::Wake);
    assert_eq!(route(&inform(Urgency::Now), false), Route::Defer);
    assert_eq!(route(&inform(Urgency::Later), true), Route::Defer);
    let ignore = Triage::Ignore {
        reason: "Spam.".to_owned(),
    };
    assert_eq!(route(&ignore, true), Route::Drop);
}
