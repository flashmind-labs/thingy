use super::*;
use crate::{
    agent::{models::ModelChoices, provider::MultiProvider},
    api::http::Local,
    app::ServerTools,
    apps::cloudflare::{
        process::tests::{alive, fake, pids},
        tests::Fake,
    },
    apps::permissions,
    protocol::AddressProblem,
    push::Pulse,
    store::{Store, TestDb},
};
use flashmind::types::tool::{ToolContext, ToolResult};
use iroh::SecretKey;
use std::{
    collections::{HashMap, HashSet},
    fs,
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use url::Url;

const REDIRECT: &str = "http://127.0.0.1:47131/cloudflare/callback";

struct World {
    cloudflare: Fake,
    store: Store,
    dir: TempDir,
    install: Install,
    key: SecretKey,
    _db: TestDb,
}

impl World {
    async fn new() -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let key = SecretKey::from_bytes(&[7; 32]);
        store.claim_instance("alice", &key.public()).await.unwrap();
        let (dir, install) = fake();
        Self {
            cloudflare: Fake::start().await,
            store,
            dir,
            install,
            key,
            _db: db,
        }
    }

    /// The server, as it is after a start.
    async fn app(&self) -> Arc<App> {
        let model: flashmind::types::Model = "openai:test".parse().unwrap();
        let mut app = App::new(
            self.store.clone(),
            Arc::new(MultiProvider::default()),
            flashmind::types::AgentLlmConfig::new(model.clone()),
            ServerTools {
                server_id: Some(self.key.public()),
                http_listen: Some("[::]:47122".parse().unwrap()),
                credential_key: Some(crate::account::credentials::CredentialKey::derive(
                    &self.key,
                )),
                ..Default::default()
            },
            ModelChoices::only(model),
        );
        Arc::get_mut(&mut app).unwrap().cloudflare = Cloudflare::new(Some(self.install.clone()));
        app.load_public_url().await.unwrap();
        app.start_cloudflare().await;
        app
    }

    fn user(&self, id: &str) -> Arc<User> {
        self.cloudflare.user(self.store.clone(), id)
    }
}

async fn sign_in(world: &World, app: &App, owner: &User) -> CloudflareState {
    let started = app.start_cloudflare_sign_in(owner, REDIRECT).await.unwrap();
    let page = Url::parse(&started.auth_url).unwrap();
    let asked: HashMap<_, _> = page.query_pairs().into_owned().collect();
    assert_eq!(asked["client_id"], "made");
    assert_eq!(asked["redirect_uri"], REDIRECT);
    assert_eq!(
        asked["scope"],
        "argotunnel.write dns.write zone.read offline_access"
    );
    assert_eq!(asked["code_challenge_method"], "S256");
    let issuer = Some(world.cloudflare.url.as_str());
    app.finish_cloudflare_sign_in(owner, "code", &started.state, issuer)
        .await
        .unwrap()
}

fn thingy() -> PublishOnCloudflare {
    PublishOnCloudflare {
        zone: "z1".to_owned(),
        name: "thingy".to_owned(),
        replace: false,
    }
}

const URL: &str = "https://thingy.example.com";

