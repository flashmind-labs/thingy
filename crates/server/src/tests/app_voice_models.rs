use super::*;
use crate::{
    agent::models::ModelChoices,
    app::{ConfigServiceKeys, ServerKeysRuntime, ServerTools},
    store::{SignIn, Store, TestDb},
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, ModelInfo, Provider,
};
use iroh::SecretKey;

/// A provider nothing here calls.
struct Silent;

#[async_trait]
impl LlmProvider for Silent {
    fn name(&self) -> &str {
        "silent"
    }
    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        None
    }
    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        unreachable!("picking completes nothing")
    }
}

fn listed(id: &str, blocked: Option<VoiceModelBlock>, voices: &[&str]) -> VoiceModelChoice {
    VoiceModelChoice {
        name: format!("Listed {id}"),
        blocked,
        voices: voices.iter().map(|voice| (*voice).to_owned()).collect(),
        ..choice(id.to_owned(), Unsaid, None)
    }
}

/// A server with an OpenRouter key and the service `keys`, with two input
/// models and one speech model listed.
async fn app(store: Store, keys: ConfigServiceKeys) -> Arc<App> {
    let default: flashmind::types::Model = "openrouter:vendor/default".parse().unwrap();
    let app = App::new(
        store,
        Arc::new(Silent),
        AgentLlmConfig::new(default.clone()),
        ServerTools {
            openrouter_key: Some(SecretString::from("test-key")),
            server_keys: Some(Arc::new(ServerKeysRuntime::from_config(&keys))),
            ..ServerTools::default()
        },
        ModelChoices::only(default),
    );
    app.voice_catalog
        .fill(
            vec![
                listed("elevenlabs/scribe-v3", None, &[]),
                listed("vendor/hears", None, &[]),
                listed("vendor/private", Some(VoiceModelBlock::Privacy), &[]),
            ],
            vec![listed("vendor/speaks", None, &["ann", "bob"])],
        )
        .await;
    app
}

async fn owner(app: &Arc<App>) -> Arc<User> {
    app.sign_in(&SecretKey::generate().public())
        .await
        .expect("signing in")
        .expect("admitted")
        .user
}

#[tokio::test]
async fn picks_are_checked_used_at_once_and_kept() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let app = app(store.clone(), ConfigServiceKeys::default()).await;
    let owner = owner(&app).await;

    // With no live key, dictation works through OpenRouter.
    let before = app.voice_models(&owner).await.unwrap();
    assert!(before.can_change);
    assert_eq!(before.input.model, "elevenlabs/scribe-v3");
    assert!(!before.input.picked);
    assert!(app.realtime_stt().available());
    // ElevenLabs' live model can be picked through OpenRouter; Mistral's needs
    // its own key.
    let block_of = |id: &str| {
        let found = before.input_choices.iter().find(|model| model.id == id);
        found.expect("listed").blocked
    };
    assert_eq!(block_of(LIVE_ELEVENLABS), None);
    assert_eq!(block_of(LIVE_MISTRAL), Some(VoiceModelBlock::Key));

    for refused in ["vendor/private", "vendor/unlisted", LIVE_MISTRAL, "x"] {
        let answer = app
            .set_voice_model(&owner, VoiceJob::Input, Some(refused.into()), None)
            .await;
        assert!(
            matches!(answer, Err(ApiError::BadRequest { .. })),
            "{refused}"
        );
    }

    let relayed = app
        .set_voice_model(&owner, VoiceJob::Input, Some(LIVE_ELEVENLABS.into()), None)
        .await
        .unwrap();
    assert_eq!(relayed.input.model, LIVE_ELEVENLABS);
    assert!(app.realtime_stt().available());

    let after = app
        .set_voice_model(&owner, VoiceJob::Input, Some("vendor/hears".into()), None)
        .await
        .unwrap();
    assert_eq!(after.input.model, "vendor/hears");
    assert_eq!(after.input.name, "Listed vendor/hears");
    assert!(after.input.picked);

    let speaks = |voice: Option<&str>| {
        app.set_voice_model(
            &owner,
            VoiceJob::Speech,
            Some("vendor/speaks".into()),
            voice.map(str::to_owned),
        )
    };
    assert!(speaks(Some("nobody")).await.is_err());
    let first = speaks(None).await.unwrap();
    assert_eq!(first.speech.voice.as_deref(), Some("ann"));
    speaks(Some("bob")).await.unwrap();

    let again = self::app(store, ConfigServiceKeys::default()).await;
    again.load_voice_models().await.unwrap();
    let kept = again.voice_models(&owner).await.unwrap();
    assert_eq!(kept.input.model, "vendor/hears");
    assert_eq!(kept.speech.model, "vendor/speaks");
    assert_eq!(kept.speech.voice.as_deref(), Some("bob"));

    let cleared = again
        .set_voice_model(&owner, VoiceJob::Speech, None, None)
        .await
        .unwrap();
    assert!(!cleared.speech.picked);
    assert_eq!(cleared.speech.voice.as_deref(), Some("george"));
}

