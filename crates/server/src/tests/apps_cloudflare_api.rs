use super::{api::Record, *};
use crate::agent::auth::Pkce;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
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
}

/// A Cloudflare with one domain, `example.com`.
pub(crate) struct Fake {
    pub(crate) endpoints: Endpoints,
    script: Arc<Mutex<Script>>,
    _serving: AbortOnDropHandle<()>,
}

async fn answer(State(script): State<Arc<Mutex<Script>>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    let call = format!("{} {}", parts.method, parts.uri.path());
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    let mut script = script.lock().unwrap();
    script.asked.push((call.clone(), body));
    let said = script.answers.get(&call).cloned();

    if let Some((_, next, answer)) = script.then.take_if(|(first, ..)| *first == call) {
        script.answers.insert(next, answer);
    }

    if let Some((status, value)) = said {
        return (StatusCode::from_u16(status).unwrap(), Json(value)).into_response();
    }

    let result = match call.as_str() {
        "GET /zones" => json!([{"id": "z1", "name": "example.com", "account": {"id": "acc"}}]),
        "GET /zones/z1/dns_records" => json!([]),
        "GET /zones/z1/dns_records/r1" => record("r1", "CNAME", "t1.cfargotunnel.com"),
        "POST /zones/z1/dns_records/batch" => json!({"posts": [{"id": "r1"}]}),
        "GET /accounts/acc/cfd_tunnel/t1/token" => json!("run-token"),
        "POST /token" => return Json(json!({"access_token": "access"})).into_response(),
        _ => json!({"id": "t1"}),
    };
    Json(json!({"success": true, "errors": [], "result": result})).into_response()
}

fn record(id: &str, kind: &str, content: &str) -> Value {
    json!({"id": id, "name": "thingy.example.com", "type": kind, "content": content,
        "ttl": 1, "proxied": true, "comment": null})
}

impl Fake {
    pub(crate) async fn start() -> Self {
        let script = Arc::new(Mutex::new(Script::default()));
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().fallback(answer).with_state(script.clone());
        let serving = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            endpoints: Endpoints {
                authorize: format!("{base}/auth"),
                token: format!("{base}/token"),
                api: base,
            },
            script,
            _serving: AbortOnDropHandle::new(serving),
        }
    }

    fn api(&self) -> Api {
        Api::new(
            thingy_proto::https::client().build().unwrap(),
            &self.endpoints,
            SecretString::from("access"),
        )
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

    fn body(&self, call: &str) -> Value {
        let script = self.script.lock().unwrap();
        let asked = script.asked.iter().rev().find(|(asked, _)| asked == call);
        asked.unwrap().1.clone()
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
    let fake = Fake::start().await;
    let (site, _) = site_of(fake.publish(false).await.unwrap());

    assert_eq!(site.url(), "https://thingy.example.com");
    assert_eq!(site.token().expose_secret(), "run-token");
    assert!(!format!("{site:?}").contains("run-token"));
    assert_eq!(
        fake.body(&format!("PUT {TUNNEL}/t1/configurations"))["config"]["ingress"],
        json!([
            {"hostname": "thingy.example.com", "service": "http://127.0.0.1:47122"},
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
    let fake = Fake::start().await;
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
        let fake = Fake::start().await;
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
    let fake = Fake::start().await;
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
async fn the_sign_in_proves_itself_with_pkce() {
    let fake = Fake::start().await;
    let pkce = Pkce::generate();
    let redirect = "http://127.0.0.1:47131/cloudflare/callback";
    let url = authorize_url(&fake.endpoints, "client", redirect, &pkce, "state").unwrap();
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["scope"], "argotunnel.write dns.write zone.read");
    assert_eq!(query["code_challenge"], pkce.challenge);
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["redirect_uri"], redirect);

    let http = thingy_proto::https::client().build().unwrap();
    let token = exchange(
        &http,
        &fake.endpoints,
        "client",
        redirect,
        "code",
        &pkce.verifier,
    )
    .await
    .unwrap();
    assert_eq!(token.expose_secret(), "access");
    let form = fake.body("POST /token");
    assert!(
        form.as_str()
            .unwrap()
            .contains(&format!("code_verifier={}", pkce.verifier.expose_secret()))
    );
}

#[test]
fn the_tunnel_reaches_a_server_that_listens_everywhere() {
    let origin = |listen: &str| super::origin(listen.parse().unwrap());
    assert_eq!(origin("[::]:47122"), "http://[::1]:47122");
    assert_eq!(origin("0.0.0.0:47122"), "http://127.0.0.1:47122");
    assert_eq!(origin("192.0.2.7:80"), "http://192.0.2.7:80");
}

#[test]
fn a_name_is_one_label_or_the_domain_itself() {
    let host = |name: &str| hostname(name, "example.com").ok();
    assert_eq!(host(" Thingy "), Some("thingy.example.com".to_owned()));
    assert_eq!(host(""), Some("example.com".to_owned()));

    for bad in ["a.b", "-a", "a-", "a b", "*", "a/b"] {
        assert_eq!(host(bad), None, "{bad}");
    }
}

#[tokio::test]
async fn a_dns_change_whose_answer_was_lost_still_counts() {
    let fake = Fake::start().await;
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
    let fake = Fake::start().await;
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
