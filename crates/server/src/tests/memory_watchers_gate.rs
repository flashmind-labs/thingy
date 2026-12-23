use super::*;
use crate::store::TurnRecord;
use chrono::TimeDelta;
use uuid::Uuid;

fn said(at: DateTime<Utc>, score: Option<f64>) -> StoredMessage {
    StoredMessage {
        id: 1,
        chat_id: Uuid::nil(),
        turn_id: None,
        sent_at: at,
        author_id: None,
        body: StoredBody::User {
            content: "I moved to Porto".to_owned(),
            turn: TurnRecord {
                memory_score: score,
                ..TurnRecord::default()
            },
        },
        images: Vec::new(),
    }
}

#[test]
fn only_turns_the_keeper_missed_are_read_again() {
    let now = Utc::now();
    let later = Some(now + TimeDelta::seconds(1));
    let earlier = Some(now - TimeDelta::seconds(1));

    assert!(!unkept(&[said(now, Some(0.9))], later), "read already");
    assert!(
        unkept(&[said(now, Some(0.9))], earlier),
        "the keeper failed"
    );
    assert!(unkept(&[said(now, None)], earlier), "nothing scored it");
    assert!(unkept(&[said(now, None)], None), "the keeper never ran");
    assert!(!unkept(&[said(now, Some(0.01))], earlier), "small talk");
    assert!(unkept(
        &[said(now, Some(0.01)), said(now, Some(0.5))],
        earlier
    ));
    assert!(!unkept(&[], None));
}