#[tokio::test]
async fn a_live_key_hears_by_default_and_a_pick_goes_over_it() {
    let db = TestDb::new().await.expect("a test database");
    let keys = ConfigServiceKeys {
        elevenlabs: Some(SecretString::from("test-key")),
        mistral: Some(SecretString::from("test-key")),
        ..ConfigServiceKeys::default()
    };
    let app = app(db.store().await.expect("a store"), keys).await;
    let owner = owner(&app).await;
    let before = app.voice_models(&owner).await.unwrap();
    assert_eq!(before.input.model, LIVE_ELEVENLABS);
    assert_eq!(before.input.name, "ElevenLabs: Scribe v3 Live");

    for pick in [LIVE_MISTRAL, "vendor/hears"] {
        let after = app
            .set_voice_model(&owner, VoiceJob::Input, Some(pick.into()), None)
            .await
            .unwrap();
        assert_eq!(after.input.model, pick);
        assert_eq!(after.input.default_name, "ElevenLabs: Scribe v3 Live");
    }
}

#[tokio::test]
async fn only_the_owner_picks() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let app = app(store.clone(), ConfigServiceKeys::default()).await;
    owner(&app).await;
    // An account from before the server had one owner.
    let SignIn::Account { account, .. } = store
        .sign_in(&SecretKey::generate().public())
        .await
        .expect("an account")
    else {
        panic!("a new key is never revoked");
    };
    let stranger = app.start_user(&account);
    assert!(!app.voice_models(&stranger).await.unwrap().can_change);
    assert!(matches!(
        app.set_voice_model(&stranger, VoiceJob::Input, None, None)
            .await,
        Err(ApiError::Unauthorized {})
    ));
}

#[test]
fn the_list_tells_languages_dates_and_what_is_blocked() {
    let entries: Entries = serde_json::from_value(serde_json::json!({ "data": [
        { "id": "vendor/new", "canonical_slug": "vendor/new-20261203", "name": "Vendor: New",
          "description": "It supports 60 languages with", "created": 1, "supported_voices": null },
        { "id": "openai/whisper-large-v3", "canonical_slug": "openai/whisper-large-v3", "created": 1_777_642_266 },
        { "id": "vendor/plain", "canonical_slug": "vendor/plain-2602", "created": 5 },
        { "id": "hexgrad/kokoro-82m", "canonical_slug": "hexgrad/kokoro-82m", "created": 5 },
        { "id": "vendor/new:batch" },
    ]}))
    .unwrap();
    let allowed = HashSet::from(["vendor/new".to_owned()]);
    let listed = choices(entries.data, Some(&allowed));
    let told: Vec<_> = listed
        .iter()
        .map(|model| {
            (
                model.id.as_str(),
                model.languages,
                model.more_languages,
                model.released,
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (
                "vendor/new",
                Some(60),
                false,
                midnight("2026-12-03", "%Y-%m-%d")
            ),
            // Its own day, not the one OpenRouter listed it.
            (
                "openai/whisper-large-v3",
                Some(99),
                true,
                midnight("2023-11-06", "%Y-%m-%d")
            ),
            ("vendor/plain", None, false, Some(5)),
            // Older than the day OpenRouter gives.
            ("hexgrad/kokoro-82m", None, false, None),
        ]
    );
    assert_eq!(listed[0].blocked, None);
    assert_eq!(listed[1].blocked, Some(VoiceModelBlock::Privacy));
}

#[test]
fn a_description_tells_its_count() {
    assert_eq!(languages_in("audio in 90+ languages with"), AtLeast(90));
    assert_eq!(
        languages_in("across more than 40 languages for"),
        AtLeast(40)
    );
    assert_eq!(languages_in("one hour in 40 languages,"), Exactly(40));
    assert_eq!(languages_in("multiple languages"), Unsaid);
}

#[test]
fn every_known_release_day_is_a_day() {
    for fact in FACTS {
        if let Some(day) = fact.released {
            assert!(midnight(day, "%Y-%m-%d").is_some(), "{}", fact.id);
        }
    }
}

#[tokio::test]
async fn an_openrouter_key_added_later_serves_a_kept_live_pick() {
    let db = TestDb::new().await.expect("a test database");
    let app = app(
        db.store().await.expect("a store"),
        ConfigServiceKeys::default(),
    )
    .await;
    let owner = owner(&app).await;
    app.set_voice_model(&owner, VoiceJob::Input, Some(LIVE_ELEVENLABS.into()), None)
        .await
        .unwrap();

    app.credits.set_key(None).await;
    app.load_voice_models().await.unwrap();
    assert!(app.relayed_stt().is_none());

    app.credits
        .set_key(Some(SecretString::from("later-key")))
        .await;
    assert!(app.relayed_stt().is_some());
    assert!(app.realtime_stt().available());
}
