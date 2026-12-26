use super::*;
use flashmind::core::ConversationEntry;
use flashmind::tools::mcp::{McpBlob, McpContent, McpToolCallResult};

fn image(data: &str) -> ContentPart {
    ContentPart::Image {
        media_type: "image/jpeg".into(),
        data: data.into(),
    }
}

/// The data of every attachment the model gets, oldest first.
fn sent(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .flat_map(|message| message.parts.iter().flatten())
        .filter_map(|part| match part {
            ContentPart::Image { data, .. } | ContentPart::Document { data, .. } => {
                Some(data.clone())
            }
            _ => None,
        })
        .collect()
}

fn screenshots(count: usize) -> Conversation {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("look at my screen"));

    for n in 0..count {
        conversation.add(ConversationEntry::assistant("again"));
        conversation.add(ConversationEntry::tool_with_parts(
            n.to_string(),
            "Screenshot of mac",
            vec![image(&format!("shot {n}"))],
        ));
    }

    conversation
}

#[test]
fn only_the_newest_attachments_are_sent() {
    let mut messages = screenshots(6).to_messages();
    keep_recent(&mut messages);
    assert_eq!(sent(&messages), ["shot 3", "shot 4", "shot 5"]);
    let notes = messages
        .iter()
        .flat_map(|message| message.parts.iter().flatten())
        .filter(
            |part| matches!(part, ContentPart::Text { text } if text.contains("no longer shown")),
        )
        .count();
    assert_eq!(notes, 3);
}

#[test]
fn a_large_pdf_fails_the_tool_call_instead_of_reaching_the_model() {
    let result = McpToolCallResult {
        content: vec![McpContent::Blob(McpBlob {
            uri: Some("fastmail:2026-05-23_Statement.pdf".into()),
            mime_type: Some("application/pdf".into()),
            data: "JVBE".repeat(916 * 1024 / 3),
        })],
        is_error: false,
    }
    .into_tool_result("1");
    assert!(!result.is_success());
    assert!(result.content().iter().all(
            |part| matches!(part, ContentPart::Text { text } if text.starts_with("2026-05-23_Statement.pdf is 916 KB"))
        ));
}

#[test]
fn a_saved_turn_keeps_no_attachment_data() {
    let mut conversation = screenshots(2);
    conversation.add(ConversationEntry::tool_with_parts(
        "pdf",
        "Attached report.pdf",
        vec![ContentPart::Document {
            media_type: "application/pdf".into(),
            filename: "report.pdf".into(),
            data: "cGRm".into(),
        }],
    ));
    drop_attachments(&mut conversation);
    let saved = serde_json::to_string(&conversation).expect("it serializes");
    assert!(
        !saved.contains("shot 0") && !saved.contains("cGRm"),
        "{saved}"
    );
    assert!(sent(&conversation.to_messages()).is_empty());
    let EntryKind::Tool { output, .. } = &conversation.entries()[2].kind else {
        panic!("a tool result");
    };
    assert!(output.starts_with("Screenshot of mac\n[The attachment is no longer shown"));
}

/// Hears or not, and keeps what it was sent.
struct Ears {
    hears: bool,
    sent: std::sync::Mutex<Vec<Message>>,
}

#[async_trait::async_trait]
impl LlmProvider for Ears {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> flashmind::types::Provider {
        flashmind::types::Provider::OpenRouter
    }
    async fn capabilities(
        &self,
        _model: &flashmind::types::Model,
    ) -> flashmind::types::ModelCapabilities {
        flashmind::types::ModelCapabilities {
            audio: self.hears,
            ..Default::default()
        }
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        *self.sent.lock().expect("the messages are available") = request.messages;
        Box::pin(futures::stream::empty())
    }
}

#[tokio::test]
async fn audio_in_the_history_goes_only_to_a_model_that_hears() {
    for hears in [true, false] {
        let inner = Arc::new(Ears {
            hears,
            sent: Default::default(),
        });
        let audio = ContentPart::Audio {
            media_type: "audio/wav".into(),
            filename: "memo.wav".into(),
            data: "YWJj".into(),
        };
        let request = CompletionRequest {
            model: "openrouter:test/model".parse().expect("a model name"),
            messages: vec![
                Message::user_with_parts("What is this?", vec![image("shot"), audio]),
                Message::user("And now?"),
            ],
            tools: Vec::new(),
            max_tokens: None,
            reasoning: flashmind::types::ReasoningLevel::Off,
            reasoning_summary: None,
            sampling: Default::default(),
            modalities: Vec::new(),
            audio_config: None,
            image_config: None,
            user: None,
            provider_preferences: None,
            session_id: None,
        };
        let mut events = RecentAttachments::new(inner.clone()).complete(request);
        while events.next().await.is_some() {}

        let messages = inner
            .sent
            .lock()
            .expect("the messages are available")
            .clone();
        assert_eq!(messages.len(), 2);
        assert_eq!(has_audio(&messages), hears);
        assert_eq!(sent(&messages), ["shot"], "the rest stays");
    }
}
