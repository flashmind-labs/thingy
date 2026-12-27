use super::*;
use crate::{
    agent::{models::ModelChoices, provider::MultiProvider},
    api::http::Local,
    app::ServerTools,
    apps::cloudflare::{
        process::tests::{alive, fake, pids},
        tests::Fake,
    },
    push::Pulse,
    store::{Store, TestDb},
};
use iroh::SecretKey;
use std::{collections::HashMap, fs};
use tempfile::TempDir;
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
        store.claim_instance("owner", &key.public()).await.unwrap();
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
        Arc::get_mut(&mut app).unwrap().cloudflare = Cloudflare::new(
            self.cloudflare.endpoints.clone(),
            Some(self.install.clone()),
        );
        app.load_public_url().await.unwrap();
        app.start_cloudflare().await;
        app
    }

    fn user(&self, id: &str) -> Arc<User> {
        User::for_test(self.store.clone(), id)
    }
}

async fn sign_in(app: &App, owner: &User) -> CloudflareState {
    let started = app.start_cloudflare_sign_in(owner, REDIRECT).await.unwrap();
    let page = Url::parse(&started.auth_url).unwrap();
    let asked: HashMap<_, _> = page.query_pairs().into_owned().collect();
    assert_eq!(asked["client_id"], "made");
    assert_eq!(asked["redirect_uri"], REDIRECT);
    assert_eq!(asked["scope"], "argotunnel.write dns.write zone.read");
    assert_eq!(asked["code_challenge_method"], "S256");
    app.finish_cloudflare_sign_in(owner, "code", &started.state)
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
    let owner = world.user("owner");
    let app = world.app().await;
    assert_eq!(sign_in(&app, &owner).await.zones[0].name, "example.com");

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
    assert_eq!(
        routes["config"]["ingress"][0]["service"],
        "http://[::1]:47122"
    );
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

    assert!(app.remove_cloudflare(&owner, false).await.is_err());
    sign_in(&app, &owner).await;
    let state = app.remove_cloudflare(&owner, false).await.unwrap();
    assert!(state.leftover.is_none());
    let calls = world.cloudflare.calls();
    assert_eq!(calls.last().unwrap(), "DELETE /accounts/acc/cfd_tunnel/t1");
}

#[tokio::test]
async fn only_the_owner_changes_anything() {
    let world = World::new().await;
    let app = world.app().await;
    let guest = world.user("guest");
    let refused = |error: ApiError| assert!(matches!(error, ApiError::Unauthorized {}));

    refused(
        app.start_cloudflare_sign_in(&guest, REDIRECT)
            .await
            .unwrap_err(),
    );
    refused(
        app.finish_cloudflare_sign_in(&guest, "code", "state")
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

    sign_in(&app, &world.user("owner")).await;
    let seen = app.cloudflare_state(&guest).await.unwrap();
    assert!(!seen.can_change && !seen.signed_in && seen.zones.is_empty());
}

#[tokio::test]
async fn publishing_is_refused_without_a_sign_in_or_during_another_change() {
    let world = World::new().await;
    let app = world.app().await;
    let owner = world.user("owner");
    let error = app.publish_on_cloudflare(&owner, thingy()).await;
    assert!(error.unwrap_err().to_string().contains(SIGN_IN_FIRST));

    let started = app
        .start_cloudflare_sign_in(&owner, REDIRECT)
        .await
        .unwrap();
    let wrong = app.finish_cloudflare_sign_in(&owner, "code", "wrong").await;
    assert!(wrong.is_err());
    app.finish_cloudflare_sign_in(&owner, "code", &started.state)
        .await
        .unwrap();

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
    let owner = world.user("owner");
    let app = world.app().await;
    sign_in(&app, &owner).await;
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    app.stop_cloudflare(&owner).await.unwrap();
    let refusal = serde_json::json!({"errors": [{"message": "not yours"}]});
    world
        .cloudflare
        .says("GET /zones/z1/dns_records/r1", 403, refusal);
    sign_in(&app, &owner).await;
    assert!(app.remove_cloudflare(&owner, false).await.is_err());

    let state = app.remove_cloudflare(&owner, true).await.unwrap();
    assert!(state.leftover.is_none());
}

#[tokio::test]
async fn a_start_puts_right_what_a_crash_left_half_done() {
    let world = World::new().await;
    let owner = world.user("owner");
    let app = world.app().await;
    sign_in(&app, &owner).await;
    app.publish_on_cloudflare(&owner, thingy()).await.unwrap();
    app.stop_tunnel().await;
    app.set_public_url(None, "owner").await.unwrap();
    let app = world.app().await;
    assert_eq!(app.public_url().as_deref(), Some(URL));

    app.stop_cloudflare(&owner).await.unwrap();
    app.set_public_url(Some(URL.to_owned()), "owner")
        .await
        .unwrap();
    assert!(world.app().await.public_url().is_none());
}

#[tokio::test]
async fn a_new_local_address_says_to_publish_again() {
    let world = World::new().await;
    let owner = world.user("owner");
    let app = world.app().await;
    sign_in(&app, &owner).await;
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
        .set_cloudflare_sealed(Some(&[0; 64]), "owner")
        .await
        .unwrap();
    let app = world.app().await;
    assert!(app.check_public_url_free().await.is_ok());
    let state = app.cloudflare_state(&world.user("owner")).await.unwrap();
    assert!(state.published.is_none() && state.leftover.is_none());
}

#[tokio::test]
async fn the_address_is_connected_only_when_this_server_answers() {
    let world = World::new().await;
    let app = world.app().await;
    let local = |key: SecretKey| {
        let app = app.clone();
        async move { Local::start(app, &key, Pulse::manual()).await.unwrap() }
    };
    let ours = local(world.key.clone()).await;
    assert_eq!(app.address_problem(ours.url()).await, None);

    let other = local(SecretKey::from_bytes(&[8; 32])).await;
    let problem = app.address_problem(other.url()).await.unwrap();
    assert!(problem.contains("Another server"), "{problem}");
    drop(other);
    assert!(app.address_problem("http://127.0.0.1:1").await.is_some());
}
