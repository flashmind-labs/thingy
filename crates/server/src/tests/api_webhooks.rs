use super::*;
use axum::http::HeaderValue;

#[test]
fn webhook_url_prefers_custom_domain_then_public_url_then_relative() {
    assert_eq!(
        webhook_url(
            Some("https://server.example.com/"),
            Some("https://hooks.custom.example/"),
            "tok123"
        ),
        "https://hooks.custom.example/webhooks/tok123"
    );
    assert_eq!(
        webhook_url(Some("https://server.example.com/"), None, "tok123"),
        "https://server.example.com/webhooks/tok123"
    );
    assert_eq!(webhook_url(None, None, "tok123"), "/webhooks/tok123");
}

#[test]
fn verify_secret_accepts_hmac_sha256_and_rejects_wrong_signature() {
    let secret = "whsec_test_secret";
    let body = br#"{"event":"deploy","ok":true}"#;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));

    let mut headers = HeaderMap::new();
    headers.insert("x-hub-signature-256", HeaderValue::from_str(&sig).unwrap());
    assert!(verify_secret(secret, &headers, body));

    headers.insert(
        "x-hub-signature-256",
        HeaderValue::from_static("sha256=deadbeef"),
    );
    assert!(!verify_secret(secret, &headers, body));
}

#[test]
fn verify_secret_accepts_bearer_and_header_secret() {
    let secret = "my-secret";
    let body = b"hello";

    let mut bearer = HeaderMap::new();
    bearer.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("Bearer my-secret"),
    );
    assert!(verify_secret(secret, &bearer, body));

    let mut header_secret = HeaderMap::new();
    header_secret.insert("x-webhook-secret", HeaderValue::from_static("my-secret"));
    assert!(verify_secret(secret, &header_secret, body));

    let empty = HeaderMap::new();
    assert!(!verify_secret(secret, &empty, body));
}

#[test]
fn verify_secret_accepts_standard_webhook_signature() {
    let raw_key = b"standard-webhook-key-bytes";
    let secret = format!("whsec_{}", BASE64.encode(raw_key));
    let msg_id = "msg_123";
    let ts = "1700000000";
    let body = br#"{"type":"composio.trigger.message"}"#;

    let mut mac = HmacSha256::new_from_slice(raw_key).unwrap();
    mac.update(format!("{msg_id}.{ts}.").as_bytes());
    mac.update(body);
    let sig = format!("v1,{}", BASE64.encode(mac.finalize().into_bytes()));

    let mut headers = HeaderMap::new();
    headers.insert("webhook-id", HeaderValue::from_static(msg_id));
    headers.insert("webhook-timestamp", HeaderValue::from_static(ts));
    headers.insert("webhook-signature", HeaderValue::from_str(&sig).unwrap());
    assert!(verify_secret(&secret, &headers, body));

    headers.insert("webhook-signature", HeaderValue::from_static("v1,AAAA"));
    assert!(!verify_secret(&secret, &headers, body));
}