#[tokio::test]
async fn an_address_lasts_through_a_restart_until_it_is_stopped_and_removed() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    assert_eq!(
        sign_in(&world, &app, &owner).await.zones[0].name,
        "example.com"
    );

    let done = app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    let site = done.state.published.unwrap();
    assert_eq!((site.url.as_str(), site.connected), (URL, false));
    assert_eq!(app.public_url().as_deref(), Some(URL));
    let token = async {
        pids(world.dir.path(), 1).await;
        fs::read_to_string(world.dir.path().join("token")).unwrap()
    };
    assert_eq!(token.await.trim(), "run-token");
    let args = fs::read_to_string(world.dir.path().join("args")).unwrap();
    assert!(!args.contains("run-token"), "{args}");
    // The server listens everywhere, and the tunnel reaches it on loopback.
    let routes = world
        .cloudflare
        .body("PUT /accounts/acc/cfd_tunnel/t1/configurations");
    // Only webhooks and the share page are open; the rest of the server is not found.
    let ingress = serde_json::json!([
        {"hostname": "thingy.example.com", "path": "^/(webhooks/[^/]+|s/?)$", "service": "http://[::1]:47122"},
        {"service": "http_status:404"},
    ]);
    assert_eq!(routes["config"]["ingress"], ingress);
    assert!(app.check_public_url_free().await.is_err());

    app.stop_tunnel().await;
    let app = world.app().await;
    let second = pids(world.dir.path(), 2).await[1];
    assert_eq!(app.public_url().as_deref(), Some(URL));

    // A stop needs no sign-in, and a restart does not undo it.
    let state = app.stop_cloudflare(&owner).await.unwrap();
    assert_eq!(state.leftover.as_deref(), Some(URL));
    assert!(state.published.is_none() && app.public_url().is_none());
    assert!(!alive(second));
    let app = world.app().await;
    assert!(app.cloudflare.runner.age().is_none());
    assert!(app.check_public_url_free().await.is_ok());

    // The sign-in lasted through it all.
    let state = app.remove_cloudflare(&owner, false).await.unwrap();
    assert!(state.leftover.is_none() && state.signed_in);
    let calls = world.cloudflare.calls();
    // Only the list of domains to pick from is read after it.
    let last_change = calls.iter().rfind(|call| !call.starts_with("GET"));
    assert_eq!(last_change.unwrap(), "DELETE /accounts/acc/cfd_tunnel/t1");
}

#[tokio::test]
async fn only_the_owner_changes_anything() {
    let world = World::new().await;
    let app = world.app().await;
    let guest = world.user("bob");
    let refused = |error: ApiError| assert!(matches!(error, ApiError::Unauthorized {}));

    refused(
        app.start_cloudflare_sign_in(&guest, REDIRECT)
            .await
            .unwrap_err(),
    );
    refused(
        app.finish_cloudflare_sign_in(&guest, "code", "state", None)
            .await
            .unwrap_err(),
    );
    refused(
        app.publish_on_cloudflare(&guest, thingy())
            .await
            .unwrap_err(),
    );
    refused(app.stop_cloudflare(&guest).await.unwrap_err());
    refused(app.remove_cloudflare(&guest, true).await.unwrap_err());
    refused(app.restart_cloudflare(&guest).await.unwrap_err());
    refused(app.sign_out_cloudflare(&guest).await.unwrap_err());
    refused(
        app.set_cloudflare_assistant(&guest, true)
            .await
            .unwrap_err(),
    );

    sign_in(&world, &app, &world.user("alice")).await;
    let seen = app.cloudflare_state(&guest).await.unwrap();
    assert!(!seen.can_change && !seen.signed_in && seen.zones.is_empty());
}

#[tokio::test]
async fn publishing_is_refused_without_a_sign_in_or_during_another_change() {
    let world = World::new().await;
    let app = world.app().await;
    let owner = world.user("alice");
    let error = app.publish_on_cloudflare(&owner, thingy()).await;
    assert!(error.unwrap_err().to_string().contains(SIGN_IN_FIRST));

    app.start_cloudflare_sign_in(&owner, REDIRECT)
        .await
        .unwrap();
    let wrong = app.finish_cloudflare_sign_in(&owner, "code", "wrong", None);
    assert!(wrong.await.is_err());
    sign_in(&world, &app, &owner).await;

    for name in ["a.b", "-a", "a b", "*"] {
        let bad = PublishOnCloudflare {
            name: name.to_owned(),
            ..thingy()
        };
        assert!(app.publish_on_cloudflare(&owner, bad).await.is_err());
    }

    let busy = app.cloudflare.changing.lock().await;
    let error = app.publish_on_cloudflare(&owner, thingy()).await;
    assert!(matches!(error, Err(ApiError::Conflict { .. })));
    drop(busy);

    let calls = world.cloudflare.calls();
    assert!(!calls.iter().any(|call| call.contains("cfd_tunnel")));
}

