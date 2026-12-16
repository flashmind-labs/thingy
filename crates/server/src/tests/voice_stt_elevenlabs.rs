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
async fn audio_that_never_came_is_done_with_no_text() {
    let (base, seen) = fake(Vec::new()).await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(Vec::new()).await.expect("takes audio");
    drop(session.audio);
    assert_eq!(
        words(&all(session.heard).await),
        vec![Heard::Done(String::new())]
    );
    assert!(
        seen.lock()
            .expect("not poisoned in tests")
            .chunks
            .is_empty()
    );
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
async fn nothing_left_to_settle_at_the_end_is_not_a_failure() {
    let (base, _) = fake(vec![say(
        2,
        json!({"message_type": "insufficient_audio_activity", "error": "nothing to commit"}),
    )])
    .await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(vec![0; 640]).await.expect("takes audio");
    drop(session.audio);
    assert_eq!(
        words(&all(session.heard).await),
        vec![Heard::Done(String::new())]
    );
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
async fn a_close_while_audio_still_comes_fails_the_session() {
    let (base, _) = fake(vec![Line {
        after: 1,
        message: Message::Close(None),
    }])
    .await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(vec![1; 640]).await.expect("takes audio");
    let heard = all(session.heard).await;
    assert!(matches!(heard.as_slice(), [Err(SttError::Provider)]));
    drop(session.audio);
}

#[tokio::test]
async fn a_refused_key_fails_to_open() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let base = Url::parse(&format!(
        "ws://{}",
        listener.local_addr().expect("has an address")
    ))
    .expect("a valid URL");
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accepts");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("upgrades");
        let refused = json!({"message_type": "auth_error", "error": "invalid key"});
        let _ = socket.send(Message::text(refused.to_string())).await;
        let _ = socket.next().await;
    });
    assert!(matches!(stt(base).open().await, Err(SttError::Provider)));
}

#[test]
fn the_users_languages_go_in_the_query() {
    let base = Url::parse("wss://example.test").expect("a valid URL");
    let speaks = Languages::named_in("Speaks Spanish and English");
    let v3 = realtime_url(&base, "scribe_v3_live", SILENCE_SECS, &speaks);
    let query = v3.query().expect("has a query");
    assert!(
        query.ends_with("&language_code=spa&secondary_languages=eng"),
        "{query}"
    );
    // Only Scribe v3 takes more languages than one.
    let v2 = realtime_url(&base, "scribe_v2_realtime", SILENCE_SECS, &speaks);
    let query = v2.query().expect("has a query");
    assert!(query.ends_with("&language_code=spa"), "{query}");
    let unknown = realtime_url(&base, "scribe_v3_live", SILENCE_SECS, &Languages::default());
    assert!(!unknown.as_str().contains("language"));
}

#[test]
fn one_picked_language_is_the_only_one_asked_for() {
    let base = Url::parse("wss://example.test").expect("a valid URL");
    let english = Languages::try_from(["eng"].as_slice()).expect("offered");
    let url = realtime_url(&base, "scribe_v3_live", SILENCE_SECS, &english);
    let query = url.query().expect("has a query");
    assert!(query.ends_with("&language_code=eng"), "{query}");
    assert!(!query.contains("secondary_languages"), "{query}");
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
fn words_follow_with_a_space() {
    let mut heard = Transcript::default();
    assert_eq!(heard.partial("  "), None);
    assert_eq!(heard.commit(" One "), Some(Heard::Delta("One".into())));
    assert_eq!(heard.partial("two"), Some(Heard::Partial(" two".into())));
    // The same words again say nothing new.
    assert_eq!(heard.partial("two"), None);
    // Nothing settled drops the words that may still change.
    assert_eq!(heard.commit(""), Some(Heard::Partial(String::new())));
    assert_eq!(heard.commit(""), None);
    assert_eq!(heard.settled, "One");
}

#[tokio::test]
async fn a_message_of_a_kind_not_known_is_skipped() {
    let (base, _) = fake(vec![
        say(
            1,
            json!({"message_type": "partial_transcript", "text": "hi"}),
        ),
        say(1, json!({"message_type": "turn_ended"})),
        say(
            2,
            json!({"message_type": "committed_transcript", "text": "Hi."}),
        ),
    ])
    .await;
    let session = stt(base).open().await.expect("opens");
    session.audio.send(vec![1; 640]).await.expect("takes audio");
    drop(session.audio);
    let heard = words(&all(session.heard).await);
    assert_eq!(heard.last(), Some(&Heard::Done("Hi.".into())));
}

#[test]
fn what_elevenlabs_sent_is_counted() {
    let mut heard = Transcript::default();
    heard.partial("one");
    heard.partial("one two");
    heard.commit("One two.");
    assert_eq!((heard.partials, heard.commits), (2, 1));
}

#[test]
fn settles_words_before_the_app_sends() {
    let base = Url::parse("wss://example.com").unwrap();
    let url = |pause_ms: u64| {
        realtime_url(
            &base,
            "scribe_v3_live",
            silence_for(Duration::from_millis(pause_ms)),
            &Languages::default(),
        )
        .query()
        .unwrap_or_default()
        .to_owned()
    };

    assert!(url(1000).ends_with("vad_silence_threshold_secs=0.7"));
    assert!(url(1500).ends_with("vad_silence_threshold_secs=1.2"));
    // Never below what ElevenLabs takes.
    assert!(url(400).ends_with("vad_silence_threshold_secs=0.3"));
}
