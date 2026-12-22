use super::*;

#[test]
fn a_reply_ending_on_a_question_gets_answers() {
    assert_eq!(
        Kind::of("Sure.\n\nWhat time should I remind you? Say \"tomorrow 9am\"."),
        Kind::Answers
    );
    assert_eq!(Kind::of("Want me to book it?"), Kind::Answers);
    assert_eq!(Kind::of("**Lunch or dinner?**"), Kind::Answers);
    assert_eq!(Kind::of("要我帮你预订吗？"), Kind::Answers);
    assert_eq!(Kind::of("هل أحجز الطاولة؟"), Kind::Answers);
    assert_eq!(Kind::of("Which one?\n\nIt opens at nine."), Kind::FollowUps);
    assert_eq!(
        Kind::of("Here it is: https://example.com/search?q=thingy"),
        Kind::FollowUps
    );
}
