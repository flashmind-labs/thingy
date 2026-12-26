use super::*;

fn handed<'a>(name: &'a str, mime: &'a str, data: &'a [u8]) -> Handed<'a> {
    Handed { name, mime, data }
}

#[test]
fn names_cannot_break_out_of_the_tag() {
    let text = describe(&handed("a\"><b.txt", "text/plain", b"hi"));
    assert!(text.starts_with("<file name=\"a&quot;>&lt;b.txt\""));
}

#[test]
fn hears_the_formats_every_hearing_model_takes() {
    let sent_as = |name: &str, mime: &str| match heard(&handed(name, mime, b"abc")) {
        Some(ContentPart::Audio {
            media_type, data, ..
        }) => {
            assert_eq!(data, "YWJj");
            Some(media_type)
        }
        _ => None,
    };

    assert_eq!(
        sent_as("a.mp3", "audio/mpeg").as_deref(),
        Some("audio/mpeg")
    );
    assert_eq!(
        sent_as("a.m4a", "audio/x-m4a").as_deref(),
        Some("audio/m4a")
    );
    assert_eq!(sent_as("a.m4a", "audio/mp4").as_deref(), Some("audio/m4a"));
    assert_eq!(sent_as("A.WAV", "").as_deref(), Some("audio/wav"));
    assert_eq!(
        sent_as("a", "audio/ogg; codecs=opus").as_deref(),
        Some("audio/ogg")
    );
    assert_eq!(sent_as("a.flac", "audio/flac"), None);
    assert_eq!(sent_as("mp3", ""), None);
    assert_eq!(sent_as("notes.mp3", "text/plain"), None);
}

#[test]
fn every_kind_of_audio_can_be_transcribed() {
    for mime in crate::protocol::VOICE_TYPES {
        let kind = handed("a", mime, b"").audio().expect("a known kind");
        assert!(crate::protocol::VOICE_TYPES.contains(&kind.transcribed_as()));
    }
}
