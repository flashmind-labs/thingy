use super::*;

#[test]
fn closing_the_bar_never_hides_the_avatar() {
    // Hiding Thingy hides every window it has, the avatar too: with the
    // avatar up, Thingy only stops being the active app.
    assert_eq!(hand_back(true, false, true), HandBack::Deactivate);
    assert_eq!(hand_back(true, false, false), HandBack::HideApp);
}

#[test]
fn closing_the_bar_keeps_focus_where_it_belongs() {
    // The bar did not have the keyboard, or another window of Thingy's is
    // up and takes it.
    for avatar in [false, true] {
        assert_eq!(hand_back(false, false, avatar), HandBack::Keep);
        assert_eq!(hand_back(true, true, avatar), HandBack::Keep);
    }
}