#[tokio::test]
async fn a_leftover_cloudflare_refuses_to_remove_can_be_forgotten() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    sign_in(&world, &app, &owner).await;
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    app.stop_cloudflare(&owner).await.unwrap();
    let refusal = serde_json::json!({"errors": [{"message": "not yours"}]});
    world
        .cloudflare
        .says("GET /zones/z1/dns_records/r1", 403, refusal);
    assert!(app.remove_cloudflare(&owner, false).await.is_err());

    let state = app.remove_cloudflare(&owner, true).await.unwrap();
    assert!(state.leftover.is_none());
}

#[tokio::test]
async fn a_start_puts_right_what_a_crash_left_half_done() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    sign_in(&world, &app, &owner).await;
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    app.stop_tunnel().await;
    app.set_public_url(None, "alice").await.unwrap();
    let app = world.app().await;
    assert_eq!(app.public_url().as_deref(), Some(URL));

    app.stop_cloudflare(&owner).await.unwrap();
    app.set_public_url(Some(URL.to_owned()), "alice")
        .await
        .unwrap();
    assert!(world.app().await.public_url().is_none());
}

#[tokio::test]
async fn a_tunnel_that_opened_all_of_the_server_does_not_run_again() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    sign_in(&world, &app, &owner).await;
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    app.stop_tunnel().await;
    let mut saved = app.cloudflare_saved().await.unwrap().unwrap();
    saved.site.webhooks_only = false;
    app.save_cloudflare(Some(&saved), "alice").await.unwrap();

    let app = world.app().await;
    assert!(app.cloudflare.runner.age().is_none() && app.public_url().is_none());
    let state = app.cloudflare_state(&owner).await.unwrap();
    assert_eq!(state.leftover.as_deref(), Some(URL));
}

#[tokio::test]
async fn an_address_from_before_share_links_makes_none_until_it_is_published_again() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    sign_in(&world, &app, &owner).await;
    let done = app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    assert!(done.state.published.unwrap().share_page);
    assert_eq!(app.share_address().await.unwrap(), Ok(URL.parse().unwrap()));

    let mut saved = app.cloudflare_saved().await.unwrap().unwrap();
    saved.site.share_page = false;
    app.save_cloudflare(Some(&saved), "alice").await.unwrap();
    let app = world.app().await;
    assert_eq!(
        app.share_address().await.unwrap(),
        Err(AddressProblem::PublishAgain)
    );
    // Its webhooks go on.
    let state = app.cloudflare_state(&owner).await.unwrap();
    assert!(!state.published.unwrap().share_page);

    app.stop_cloudflare(&owner).await.unwrap();
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    assert!(app.share_address().await.unwrap().is_ok());
}

#[tokio::test]
async fn a_stopped_address_starts_again_without_a_sign_in() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    sign_in(&world, &app, &owner).await;
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    assert!(!owner.mcp_connected().await.unwrap().contains("cloudflare"));
    assert!(owner.mcp_tools().await.tools.is_empty());

    app.stop_cloudflare(&owner).await.unwrap();
    let state = app.sign_out_cloudflare(&owner).await.unwrap();
    assert!(state.can_restart && !state.signed_in);
    assert!(app.remove_cloudflare(&owner, false).await.is_err());

    let state = app.restart_cloudflare(&owner).await.unwrap();
    assert_eq!(state.published.unwrap().url, URL);
    assert_eq!(app.public_url().as_deref(), Some(URL));
    assert!(app.restart_cloudflare(&owner).await.is_err());
}

