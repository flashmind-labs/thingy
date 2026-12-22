use super::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::handshake::server::{Request as Upgrade, Response},
};

const KEY: &str = "test-key";

/// What the fake ElevenLabs saw of one session.
#[derive(Default)]
struct Seen {
    key: Option<String>,
    query: Option<String>,
    chunks: Vec<Value>,
}

/// One message the fake sends, after the client's `after`th chunk.
struct Line {
    after: usize,
    message: Message,
}

fn say(after: usize, message: Value) -> Line {
    Line {
        after,
        message: Message::text(message.to_string()),
    }
}

/// Serves one session: opens it, then plays `script`, each line once the
/// client sent its chunks, and keeps reading until the client goes.
async fn fake(script: Vec<Line>) -> (Url, Arc<Mutex<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let base = Url::parse(&format!(
        "ws://{}",
        listener.local_addr().expect("has an address")
    ))
    .expect("a valid URL");
    let seen = Arc::new(Mutex::new(Seen::default()));
    let record = seen.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accepts");
        let upgrade = record.clone();
        // The callback's error type is tungstenite's, a whole HTTP response.
        #[allow(clippy::result_large_err)]
        let mut socket = accept_hdr_async(stream, move |req: &Upgrade, res: Response| {
            let mut seen = upgrade.lock().expect("not poisoned in tests");
            seen.key = req
                .headers()
                .get(API_KEY_HEADER)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            seen.query = req.uri().query().map(str::to_owned);
            Ok(res)
        })
        .await
        .expect("upgrades");
        let started = json!({"message_type": "session_started", "session_id": "s1", "config": {}});
        socket
            .send(Message::text(started.to_string()))
            .await
            .expect("sends");
        let mut script = script.into_iter().peekable();
        let mut got = 0;

        loop {
            while let Some(line) = script.next_if(|line| line.after <= got) {
                if socket.send(line.message).await.is_err() {
                    return;
                }
            }

            match socket.next().await {
                Some(Ok(Message::Text(text))) => {
                    let chunk = serde_json::from_str(&text).expect("chunks are JSON");
                    record
                        .lock()
                        .expect("not poisoned in tests")
                        .chunks
                        .push(chunk);
                    got += 1;
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            }
        }
    });
    (base, seen)
}

fn stt(base: Url) -> ElevenLabsStt {
    ElevenLabsStt::at(base, SecretString::from(KEY), "scribe_v3_live".into())
}

/// Everything heard until it ends.
async fn all(mut heard: Receiver<Result<Heard, SttError>>) -> Vec<Result<Heard, SttError>> {
    let mut all = Vec::new();

    while let Some(one) = heard.recv().await {
        let end = matches!(one, Ok(Heard::Done(_)) | Err(_));
        all.push(one);

        if end {
            break;
        }
    }

    all
}

fn words(all: &[Result<Heard, SttError>]) -> Vec<Heard> {
    all.iter()
        .map(|one| one.as_ref().expect("no failure").clone())
        .collect()
}

#[tokio::test]
async fn partials_show_and_commits_settle_the_words() {
    let (base, seen) = fake(vec![
        say(
            1,
            json!({"message_type": "partial_transcript", "text": "hel"}),
        ),
        say(
            1,
            json!({"message_type": "partial_transcript", "text": "hello"}),
        ),
        say(
            1,
            json!({"message_type": "committed_transcript", "text": "Hello there."}),
        ),
        say(
            2,
            json!({"message_type": "partial_transcript", "text": "how"}),
        ),
        say(
            3,
            json!({"message_type": "committed_transcript", "text": "How are you?"}),
        ),
    ])
    .await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(vec![1; 640]).await.expect("takes audio");
    session.audio.send(vec![2; 640]).await.expect("takes audio");
    drop(session.audio);
    let heard = words(&all(session.heard).await);
    assert_eq!(
        heard,
        vec![
            Heard::Partial("hel".into()),
            Heard::Partial("hello".into()),
            Heard::Delta("Hello there.".into()),
            Heard::Partial(" how".into()),
            Heard::Delta(" How are you?".into()),
            Heard::Done("Hello there. How are you?".into()),
        ]
    );
    let seen = seen.lock().expect("not poisoned in tests");
    assert_eq!(seen.key.as_deref(), Some(KEY));
    assert_eq!(
        seen.query.as_deref(),
        Some(
            "model_id=scribe_v3_live&audio_format=pcm_16000&commit_strategy=vad\
             &vad_silence_threshold_secs=1.0"
        )
    );
    assert_eq!(seen.chunks.len(), 3);
    assert_eq!(seen.chunks[0]["message_type"], "input_audio_chunk");
    assert_eq!(seen.chunks[0]["audio_base_64"], STANDARD.encode([1u8; 640]));
    assert_eq!(seen.chunks[0]["commit"], false);
    assert_eq!(seen.chunks[0]["sample_rate"], 16_000);
    // The end of the audio commits what is left.
    assert_eq!(seen.chunks[2]["commit"], true);
    assert_eq!(seen.chunks[2]["audio_base_64"], "");
}

