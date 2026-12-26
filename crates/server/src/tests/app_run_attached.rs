use crate::{
    agent::models::ModelChoices,
    app::{App, Draws, Message, ServerTools},
    protocol::{DeviceKind, Upload},
    store::{Account, CreateRun, TestDb},
};
use async_trait::async_trait;
use flashmind::{
    core::EntryKind,
    types::{
        AgentLlmConfig, CompletionRequest, CompletionStream, ContentPart, FinishReason,
        LlmProvider, Model, ModelCapabilities, Provider, StreamEvent, SttRequest,
    },
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::timeout;
use uuid::Uuid;

const SAID: &str = "Buy milk on Friday.";

/// Answers at once and transcribes everything as `SAID`. It keeps what came
/// with the user's message in each chat request.
struct Ears {
    hears: bool,
    parts: Mutex<Vec<ContentPart>>,
}

#[async_trait]
impl LlmProvider for Ears {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    async fn capabilities(&self, _model: &Model) -> ModelCapabilities {
        ModelCapabilities {
            audio: self.hears,
            ..ModelCapabilities::default()
        }
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");

        if main {
            *self.parts.lock().expect("the parts are available") = request
                .messages
                .into_iter()
                .filter_map(|message| message.parts)
                .flatten()
                .collect();
        }

        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta(if main { "Noted." } else { "{}" }.into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
    fn transcribe(&self, _request: SttRequest) -> CompletionStream {
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta(SAID.into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// Sends `file` to a model that hears or not; the parts it was sent, then the
/// parts the chat's history keeps.
async fn sent_and_kept(hears: bool, file: Upload) -> (Vec<ContentPart>, Vec<ContentPart>) {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(Ears {
        hears,
        parts: Mutex::default(),
    });
    let model: Model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model.clone(), Vec::new()).await;
    let app = App::new(
        store,
        provider.clone(),
        AgentLlmConfig::new(model),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let message = Message {
        session_id: chat,
        request_id: Uuid::new_v4(),
        message: "What is this?".into(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        forget_prior: false,
        woken: None,
        images: Vec::new(),
        files: vec![file],
        voice: None,
        spoken: false,
        screen: None,
        answer: None,
        model: None,
        thinking: None,
        origin: DeviceKind::Desktop {},
        platform: None,
        draws: Draws::default(),
        handed: None,
        resumed: false,
        untrusted: false,
    };
    let CreateRun::Created(run) = app.submit(&user, message).await.expect("submitted") else {
        panic!("the run was not created");
    };

    if let Some(live) = app.live(&run.id).await {
        timeout(Duration::from_secs(30), live.done.cancelled())
            .await
            .expect("the run finishes");
    }

    let sent = provider
        .parts
        .lock()
        .expect("the parts are available")
        .clone();
    let context = user
        .context(chat)
        .await
        .expect("the context is read")
        .expect("the chat has a context");
    let kept = context
        .conversation
        .entries()
        .iter()
        .filter_map(|entry| match &entry.kind {
            EntryKind::User { parts, .. } => parts.clone(),
            _ => None,
        })
        .flatten()
        .collect();
    (sent, kept)
}

fn recording(name: &str, mime: &str) -> Upload {
    Upload {
        name: name.into(),
        mime: mime.into(),
        data: b"abc".to_vec(),
    }
}

fn is_transcript(parts: &[ContentPart]) -> bool {
    matches!(parts, [ContentPart::Text { text }] if text.starts_with("<file name=") && text.contains(SAID))
}

#[tokio::test]
async fn a_model_that_hears_gets_the_audio_and_the_chat_keeps_its_transcript() {
    let (sent, kept) = sent_and_kept(true, recording("memo.m4a", "audio/x-m4a")).await;

    assert!(
        matches!(
            &sent[..],
            [ContentPart::Text { .. }, ContentPart::Audio { media_type, data, .. }]
                if media_type == "audio/m4a" && data == "YWJj"
        ),
        "{sent:?}"
    );
    assert!(is_transcript(&kept), "{kept:?}");
}

#[tokio::test]
async fn audio_a_model_does_not_take_is_transcribed_first() {
    let (deaf, kept) = sent_and_kept(false, recording("memo.mp3", "audio/mpeg")).await;
    assert!(is_transcript(&deaf), "{deaf:?}");
    assert!(is_transcript(&kept), "{kept:?}");

    let (refused, _) = sent_and_kept(true, recording("memo.flac", "audio/flac")).await;
    assert!(is_transcript(&refused), "{refused:?}");
}
