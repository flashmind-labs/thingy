use super::*;
use flashmind::core::ConversationEntry;

fn image(data: &str) -> ContentPart {
    ContentPart::Image {
        media_type: "image/jpeg".into(),
        data: data.into(),
    }
}

fn texts(parts: &[ContentPart]) -> Vec<String> {
    parts
        .iter()
        .map(|part| match part {
            ContentPart::Text { text } => text.clone(),
            ContentPart::Image { data, .. } => format!("<{data}>"),
            ContentPart::Audio { data, .. } => format!("<{data}>"),
            _ => String::new(),
        })
        .collect()
}

#[test]
fn swaps_described_images_and_keeps_failed_ones() {
    let started = Utc::now();
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user_with_parts(
        "which is cheaper?",
        labelled(&[image("a"), image("b"), image("c")]),
    ));
    let descriptions = Descriptions {
        images: vec![Some("receipt, 4 EUR".into()), None, Some("menu".into())],
        audio: Vec::new(),
    };

    replace_with_descriptions(&mut conversation, Described::Opener(started), &descriptions);

    let EntryKind::User {
        parts: Some(parts), ..
    } = &conversation.entries()[0].kind
    else {
        panic!("the user message lost its parts");
    };
    assert_eq!(
        texts(parts),
        [
            "[Image 1: receipt, 4 EUR]",
            "Image 2:",
            "<b>",
            "[Image 3: menu]"
        ]
    );
}

#[test]
fn swaps_transcribed_audio_and_keeps_the_rest() {
    let started = Utc::now();
    let audio = |name: &str| {
        [
            attachments::audio_label(name),
            ContentPart::Audio {
                media_type: "audio/wav".into(),
                filename: name.into(),
                data: name.into(),
            },
        ]
    };
    let file = ContentPart::Text {
        text: "<file name=\"a.txt\">".into(),
    };
    let mut parts = vec![image("a")];
    parts.extend(audio("talk"));
    parts.push(file);
    parts.extend(audio("tune"));
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user_with_parts("what is this?", parts));
    let descriptions = Descriptions {
        images: Vec::new(),
        audio: vec![Some("said".into()), None],
    };

    replace_with_descriptions(&mut conversation, Described::Opener(started), &descriptions);

    let EntryKind::User {
        parts: Some(parts), ..
    } = &conversation.entries()[0].kind
    else {
        panic!("the user message lost its parts");
    };
    assert_eq!(
        texts(parts),
        [
            "<a>",
            "said",
            "Audio file \"tune\":",
            "<tune>",
            "<file name=\"a.txt\">"
        ]
    );
}