#[tokio::test]
async fn an_error_from_elevenlabs_fails_the_session() {
    let (base, _) = fake(vec![
        say(
            1,
            json!({"message_type": "partial_transcript", "text": "hi"}),
        ),
        say(
            1,
            json!({"message_type": "quota_exceeded", "error": "out of credits"}),
        ),
    ])
    .await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(vec![1; 640]).await.expect("takes audio");
    let heard = all(session.heard).await;
    assert!(matches!(
        heard.as_slice(),
        [Ok(Heard::Partial(_)), Err(SttError::Provider)]
    ));
}

#[tokio::test]
async fn a_commit_just_before_the_end_waits_for_the_rest() {
    let (base, _) = fake(vec![
        // Arrives after the end's commit went up, for words said before it.
        say(
            2,
            json!({"message_type": "committed_transcript", "text": "First."}),
        ),
        say(
            2,
            json!({"message_type": "partial_transcript", "text": "second"}),
        ),
        say(
            2,
            json!({"message_type": "committed_transcript", "text": "Second."}),
        ),
    ])
    .await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(vec![1; 640]).await.expect("takes audio");
    drop(session.audio);
    let heard = words(&all(session.heard).await);
    assert_eq!(heard.last(), Some(&Heard::Done("First. Second.".into())));
}

#[tokio::test]
async fn a_close_after_the_audio_ended_keeps_the_last_partial() {
    let (base, _) = fake(vec![
        say(
            1,
            json!({"message_type": "partial_transcript", "text": "almost there"}),
        ),
        say(2, json!({"message_type": "warning", "warning": "slow"})),
        Line {
            after: 2,
            message: Message::Close(None),
        },
    ])
    .await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(vec![1; 640]).await.expect("takes audio");
    drop(session.audio);
    assert_eq!(
        words(&all(session.heard).await),
        vec![
            Heard::Partial("almost there".into()),
            Heard::Delta("almost there".into()),
            Heard::Done("almost there".into()),
        ]
    );
}

#[tokio::test]
async fn a_language_elevenlabs_refuses_opens_again_without_it() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let base = Url::parse(&format!(
        "ws://{}",
        listener.local_addr().expect("has an address")
    ))
    .expect("a valid URL");
    let queries = Arc::new(Mutex::new(Vec::new()));
    let record = queries.clone();
    tokio::spawn(async move {
        for attempt in 0..2 {
            let (stream, _) = listener.accept().await.expect("accepts");
            let upgrade = record.clone();
            #[allow(clippy::result_large_err)]
            let mut socket = accept_hdr_async(stream, move |req: &Upgrade, res: Response| {
                let query = req.uri().query().unwrap_or_default().to_owned();
                upgrade.lock().expect("not poisoned in tests").push(query);
                Ok(res)
            })
            .await
            .expect("upgrades");
            let reply = if attempt == 0 {
                json!({"message_type": "invalid_request", "error": "unknown language"})
            } else {
                json!({"message_type": "session_started", "session_id": "s1", "config": {}})
            };
            let _ = socket.send(Message::text(reply.to_string())).await;

            if attempt == 1 {
                while let Some(Ok(_)) = socket.next().await {}
            }
        }
    });
    let speaks = Languages::named_in("Speaks Persian");
    let session = stt(base).open_for(None, speaks).await.expect("opens");
    drop(session);
    let queries = queries.lock().expect("not poisoned in tests").clone();
    assert_eq!(queries.len(), 2);
    assert!(queries[0].contains("language_code=pes"));
    assert!(!queries[1].contains("language_code"));
}

#[test]
fn openrouter_takes_its_own_address_model_name_and_bearer_key() {
    let relayed = ElevenLabsStt::through_openrouter(
        SecretString::from(KEY),
        "scribe_v3_live".into(),
        SILENCE_SECS,
    );
    let request = relayed
        .request(SILENCE_SECS, &Languages::default())
        .expect("a request");

    assert_eq!(request.uri().host(), Some("openrouter.ai"));
    assert_eq!(request.uri().path(), "/api/alpha/realtime");
    let query = request.uri().query().unwrap_or_default();
    assert!(
        query.starts_with("model=elevenlabs%2Fscribe-v3-live&"),
        "{query}"
    );
    assert_eq!(request.headers()["authorization"], format!("Bearer {KEY}"));
    assert!(!request.headers().contains_key(API_KEY_HEADER));
}