#[tokio::test]
async fn the_assistant_uses_the_sign_in_only_while_the_owner_lets_it() {
    const EXECUTE: &str = "MCP_CLOUDFLARE-ACCOUNT_EXECUTE";
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    assert!(app.set_cloudflare_assistant(&owner, true).await.is_err());
    assert_eq!(sign_in(&world, &app, &owner).await.assistant, Some(false));
    assert!(owner.mcp_tools().await.tools.is_empty());

    let state = app.set_cloudflare_assistant(&owner, true).await.unwrap();
    assert_eq!(state.assistant, Some(true));
    let tools = owner.mcp_tools().await.tools;
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name(), EXECUTE);
    assert!(world.user("bob").mcp_tools().await.tools.is_empty());
    let nothing = HashSet::new();
    let bot = owner.mcp_tools_for(Some(&nothing), Some(&nothing)).await;
    assert!(bot.tools.is_empty());

    // It asks, until the user allows it always.
    let (rule, acts) = permissions::lookup(EXECUTE).unwrap();
    assert_eq!(acts, permissions::Acts::Always);
    let asks = async || {
        !owner
            .app_rules()
            .await
            .unwrap()
            .allows(rule.as_ref(), EXECUTE)
    };
    assert!(asks().await);
    permissions::allow_always_in(&owner, EXECUTE, false)
        .await
        .unwrap();
    assert!(!asks().await);

    let listed = owner.server_tools(cloudflare::ASSISTANT).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].slug.as_ref(), EXECUTE);

    let query = serde_json::json!({"method": "GET", "path": "/zones"});
    let code = format!("async () => {{ const q = {query};\n}}");
    let args = serde_json::json!({ "code": code });
    let never = CancellationToken::new();
    let run = || tools[0].execute(ToolContext::new("call", args.clone(), None, &never));
    assert!(matches!(run().await.unwrap(), ToolResult::Success { .. }));
    assert_eq!(world.cloudflare.calls().last().unwrap(), "GET /zones");

    // Turned off, a run under way loses it too, and so does the allow.
    app.set_cloudflare_assistant(&owner, false).await.unwrap();
    assert!(matches!(run().await.unwrap(), ToolResult::Failure { .. }));
    assert!(owner.mcp_tools().await.tools.is_empty() && asks().await);
    assert!(owner.server_tools(cloudflare::ASSISTANT).await.is_err());

    // Signing out turns it off for the next sign-in.
    app.set_cloudflare_assistant(&owner, true).await.unwrap();
    app.sign_out_cloudflare(&owner).await.unwrap();
    assert_eq!(sign_in(&world, &app, &owner).await.assistant, Some(false));
}

#[tokio::test]
async fn a_sign_in_cloudflare_ended_is_forgotten() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    assert!(sign_in(&world, &app, &owner).await.signed_in);

    world.cloudflare.end_sign_in();
    app.cloudflare.zones.set(None);
    let state = app.cloudflare_state(&owner).await.unwrap();
    assert!(!state.signed_in && state.zones.is_empty());
    assert!(!owner.has_cloudflare().await.unwrap());
}

#[tokio::test]
async fn a_new_local_address_says_to_publish_again() {
    let world = World::new().await;
    let owner = world.user("alice");
    let app = world.app().await;
    sign_in(&world, &app, &owner).await;
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    app.stop_tunnel().await;

    let mut app = world.app().await;
    Arc::get_mut(&mut app).unwrap().http_listen = Some("[::]:5000".parse().unwrap());
    let site = app.cloudflare_state(&owner).await.unwrap().published;
    let problem = site.unwrap().problem.unwrap();
    assert!(problem.contains("publish again"), "{problem}");
}

#[tokio::test]
async fn a_record_sealed_with_another_key_does_not_lock_the_public_url() {
    let world = World::new().await;
    world
        .store
        .set_cloudflare_sealed(Some(&[0; 64]), "alice")
        .await
        .unwrap();
    let app = world.app().await;
    assert!(app.check_public_url_free().await.is_ok());
    let state = app.cloudflare_state(&world.user("alice")).await.unwrap();
    assert!(state.published.is_none() && state.leftover.is_none());
}

#[tokio::test]
async fn the_address_is_connected_only_when_this_server_answers() {
    let world = World::new().await;
    let app = world.app().await;
    let ours = Local::start(app.clone(), &world.key, Pulse::manual())
        .await
        .unwrap();
    assert_eq!(app.address_problem(ours.url()).await, None);

    let twin = Local::start(world.app().await, &world.key, Pulse::manual())
        .await
        .unwrap();
    assert!(app.address_problem(twin.url()).await.is_some());
    assert!(app.address_problem("http://127.0.0.1:1").await.is_some());
}
