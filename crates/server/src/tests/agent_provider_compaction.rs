use async_trait::async_trait;
use flashmind::{
    core::{Conversation, ConversationEntry},
    types::{
        AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Model, NativeCompaction,
        NativeReasoningFormat, Provider, ReasoningDetails, TokenUsage, ToolDefinition,
    },
};

struct Native;

#[async_trait]
impl LlmProvider for Native {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        Box::pin(futures::stream::empty())
    }
    async fn compact(
        &self,
        _: CompletionRequest,
        _: &str,
    ) -> anyhow::Result<Option<NativeCompaction>> {
        Ok(Some(NativeCompaction {
            context: ReasoningDetails::native(
                NativeReasoningFormat::Responses,
                vec![serde_json::json!({"type":"compaction","encrypted_content":"opaque"})],
            ),
            summary: "Context compacted.".into(),
            usage: TokenUsage::default(),
        }))
    }
}

// Why `MultiProvider` and the wrappers do not forward `compact`: the checkpoint drops the
// history and replays only with the same model and tools, and a chat's tools change between
// turns. When this fails, flashmind keeps a fallback and native compaction can be forwarded.
#[tokio::test]
async fn a_native_checkpoint_loses_the_history_when_the_tools_change() {
    let model: Model = "openai:test".parse().unwrap();
    let mut chat = Conversation::with_system("system");
    chat.add(ConversationEntry::user("My flight is BA117."));
    chat.add(ConversationEntry::assistant("Noted."));
    chat.compact_with_llm_keeping_tokens(&Native, &model, 0)
        .await
        .unwrap()
        .unwrap();

    chat.set_compaction_context(
        &AgentLlmConfig::new(model.clone()),
        vec![ToolDefinition {
            name: "web_search".into(),
            description: "Search.".into(),
            parameters: serde_json::json!({"type":"object"}),
            deferred: false,
        }],
    );
    let sent = chat.to_messages_for_model(&model);

    assert!(
        sent.iter()
            .all(|message| !message.content.contains("BA117"))
    );
    assert!(
        sent.iter()
            .all(|message| message.reasoning_details.is_empty())
    );
}
