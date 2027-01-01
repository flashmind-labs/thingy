use super::*;
use crate::{
    agent::{models::ModelChoices, provider::MultiProvider},
    app::ServerTools,
    apps::cloudflare::{process::tests::fake, tests::Fake},
    store::{Store, TestDb},
};
use iroh::SecretKey;
use std::collections::HashMap;
use tempfile::TempDir;
use url::Url;

const REDIRECT: &str = "http://127.0.0.1:47131/cloudflare/callback";

struct World {
    cloudflare: Fake,
    store: Store,
    _dir: TempDir,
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
            _dir: dir,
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
async fn only_the_owner_publishes_and_never_the_whole_server() {
    {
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

    {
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
}
