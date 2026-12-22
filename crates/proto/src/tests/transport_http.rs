use super::*;
use iroh::SecretKey;

#[test]
fn a_request_path_is_its_name() {
    assert_eq!(path(Op::ListSessions), "/v1/ListSessions");
}

#[test]
fn a_session_message_names_server_key_and_time() {
    let server = SecretKey::from_bytes(&[1; 32]).public();
    let key = SecretKey::from_bytes(&[2; 32]).public();
    let one = session_message(&server, &key, 7);
    assert_ne!(one, session_message(&key, &server, 7));
    assert_ne!(one, session_message(&server, &key, 8));
}
