use super::*;
use base64::engine::general_purpose::STANDARD;

fn scrubber(secret: &str) -> Scrubber {
    Scrubber::new([&SecretString::from(secret)])
}

#[test]
fn the_secret_itself_is_hidden() {
    let scrub = scrubber("hunter2!");

    assert_eq!(scrub.scrub("pw=hunter2! ok"), "pw=[secret] ok");
    assert_eq!(scrub.scrub("nothing here"), "nothing here");
}

#[test]
fn encoded_forms_are_hidden() {
    let secret = "s3cr et/pw";
    let scrub = scrubber(secret);

    for encoded in [
        STANDARD.encode(secret),
        STANDARD.encode(format!("{secret}\n")),
        URL_SAFE_NO_PAD.encode(secret),
        hex::encode(secret),
        hex::encode(secret).to_uppercase(),
        "s3cr%20et%2Fpw".to_owned(),
        "s3cr+et%2Fpw".to_owned(),
    ] {
        let text = format!("out: {encoded}\n");
        assert_eq!(scrub.scrub(&text), "out: [secret]\n", "{encoded}");
    }
}

#[test]
fn an_empty_scrubber_changes_nothing() {
    let scrub = Scrubber::new([&SecretString::from("")]);

    assert!(scrub.is_empty());
    assert_eq!(scrub.scrub("anything"), "anything");
}

#[test]
fn the_start_of_a_secret_at_the_end_is_held_back() {
    let scrub = scrubber("hunter2");

    assert_eq!(scrub.unfinished(b"text hun"), 3);
    assert_eq!(scrub.unfinished(b"text"), 0);
    assert_eq!(scrub.unfinished(b"hunter2"), 0);
}

#[test]
fn a_named_secret_is_hidden_as_its_own_mark() {
    let token = SecretString::from("fake-token-42");
    let typed = SecretString::from("typed-pw-7");
    let scrub = Scrubber::named([("[SECRET:GITHUB_TOKEN]", &token), (MARK, &typed)]);

    assert_eq!(
        scrub.scrub("a fake-token-42 b typed-pw-7"),
        "a [SECRET:GITHUB_TOKEN] b [secret]"
    );
    assert_eq!(
        scrub.scrub(&STANDARD.encode("fake-token-42")),
        "[SECRET:GITHUB_TOKEN]"
    );
}
