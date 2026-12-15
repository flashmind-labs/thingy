use super::{openai::*, *};
use crate::protocol::LiveEngine;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use std::sync::Mutex;
use tokio::net::TcpListener;
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request as Upgrade, Response},
    },
};
use url::Url;

fn setup() -> Setup {
    Setup {
        instructions: "Be quick.".into(),
        tools: vec![ToolSpec {
            name: "act",
            description: "Runs command lines.",
            parameters: json!({ "type": "object", "properties": {} }),
        }],
        pause: Duration::from_millis(600),
    }
}

#[test]
fn audio_goes_up_at_24k() {
    let pcm: Vec<u8> = [0i16, 300, 600, 900]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let out: Vec<i16> = to_24k(&pcm)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s))
        .collect();

    assert_eq!(out, vec![0, 200, 400, 600, 800, 900]);
    assert!(to_24k(&[]).is_empty());
}

#[test]
fn the_session_is_text_only_with_server_turns() {
    let update = session_update(&setup());
    let session = &update["session"];

    assert_eq!(update["type"], "session.update");
    assert_eq!(session["output_modalities"], json!(["text"]));
    assert_eq!(session["audio"]["input"]["format"]["rate"], 24000);
    assert_eq!(
        session["audio"]["input"]["turn_detection"]["silence_duration_ms"],
        600
    );
    assert_eq!(
        session["audio"]["input"]["turn_detection"]["interrupt_response"],
        true
    );
    assert_eq!(session["tools"][0]["name"], "act");
    assert_eq!(session["tools"][0]["type"], "function");
}

#[test]
fn reads_what_openai_says() {
    let decode = |value: serde_json::Value| decode(&value.to_string());

    assert_eq!(
        decode(json!({"type": "response.output_text.delta", "delta": "Open"})),
        Incoming::Event(BrainEvent::Text("Open".into()))
    );
    assert_eq!(
        decode(
            json!({"type": "conversation.item.input_audio_transcription.completed", "transcript": "open safari"})
        ),
        Incoming::Event(BrainEvent::Heard("open safari".into()))
    );
    assert_eq!(
        decode(
            json!({"type": "response.function_call_arguments.done", "call_id": "c1", "name": "act", "arguments": "{}"})
        ),
        Incoming::Event(BrainEvent::Call {
            id: "c1".into(),
            name: "act".into(),
            arguments: "{}".into()
        })
    );
    assert_eq!(
        decode(json!({"type": "input_audio_buffer.speech_started"})),
        Incoming::Event(BrainEvent::SpeechStarted)
    );
    assert_eq!(
        decode(json!({"type": "response.created"})),
        Incoming::ReplyStarted
    );
    assert_eq!(
        decode(json!({"type": "response.done"})),
        Incoming::ReplyDone
    );
    assert_eq!(
        decode(json!({"type": "error", "error": {"code": "x", "message": "secret echo"}})),
        Incoming::Other
    );
    assert_eq!(
        decode(json!({"type": "rate_limits.updated"})),
        Incoming::Other
    );
}

#[test]
fn lists_every_engine_and_what_it_needs() {
    let infos = Brains::default().infos(true);

    assert_eq!(infos.len(), 2);
    assert_eq!(infos[0].engine, LiveEngine::ElevenLabs);
    assert!(infos[0].configured && infos[0].hint.is_empty());
    assert_eq!(infos[1].engine, LiveEngine::OpenaiRealtime);
    assert!(!infos[1].configured);
    assert!(infos[1].hint.contains("OpenAI key"));

    let config = LiveConfig {
        openai_key: Some(SecretString::from("sk-test")),
        ..LiveConfig::default()
    };
    let brains = Brains::from_config(&config);
    assert!(brains.infos(false)[1].configured);
    assert!(brains.get(LiveEngine::OpenaiRealtime).is_some());
    assert!(brains.get(LiveEngine::ElevenLabs).is_none());
}

/// What the fake OpenAI saw.
#[derive(Default)]
struct Seen {
    auth: Option<String>,
    query: Option<String>,
    sent: Vec<serde_json::Value>,
}

