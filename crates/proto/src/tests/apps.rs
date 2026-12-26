use super::*;
use crate::http;
use serde_json::json;

#[test]
fn rayfish_http_is_a_transport_of_its_own() {
    let transport = McpTransport::RayfishHttp {
        url: "http://nas.home.ray:8000/mcp".to_owned(),
        auth: McpAuth::None,
    };

    let value = serde_json::to_value(&transport).unwrap();
    assert_eq!(value["kind"], "rayfish_http");

    let bytes = http::encode(&transport).unwrap();
    assert_eq!(http::decode::<McpTransport>(&bytes).unwrap(), transport);
}

#[test]
fn an_old_transport_info_is_not_rayfish() {
    let info: McpTransportInfo =
        serde_json::from_value(json!({"kind": "http", "auth": {"kind": "none"}})).unwrap();

    assert_eq!(
        info,
        McpTransportInfo::Http {
            auth: McpAuthInfo::None,
            proxy: None,
            rayfish: false,
        }
    );
}

#[test]
fn an_unknown_network_state_is_read() {
    let state: RayfishNetworkState = serde_json::from_value(json!("paused")).unwrap();
    assert_eq!(state, RayfishNetworkState::Unknown);
}
