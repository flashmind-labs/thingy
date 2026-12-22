use super::*;
use iroh::SecretKey;

fn monday() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 2).expect("a real date")
}

#[tokio::test]
async fn each_key_gets_its_own_count_and_a_new_day_starts_over() {
    let limit = KeyLimit::spawn(2).expect("inside a runtime");
    let a = SecretKey::generate().public();
    let b = SecretKey::generate().public();
    let tuesday = monday().succ_opt().expect("a next day");

    for expected in [true, true, false] {
        assert_eq!(
            limit.take(a, monday()).await.expect("the task runs"),
            expected
        );
    }

    assert!(limit.take(b, monday()).await.expect("the task runs"));
    assert!(limit.take(a, tuesday).await.expect("the task runs"));
}

#[tokio::test]
async fn a_report_given_back_can_be_sent_again() {
    let limit = KeyLimit::spawn(1).expect("inside a runtime");
    let key = SecretKey::generate().public();
    assert!(limit.take(key, monday()).await.expect("the task runs"));
    limit.give_back(key, monday()).await.expect("the task runs");
    assert!(limit.take(key, monday()).await.expect("the task runs"));
    assert!(!limit.take(key, monday()).await.expect("the task runs"));
}
