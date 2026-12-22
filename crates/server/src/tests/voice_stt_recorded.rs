use super::*;
use crate::voice::VoiceConfig;
use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, CompletionStream, FinishReason, LlmProvider, ModelInfo, Provider,
    StreamEvent, SttRequest,
};
use std::sync::Mutex;

/// Hears "one", "two" and so on, and refuses the language it is told to.
#[derive(Default)]
struct Counts {
    refuses: Option<&'static str>,
    fails: bool,
    asked: Mutex<Vec<SttRequest>>,
}

#[async_trait]
impl LlmProvider for Counts {
    fn name(&self) -> &str {
        "counts"
    }
    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        None
    }
    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        unreachable!("dictation completes nothing")
    }
    fn transcribe(&self, request: SttRequest) -> CompletionStream {
        let refused = self.fails
            || (request.language.is_some() && request.language.as_deref() == self.refuses);
        let mut asked = self.asked.lock().unwrap();
        asked.push(request);
        let word = ["one", "two", "three"][(asked.len() - 1) % 3];
        Box::pin(async_stream::stream! {
            if refused {
                yield Err(anyhow::anyhow!("STT API error (400 Bad Request): no"));
            } else {
                yield Ok(StreamEvent::ContentDelta(format!(" {word}. ")));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

fn sound(ms: usize) -> Vec<u8> {
    3000i16.to_le_bytes().repeat(ms * SECOND / 2000)
}

fn quiet(ms: usize) -> Vec<u8> {
    vec![0; ms * SECOND / 1000]
}

async fn dictate(
    provider: Arc<Counts>,
    audio: Vec<Vec<u8>>,
    speaks: &str,
) -> Vec<Result<Heard, String>> {
    let voice = Arc::new(Voice::new(provider, None, VoiceConfig::default()));
    let stt = RecordedStt::new(voice, "vendor/hears".into());
    let mut session = stt
        .open_for(None, Languages::named_in(speaks))
        .await
        .expect("it opens");

    for chunk in audio {
        session.audio.send(chunk).await.expect("it takes audio");
    }
    drop(session.audio);

    let mut heard = Vec::new();
    while let Some(event) = session.heard.recv().await {
        heard.push(event.map_err(|error| error.to_string()));
    }
    heard
}

#[tokio::test]
async fn each_pause_sends_a_phrase_and_the_words_come_in_order() {
    let provider = Arc::new(Counts::default());
    let audio = vec![sound(500), quiet(800), sound(400), quiet(100), sound(300)];
    let heard = dictate(provider.clone(), audio, "").await;
    assert_eq!(
        heard,
        [
            Ok(Heard::Delta("one.".into())),
            Ok(Heard::Delta(" two.".into())),
            Ok(Heard::Done("one. two.".into())),
        ]
    );
    let asked = provider.asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "a short breath ends no phrase");
    assert_eq!(asked[0].model, "vendor/hears");
    assert_eq!(asked[0].media_type, "audio/wav");
    assert!(asked[0].audio.starts_with(b"RIFF"));
    // 500 ms of sound with its 700 ms pause, after the 44-byte header.
    assert_eq!(asked[0].audio.len(), 44 + SECOND * 12 / 10);
    assert_eq!(asked[0].language, None);
}

#[tokio::test]
async fn silence_and_clicks_are_never_sent() {
    let provider = Arc::new(Counts::default());
    let audio = vec![quiet(3000), sound(40), quiet(1000)];
    let heard = dictate(provider.clone(), audio, "").await;
    assert_eq!(heard, [Ok(Heard::Done(String::new()))]);
    assert!(provider.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn one_language_is_named_until_the_model_refuses_it() {
    let languages = |provider: &Counts| -> Vec<Option<String>> {
        let asked = provider.asked.lock().unwrap();
        asked
            .iter()
            .map(|request| request.language.clone())
            .collect()
    };
    let refuses = Arc::new(Counts {
        refuses: Some("ca"),
        ..Counts::default()
    });
    let heard = dictate(refuses.clone(), vec![sound(500)], "Speaks Catalan").await;
    assert_eq!(heard.last(), Some(&Ok(Heard::Done("two.".into()))));
    assert_eq!(languages(&refuses), [Some("ca".to_owned()), None]);

    let several = Arc::new(Counts::default());
    dictate(
        several.clone(),
        vec![sound(500)],
        "Speaks Spanish and English",
    )
    .await;
    assert_eq!(languages(&several), [None]);
}

#[tokio::test]
async fn a_failed_phrase_ends_the_dictation() {
    let provider = Arc::new(Counts {
        fails: true,
        ..Counts::default()
    });
    let heard = dictate(provider, vec![sound(500)], "").await;
    assert_eq!(heard, [Err(SttError::Provider.to_string())]);
}

#[test]
fn someone_who_never_pauses_is_cut_at_a_breath_or_the_limit() {
    let mut phrases = Phrases::new(PAUSE);
    assert!(phrases.push(&sound(21_000)).is_empty());
    assert_eq!(phrases.push(&quiet(200)).len(), 1);

    let ended = phrases.push(&sound(41_000));
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].len(), MAX_PHRASE);
    assert_eq!(phrases.cut().map(|rest| rest.len()), Some(SECOND));
}

#[test]
fn only_a_moment_before_the_first_sound_is_kept() {
    let mut phrases = Phrases::new(PAUSE);
    phrases.push(&quiet(10_000));
    phrases.push(&sound(500));
    assert_eq!(
        phrases.cut().map(|phrase| phrase.len()),
        Some(LEAD_IN + SECOND / 2)
    );
}
