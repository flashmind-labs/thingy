use super::{api::Record, *};
use crate::{
    account::user::User,
    store::{Store, TestDb},
};
use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ops::Deref,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
use tokio_util::task::AbortOnDropHandle;

const TUNNEL: &str = "/accounts/acc/cfd_tunnel";
const DNS: &str = "/zones/z1/dns_records";

/// What Cloudflare was asked, and what it says instead of the usual.
#[derive(Default)]
struct Script {
    asked: Vec<(String, Value)>,
    answers: HashMap<String, (u16, Value)>,
    /// Once the first call is made, the second one answers this.
    then: Option<(String, String, (u16, Value))>,
    /// Whether Cloudflare ended the sign-in.
    ended: bool,
    /// Whether it lists its tools to anyone, and asks for the sign-in when one is called.
    lists_to_anyone: bool,
}

/// A Cloudflare with one domain, `example.com`, behind an MCP server with a sign-in.
pub(crate) struct Fake {
    /// Where it is, which is also the issuer of its sign-ins.
    pub(crate) url: String,
    script: Arc<Mutex<Script>>,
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
            let form = String::from_utf8_lossy(&bytes);

            if form.contains("grant_type=refresh_token") && script.lock().unwrap().ended {
                let gone = json!({"error": "invalid_grant"});
                return (StatusCode::BAD_REQUEST, Json(gone)).into_response();
            }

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

    if !(signed_in || open) || script.lock().unwrap().ended {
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
            script,
            _serving: AbortOnDropHandle::new(serving),
        }
    }

    /// `id`, whose Cloudflare this is.
    pub(crate) fn user(&self, store: Store, id: &str) -> Arc<User> {
        let user = User::for_test(store, id);
        user.mcp.point_at(format!("{}/mcp", self.url));
        user
    }

    /// Ends the sign-in, as Cloudflare does after 30 days.
    pub(crate) fn end_sign_in(&self) {
        self.script.lock().unwrap().ended = true;
    }

    /// Lists its tools to anyone from now on, and signs in only an app on the user's computer.
    pub(crate) fn list_to_anyone(&self) {
        self.script.lock().unwrap().lists_to_anyone = true;
    }

    pub(crate) fn says(&self, call: &str, status: u16, value: Value) {
        let mut script = self.script.lock().unwrap();
        script.answers.insert(call.to_owned(), (status, value));
    }

    fn says_then(&self, first: &str, now: (u16, Value), next: &str, then: (u16, Value)) {
        self.says(first, now.0, now.1);
        self.script.lock().unwrap().then = Some((first.to_owned(), next.to_owned(), then));
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        let script = self.script.lock().unwrap();
        script.asked.iter().map(|(call, _)| call.clone()).collect()
    }

    pub(crate) fn body(&self, call: &str) -> Value {
        let script = self.script.lock().unwrap();
        let asked = script.asked.iter().rev().find(|(asked, _)| asked == call);
        asked.unwrap().1.clone()
    }
}

/// The fake with its owner signed in.
struct Owned {
    fake: Fake,
    owner: Arc<User>,
    _db: TestDb,
}

impl Deref for Owned {
    type Target = Fake;

    fn deref(&self) -> &Fake {
        &self.fake
    }
}

impl Owned {
    async fn start() -> Self {
        let fake = Fake::start().await;
        let db = TestDb::new().await.unwrap();
        let owner = fake.user(db.store().await.unwrap(), "alice");
        let started = owner
            .start_cloudflare_auth("http://127.0.0.1:47131/callback")
            .await
            .unwrap();
        owner
            .finish_cloudflare_auth("code", &started.state, Some(&fake.url))
            .await
            .unwrap();
        Self {
            fake,
            owner,
            _db: db,
        }
    }

    fn api(&self) -> Api<'_> {
        Api::new(&self.owner)
    }

    async fn publish(&self, replace: bool) -> Result<Published, CloudflareError> {
        let zone = self.api().zones().await?.remove(0);
        self.api()
            .publish(&Plan {
                zone: &zone,
                host: "thingy.example.com",
                origin: "http://127.0.0.1:47122",
                replace,
            })
            .await
    }
}

fn refusal(message: &str) -> Value {
    json!({"success": false, "errors": [{"code": 1, "message": message}], "result": null})
}

fn site_of(published: Published) -> (Site, Vec<Record>) {
    match published {
        Published::Done { site, replaced } => (site, replaced),
        Published::InUse(_) => panic!("the name was in use"),
    }
}

#[tokio::test]
async fn publishing_routes_only_the_name_to_the_server() {
    let fake = Owned::start().await;
    let (site, _) = site_of(fake.publish(false).await.unwrap());

    assert_eq!(site.url(), "https://thingy.example.com");
    assert_eq!(site.token().expose_secret(), "run-token");
    assert!(!format!("{site:?}").contains("run-token"));
    assert_eq!(
        fake.body(&format!("PUT {TUNNEL}/t1/configurations"))["config"]["ingress"],
        json!([
            {"hostname": "thingy.example.com", "path": "^/(webhooks/[^/]+|s/?)$", "service": "http://127.0.0.1:47122"},
            {"service": "http_status:404"},
        ])
    );
    let batch = fake.body(&format!("POST {DNS}/batch"));
    assert_eq!(batch["deletes"], json!([]));
    assert_eq!(batch["posts"][0]["content"], "t1.cfargotunnel.com");
    assert_eq!(batch["posts"][0]["proxied"], true);
}

