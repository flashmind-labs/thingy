use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

fn args() -> Value {
    json!({
        "state": "Customer was charged twice and wants a refund.",
        "questions": {
            "needs_reply": {"type": "noul", "instructions": "Does this need a reply?"},
            "team": {
                "type": "choice",
                "instructions": "Which team should handle this?",
                "criteria": {"billing": "Charges and refunds", "technical": "Product defects"}
            }
        }
    })
}

async fn read_request(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();

    loop {
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).await.unwrap();
        assert!(n > 0);
        data.extend_from_slice(&buf[..n]);

        if data.ends_with(b"}") {
            break;
        }
    }

    String::from_utf8(data).unwrap()
}

/// Answers every connection with the same response, so client retries see it too; gives
/// the address and the requests that came.
async fn listen(status: &'static str, body: &'static str) -> (String, UnboundedReceiver<String>) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let request = read_request(&mut stream).await;
            stream.write_all(response.as_bytes()).await.unwrap();
            let _ = tx.send(request);
        }
    });
    (base, rx)
}

/// Decisions on an OpenRouter that always answers the same.
async fn mock(
    status: &'static str,
    body: &'static str,
) -> (DecisionTool, UnboundedReceiver<String>) {
    let (base, rx) = listen(status, body).await;
    let tool = DecisionTool::new("private-test-key".into())
        .unwrap()
        .with_system_one_url(format!("{base}/api/v1/systemone"))
        .with_decisions_url(format!("{base}/api/alpha/decisions"));
    (tool, rx)
}

#[tokio::test]
async fn returns_answers_from_default_decision_model_and_updates_when_picked() {
    let body = r#"{"id":"r1","model":"google/gemini-decision-2","answers":{"needs_reply":{"p":0.93},"team":{"choice":"billing"}},"usage":{"input_tokens":12}}"#;
    let (tool, mut requests) = mock("200 OK", body).await;
    assert_eq!(tool.model().to_string(), DEFAULT_DECISION_MODEL);

    let output = tool.decide(&args()).await.unwrap();
    let request = requests.recv().await.unwrap();
    assert!(request.contains("POST /api/alpha/decisions"));
    assert!(request.contains("Bearer private-test-key"));
    assert!(request.contains("\"model\":\"google/gemini-decision-2\""));
    assert!(request.contains("\"type\":\"choice\""));
    assert_eq!(output["answers"]["team"]["choice"], "billing");
    assert_eq!(output["answers"]["needs_reply"]["p"], 0.93);
    assert!(output.get("usage").is_none());
    let md = format_answers(&output);
    assert!(md.contains("- needs_reply: p=0.93"), "{md}");
    assert!(md.contains("- team: billing"), "{md}");

    let subq: DecisionModel = "subquadratic/subq-snap-1.3".parse().unwrap();
    tool.set_picked(Some(subq.clone()));
    assert_eq!(tool.model(), subq);
    let _ = tool.decide(&args()).await.unwrap();
    let second = requests.recv().await.unwrap();
    assert!(second.contains("\"model\":\"subquadratic/subq-snap-1.3\""));

    tool.set_picked(None);
    assert_eq!(tool.model().to_string(), DEFAULT_DECISION_MODEL);

    let elapsed = tool.probe(&subq).await.unwrap();
    assert!(elapsed < Duration::from_secs(5));
    let probed = requests.recv().await.unwrap();
    assert!(probed.contains("\"model\":\"subquadratic/subq-snap-1.3\""));
}

#[tokio::test]
async fn redacts_upstream_errors() {
    let (tool, mut requests) = mock("429 Too Many Requests", "private-test-key").await;
    let error = tool.decide(&args()).await.unwrap_err();
    requests.recv().await.unwrap();
    assert!(error.contains("rate limited"));
    assert!(!error.contains("private-test-key"));
}

#[test]
fn decision_model_ids_name_who_serves_them() {
    let parse = |id: &str| id.parse::<DecisionModel>();

    for id in [
        "google/gemini-decision-2",
        "~vendor/model",
        "jev-latest",
        "google:gemini-decision-2",
    ] {
        assert_eq!(parse(id).unwrap().to_string(), id);
    }

    assert_eq!(
        parse(" google:gemini-decision-2 ").unwrap(),
        DecisionModel::Google("gemini-decision-2".into())
    );
    assert_eq!(
        parse("openrouter:google/gemini-decision-2").unwrap(),
        DecisionModel::OpenRouter("google/gemini-decision-2".into())
    );

    for id in [
        "",
        "gemini-decision-2",
        "google:",
        "google:a/b",
        "a b/c",
        "/m",
        "jev-",
    ] {
        assert!(parse(id).is_err(), "{id:?}");
    }
}

#[test]
fn the_default_decision_model_follows_the_connected_keys() {
    let connect = |openrouter: bool, google: bool, configured: Option<&str>| {
        let keys = DecisionKeys {
            openrouter: openrouter.then(|| "or-key".into()),
            google: google.then(|| "google-key".into()),
        };
        DecisionTool::connect(&keys, configured)
            .unwrap()
            .map(|tool| tool.model().to_string())
    };

    assert_eq!(connect(false, false, None), None);
    assert_eq!(connect(true, true, None).unwrap(), DEFAULT_DECISION_MODEL);
    assert_eq!(
        connect(false, true, None).unwrap(),
        "google:gemini-decision-2"
    );
    assert_eq!(
        connect(true, true, Some("google:gemini-decision-2")).unwrap(),
        "google:gemini-decision-2"
    );
    // One nothing connected serves, or that is no id, does not stop the server.
    assert_eq!(
        connect(false, true, Some("typesafe/jev-1.16")).unwrap(),
        "google:gemini-decision-2"
    );
    assert_eq!(
        connect(true, false, Some("nonsense")).unwrap(),
        DEFAULT_DECISION_MODEL
    );
}

#[tokio::test]
async fn a_google_pick_asks_google_with_its_own_key_and_never_openrouter() {
    let body = r#"{"answers":{"needs_reply":{"type":"noul","noul":0.93,"confidence":0.93},"team":{"type":"choice","choice":"billing","probabilities":{"billing":0.9,"technical":0.1},"confidence":0.9}},"usage":{"total_input_tokens":12,"total_output_tokens":0,"total_tokens":12}}"#;
    let (openrouter, mut requests) = mock("200 OK", body).await;
    let openrouter = openrouter.openrouter.unwrap();
    let keys = DecisionKeys {
        openrouter: None,
        google: Some("private-google-key".into()),
    };
    let (base, mut seen) = listen("200 OK", body).await;
    let tool = DecisionTool {
        openrouter: Some(openrouter),
        ..DecisionTool::connect(&keys, None).unwrap().unwrap()
    }
    .with_google_url(format!("{base}/v1beta/decisions"));

    let output = tool.decide(&args()).await.unwrap();
    let request = seen.recv().await.unwrap();

    assert!(request.starts_with("POST /v1beta/decisions"), "{request}");
    assert!(request.contains("x-goog-api-key: private-google-key"));
    assert!(request.contains("\"model\":\"gemini-decision-2\""));
    assert_eq!(output["answers"]["team"]["choice"], "billing");
    assert!(requests.try_recv().is_err());
}