#[tokio::test]
async fn a_session_streams_audio_up_and_runs_calls() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let base = Url::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let record = seen.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accepts");
        let upgrade = record.clone();
        #[allow(clippy::result_large_err)]
        let mut socket = accept_hdr_async(stream, move |req: &Upgrade, res: Response| {
            let mut seen = upgrade.lock().unwrap();
            seen.auth = req
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            seen.query = req.uri().query().map(str::to_owned);
            Ok(res)
        })
        .await
        .expect("upgrades");
        let mut got = 0;

        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let message: serde_json::Value = serde_json::from_str(&text).unwrap();
            let kind = message["type"].as_str().unwrap_or_default().to_owned();
            record.lock().unwrap().sent.push(message);
            got += 1;

            let replies = match (got, kind.as_str()) {
                // After the settings and the first audio, a reply with a call.
                (2, "input_audio_buffer.append") => vec![
                    json!({"type": "conversation.item.input_audio_transcription.completed", "transcript": "new tab"}),
                    json!({"type": "response.created"}),
                    json!({"type": "response.output_text.delta", "delta": "On it"}),
                    json!({"type": "response.function_call_arguments.done", "call_id": "c1", "name": "act", "arguments": "{\"lines\":\"press cmd+t\"}"}),
                ],
                // The result came while the reply runs; it ends, and the next starts.
                (_, "conversation.item.create") => vec![json!({"type": "response.done"})],
                (_, "response.create") => vec![
                    json!({"type": "response.created"}),
                    json!({"type": "response.output_text.delta", "delta": " Done."}),
                    json!({"type": "response.done"}),
                ],
                _ => Vec::new(),
            };

            for reply in replies {
                socket.send(Message::text(reply.to_string())).await.unwrap();
            }
        }
    });

    let brain = OpenAiRealtime::at(base, SecretString::from("sk-test"), "gpt-realtime".into());
    let BrainSession {
        audio,
        results,
        mut events,
    } = brain.open(setup()).await.expect("opens");
    audio.send(vec![0u8; 640]).await.unwrap();

    let mut heard = Vec::new();

    while let Some(event) = events.recv().await {
        if let BrainEvent::Call { id, .. } = &event {
            results
                .send(CallResult {
                    id: id.clone(),
                    output: "pressed cmd+t".into(),
                })
                .await
                .unwrap();
        }

        let last = event == BrainEvent::Text(" Done.".into());
        heard.push(event);

        if last {
            break;
        }
    }

    assert_eq!(heard[0], BrainEvent::Heard("new tab".into()));
    assert_eq!(heard[1], BrainEvent::Text("On it".into()));
    assert!(matches!(&heard[2], BrainEvent::Call { name, arguments, .. }
        if name == "act" && arguments.contains("cmd+t")));

    drop(audio);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.auth.as_deref(), Some("Bearer sk-test"));
    assert_eq!(seen.query.as_deref(), Some("model=gpt-realtime"));
    assert_eq!(seen.sent[0]["type"], "session.update");
    assert_eq!(seen.sent[1]["type"], "input_audio_buffer.append");
    // 640 bytes at 16 kHz are 960 at 24 kHz.
    let audio_len = STANDARD
        .decode(seen.sent[1]["audio"].as_str().unwrap())
        .unwrap()
        .len();
    assert_eq!(audio_len, 960);
    let output = seen
        .sent
        .iter()
        .find(|m| m["type"] == "conversation.item.create")
        .expect("the result went back");
    assert_eq!(output["item"]["call_id"], "c1");
    assert_eq!(output["item"]["output"], "pressed cmd+t");
    // The next reply was asked for only after the running one ended.
    let kinds: Vec<&str> = seen
        .sent
        .iter()
        .filter_map(|m| m["type"].as_str())
        .collect();
    let created = kinds
        .iter()
        .position(|k| *k == "conversation.item.create")
        .unwrap();
    assert_eq!(kinds.get(created + 1), Some(&"response.create"));
}