#[tokio::test]
async fn a_used_name_changes_nothing_until_the_owner_replaces_it() {
    let fake = Owned::start().await;
    fake.says(
        &format!("GET {DNS}"),
        200,
        json!({"result": [record("old", "A", "192.0.2.1"), {"id": "t", "type": "TXT"}]}),
    );

    let Published::InUse(records) = fake.publish(false).await.unwrap() else {
        panic!("published over a record");
    };
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].content, "192.0.2.1");
    assert!(fake.calls().iter().all(|call| call.starts_with("GET")));

    let (site, replaced) = site_of(fake.publish(true).await.unwrap());
    let batch = format!("POST {DNS}/batch");
    assert_eq!(fake.body(&batch)["deletes"], json!([{"id": "old"}]));

    fake.api().remove(&site, &replaced).await.unwrap();
    assert_eq!(fake.body(&batch)["deletes"], json!([{"id": "r1"}]));
    assert_eq!(fake.body(&batch)["posts"][0]["content"], "192.0.2.1");
    assert!(fake.body(&batch)["posts"][0].get("id").is_none());
}

#[tokio::test]
async fn a_step_that_fails_takes_the_tunnel_away_again() {
    let steps = [
        format!("PUT {TUNNEL}/t1/configurations"),
        format!("GET {TUNNEL}/t1/token"),
        format!("POST {DNS}/batch"),
    ];

    for step in steps {
        let fake = Owned::start().await;
        fake.says(&step, 400, refusal("no such luck"));
        let error = fake.publish(false).await.err().unwrap();
        assert_eq!(error.to_string(), "Cloudflare refused: no such luck");
        assert_eq!(
            fake.calls().last(),
            Some(&format!("DELETE {TUNNEL}/t1")),
            "after {step}"
        );

        fake.says(&format!("DELETE {TUNNEL}/t1"), 500, refusal("later"));
        let error = fake.publish(false).await.err().unwrap().to_string();
        assert!(
            error.contains("the tunnel Thingy at thingy.example.com"),
            "{error}"
        );
    }
}

#[tokio::test]
async fn removing_leaves_what_is_not_thingys_and_accepts_what_is_gone() {
    let fake = Owned::start().await;
    let (site, _) = site_of(fake.publish(false).await.unwrap());
    let batches = |fake: &Fake| {
        let batch = format!("POST {DNS}/batch");
        fake.calls().iter().filter(|call| **call == batch).count()
    };

    fake.says(
        &format!("GET {DNS}/r1"),
        200,
        json!({"result": record("r1", "CNAME", "elsewhere.example.net")}),
    );
    fake.api().remove(&site, &[]).await.unwrap();
    assert_eq!(batches(&fake), 1, "the record that moved on was deleted");

    fake.says(&format!("GET {DNS}/r1"), 404, refusal("gone"));
    fake.says(&format!("DELETE {TUNNEL}/t1"), 404, refusal("gone"));
    fake.api().remove(&site, &[]).await.unwrap();
    assert_eq!(batches(&fake), 1);
}

#[tokio::test]
async fn a_dns_change_whose_answer_was_lost_still_counts() {
    let fake = Owned::start().await;
    let old = format!("GET {DNS}");
    fake.says(
        &old,
        200,
        json!({"result": [record("old", "A", "192.0.2.1")]}),
    );
    let zone = fake.api().zones().await.unwrap().remove(0);
    let batch = format!("POST {DNS}/batch");
    fake.says_then(
        &batch,
        (502, json!("bad gateway")),
        &old,
        (
            200,
            json!({"result": [record("r9", "CNAME", "t1.cfargotunnel.com")]}),
        ),
    );
    let plan = Plan {
        zone: &zone,
        host: "thingy.example.com",
        origin: "http://127.0.0.1:47122",
        replace: true,
    };
    let (site, _) = site_of(fake.api().publish(&plan).await.unwrap());
    fake.says(
        &format!("GET {DNS}/r9"),
        200,
        json!({"result": record("r9", "CNAME", "t1.cfargotunnel.com")}),
    );
    fake.says(&batch, 200, json!({"result": {}}));
    fake.api().remove(&site, &[]).await.unwrap();
    assert_eq!(fake.body(&batch)["deletes"], json!([{"id": "r9"}]));
}

#[tokio::test]
async fn when_nobody_can_say_what_happened_the_error_names_the_old_records() {
    let fake = Owned::start().await;
    let old = format!("GET {DNS}");
    fake.says(
        &old,
        200,
        json!({"result": [record("old", "A", "192.0.2.1")]}),
    );
    fake.says_then(
        &format!("POST {DNS}/batch"),
        (502, json!("bad gateway")),
        &old,
        (502, json!("bad gateway")),
    );
    let error = fake.publish(true).await.err().unwrap().to_string();
    assert!(error.contains("A 192.0.2.1"), "{error}");
    assert!(!fake.calls().iter().any(|call| call.starts_with("DELETE")));
}
