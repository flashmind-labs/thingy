use super::*;

#[test]
fn languages_come_in_the_order_the_memory_names_them() {
    let speaks = Languages::named_in("Speaks Spanish and English, writing Spanish for banks.");
    assert_eq!(speaks.first(), Some(Lang::Spa));
    assert_eq!(speaks.others(), [Lang::Eng]);
    let more = Languages::named_in("Speaks Spanish, English, Dutch and Catalan/Valencian.");
    assert_eq!(
        more,
        Languages(vec![Lang::Spa, Lang::Eng, Lang::Nld, Lang::Cat])
    );
    // As the logs name them.
    assert_eq!(more.to_string(), "spa,eng,nld,cat");
    // Only whole words name a language.
    assert!(Languages::named_in("Speaks Englishy jargon").is_empty());
    assert!(Languages::named_in("").is_empty());
}

#[test]
fn text_in_a_script_the_user_never_writes_is_not_theirs() {
    let speaks = Languages::named_in("Speaks Spanish and English");
    assert!(speaks.could_write("Hola, ¿qué tal?"));
    assert!(speaks.could_write("What's the weather like?"));
    assert!(!speaks.could_write("سلام و احوالپرسی"));
    assert!(!speaks.could_write("Привет"));
    // Digits alone have no script.
    assert!(speaks.could_write("42"));
}

#[test]
fn without_languages_anything_goes() {
    assert!(Languages::default().could_write("سلام"));
}

#[test]
fn japanese_takes_kanji_alone() {
    let speaks = Languages::named_in("Speaks Japanese");
    assert!(speaks.could_write("東京"));
    assert!(speaks.could_write("こんにちは"));
}
