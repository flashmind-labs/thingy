use crate::{account::user::User, store::Store};
use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
use tokio_util::task::AbortOnDropHandle;

/// What Cloudflare was asked, and what it says instead of the usual.
#[derive(Default)]
struct Script {
    asked: Vec<(String, Value)>,
    answers: HashMap<String, (u16, Value)>,
    /// Once the first call is made, the second one answers this.
    then: Option<(String, String, (u16, Value))>,
    /// Whether it lists its tools to anyone, and asks for the sign-in when one is called.
    lists_to_anyone: bool,
}

/// A Cloudflare with one domain, `example.com`, behind an MCP server with a sign-in.
pub(crate) struct Fake {
    /// Where it is, which is also the issuer of its sign-ins.
    pub(crate) url: String,
    _script: Arc<Mutex<Script>>,
    _serving: AbortOnDropHandle<()>,
}

#[derive(Clone)]
struct Server {
    url: String,
    script: Arc<Mutex<Script>>,
}

async fn answer(State(Server { url, script }): State<Server>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();

    match parts.uri.path() {
        "/.well-known/oauth-authorization-server" => {
            return Json(json!({
                "issuer": url,
                "authorization_endpoint": format!("{url}/authorize"),
                "token_endpoint": format!("{url}/token"),
                "registration_endpoint": format!("{url}/register"),
                "response_types_supported": ["code"],
                "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": true,
            }))
            .into_response();
        }
        "/.well-known/oauth-protected-resource/mcp" if script.lock().unwrap().lists_to_anyone => {
            return Json(json!({"resource": format!("{url}/mcp"), "authorization_servers": [url]}))
                .into_response();
        }
        "/register" => {
            let asked: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            let redirect = asked["redirect_uris"][0].as_str().unwrap_or_default();

            if script.lock().unwrap().lists_to_anyone && !redirect.starts_with("http://127.0.0.1:")
            {
                let refused = json!({"error": "invalid_redirect_uri"});
                return (StatusCode::BAD_REQUEST, Json(refused)).into_response();
            }

            let made = json!({"client_id": "made", "redirect_uris": asked["redirect_uris"]});
            return (StatusCode::CREATED, Json(made)).into_response();
        }
        "/token" => {
            return Json(json!({"access_token": "access", "token_type": "Bearer",
                "expires_in": 3600, "refresh_token": "refresh"}))
            .into_response();
        }
        "/mcp" => {}
        _ => return StatusCode::NOT_FOUND.into_response(),
    }

    let signed_in = parts
        .headers
        .get("authorization")
        .is_some_and(|token| token == "Bearer access");

    let rpc: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let open = script.lock().unwrap().lists_to_anyone && rpc["method"] != "tools/call";

    if !(signed_in || open) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let result = match rpc["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": rpc["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "cloudflare", "version": "1"},
        }),
        Some("tools/list") => json!({"tools": [
            {"name": "execute", "inputSchema": {"type": "object"}},
        ]}),
        Some("tools/call") => {
            assert_eq!(rpc["params"]["name"], "execute");
            let code = rpc["params"]["arguments"]["code"].as_str().unwrap();
            let q = code.strip_prefix("async () => { const q = ").unwrap();
            let q: Value = serde_json::from_str(q.split(";\n").next().unwrap()).unwrap();
            let (status, body) = cloudflare(&script, &q);
            let text = json!({"status": status, "body": body}).to_string();
            json!({"content": [{"type": "text", "text": text}]})
        }
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({"jsonrpc": "2.0", "id": rpc["id"], "result": result})).into_response()
}

/// What the Cloudflare API behind the tool says to `q`.
fn cloudflare(script: &Mutex<Script>, q: &Value) -> (u16, Value) {
    let path = q["path"].as_str().unwrap().split('?').next().unwrap();
    let call = format!("{} {path}", q["method"].as_str().unwrap());
    let body = q["body"].clone();
    let mut script = script.lock().unwrap();
    script.asked.push((call.clone(), body));
    let said = script.answers.get(&call).cloned();

    if let Some((_, next, answer)) = script.then.take_if(|(first, ..)| *first == call) {
        script.answers.insert(next, answer);
    }

    if let Some(said) = said {
        return said;
    }

    let result = match call.as_str() {
        "GET /zones" => json!([{"id": "z1", "name": "example.com", "account": {"id": "acc"}}]),
        "GET /zones/z1/dns_records" => json!([]),
        "GET /zones/z1/dns_records/r1" => record("r1", "CNAME", "t1.cfargotunnel.com"),
        "POST /zones/z1/dns_records/batch" => json!({"posts": [{"id": "r1"}]}),
        "GET /accounts/acc/cfd_tunnel/t1/token" => json!("run-token"),
        _ => json!({"id": "t1"}),
    };
    (
        200,
        json!({"success": true, "errors": [], "result": result}),
    )
}

fn record(id: &str, kind: &str, content: &str) -> Value {
    json!({"id": id, "name": "thingy.example.com", "type": kind, "content": content,
        "ttl": 1, "proxied": true, "comment": null})
}

impl Fake {
    pub(crate) async fn start() -> Self {
        let _ = thingy_proto::https::crypto_provider().install_default();
        let script = Arc::new(Mutex::new(Script::default()));
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Server {
            url: url.clone(),
            script: script.clone(),
        };
        let app = Router::new().fallback(answer).with_state(server);
        let serving = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            url,
            _script: script,
            _serving: AbortOnDropHandle::new(serving),
        }
    }

    /// `id`, whose Cloudflare this is.
    pub(crate) fn user(&self, store: Store, id: &str) -> Arc<User> {
        let user = User::for_test(store, id);
        user.mcp.point_at(format!("{}/mcp", self.url));
        user
    }
}
