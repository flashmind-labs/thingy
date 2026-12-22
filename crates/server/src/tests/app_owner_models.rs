use super::*;
use crate::{
    agent::models::ModelChoices,
    app::ServerTools,
    protocol::{ModelPurpose, ProviderRouting, RoutedModels},
    store::SignIn,
    store::{Store, TestDb},
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, ModelCapabilities, ModelInfo,
    ModelPricing, Provider, ProviderPreferences, ReasoningLevel, StreamEvent,
};
use iroh::SecretKey;
use rust_decimal::Decimal;
use std::sync::{Arc, Mutex};

/// A provider that lists a few models. `vendor/private` has no endpoint that keeps to
/// the privacy settings; the rest answer.
#[derive(Default)]
struct Lists {
    /// The routing each completion sent.
    routed: Mutex<Vec<Option<ProviderPreferences>>>,
}

fn listed(id: &str, name: &str, chat: bool, tools: bool) -> ModelInfo {
    ModelInfo {
        id: id.into(),
        name: Some(name.into()),
        context_length: Some(128_000),
        max_completion_tokens: None,
        capabilities: ModelCapabilities {
            tool_calling: tools,
            images: id == "vendor/fast",
            ..Default::default()
        },
        categories: if chat {
            vec![ModelCategory::Chat]
        } else {
            vec![ModelCategory::ImageGeneration]
        },
        created_at: None,
        pricing: ModelPricing {
            prompt: Some(Decimal::new(25, 8)),
            completion: Some(Decimal::new(1, 6)),
            ..Default::default()
        },
        image: Default::default(),
    }
}

#[async_trait]
impl LlmProvider for Lists {
    fn name(&self) -> &str {
        "stub"
    }
    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        Some(vec![
            listed("vendor/fast", "Vendor: Zeta Fast", true, true),
            listed("vendor/private", "Vendor: Private", true, true),
            listed("vendor/painter", "Vendor: Painter", false, true),
            listed("vendor/quiet", "Vendor: Quiet", true, false),
            listed("vendor/fast:batch", "Vendor: Zeta Fast (batch)", true, true),
            listed(SUGGESTED[1].id, "Suggested: Second", true, true),
            listed("openai/gpt-6.3-astra", "OpenAI: GPT-6.3 Astra", true, true),
        ])
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.routed
            .lock()
            .expect("the routing lock")
            .push(request.provider_preferences.clone());
        let private = request.model.name() == "vendor/private";
        Box::pin(async_stream::stream! {
            if private {
                yield Err(anyhow::anyhow!(
                    "openrouter error: API error 404 Not Found: {{\"error\":{{\"message\":\"No endpoints found matching your data policy (Zero data retention).\",\"code\":404}}}}"
                ));
            } else {
                yield Ok(StreamEvent::ContentDelta("Hi".into()));
            }
        })
    }
}

fn zdr() -> ProviderPreferences {
    ProviderPreferences {
        zdr: Some(true),
        data_collection: Some("deny".into()),
        ..Default::default()
    }
}

fn app(store: Store) -> Arc<App> {
    with_provider(store, Arc::new(Lists::default()))
}

fn with_provider(store: Store, provider: Arc<Lists>) -> Arc<App> {
    let default = "openrouter:vendor/default".parse().expect("a model name");
    let mut llm = AgentLlmConfig::new("openrouter:vendor/default".parse().expect("a model name"));
    llm.provider_preferences = Some(zdr());
    App::new(
        store,
        provider,
        llm,
        ServerTools::default(),
        ModelChoices::only(default),
    )
}

async fn user(app: &Arc<App>) -> Arc<User> {
    app.sign_in(&SecretKey::generate().public())
        .await
        .expect("signing in")
        .expect("admitted")
        .user
}

#[test]
fn model_ids_are_openrouter_ids() {
    let name = |id: &str| openrouter_model(id).map(|model| model.to_string());
    assert_eq!(
        name(" vendor/x ").ok().as_deref(),
        Some("openrouter:vendor/x")
    );
    assert_eq!(
        name("openrouter:vendor/x").ok().as_deref(),
        Some("openrouter:vendor/x")
    );

    for bad in ["", "model", "vendor/a b"] {
        assert!(name(bad).is_err(), "{bad:?}");
    }

    assert_eq!(
        TurnKind::try_from(ModelUse::Voice).ok(),
        Some(TurnKind::Voice)
    );
    assert!(TurnKind::try_from(ModelUse::Unknown).is_err());
}

#[tokio::test]
async fn the_owner_picks_listed_models_that_outlive_a_restart() {
    let db = TestDb::new().await.expect("a test database");
    let app = app(db.store().await.expect("a store"));
    let owner = user(&app).await;

    let models = app.owner_models(&owner).await.expect("models");
    assert!(models.can_change);
    assert_eq!(models.chat.model, "vendor/default");
    assert!(!models.chat.picked);

    let models = app
        .set_owner_model(&owner, ModelUse::Chat, Some("vendor/fast"))
        .await
        .expect("a listed model");
    assert_eq!(models.chat.model, "vendor/fast");
    assert_eq!(models.chat.default, "vendor/default");
    assert!(models.chat.picked && !models.voice.picked);
    assert_eq!(app.model_for(TurnKind::Chat).name(), "vendor/fast");

    let unlisted = app
        .set_owner_model(&owner, ModelUse::Voice, Some("vendor/gone"))
        .await;
    assert!(matches!(unlisted, Err(ApiError::BadRequest { .. })));
    assert!(app.owner_pick(TurnKind::Voice).is_none());

    // A restart reads the pick back.
    let again = self::app(db.store().await.expect("a store"));
    again.load_owner_models().await.expect("loading picks");
    assert_eq!(again.model_for(TurnKind::Chat).name(), "vendor/fast");

    let models = app
        .set_owner_model(&owner, ModelUse::Chat, None)
        .await
        .expect("back to the default");
    assert_eq!(models.chat.model, "vendor/default");
    assert!(!models.chat.picked);
}

#[tokio::test]
async fn an_account_that_does_not_own_the_server_cannot_pick() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let app = app(store.clone());
    let _owner = user(&app).await;
    // An account from before the server had one owner.
    let SignIn::Account { account, .. } = store
        .sign_in(&SecretKey::generate().public())
        .await
        .expect("an account")
    else {
        panic!("a new key is never revoked");
    };
    let someone = app.start_user(&account);

    let models = app.owner_models(&someone).await.expect("models");
    assert!(!models.can_change);
    let picked = app
        .set_owner_model(&someone, ModelUse::Chat, Some("vendor/fast"))
        .await;
    assert!(matches!(picked, Err(ApiError::Unauthorized {})));
}

#[test]
fn the_picker_lists_models_that_write_text_and_call_tools() {
    let listed = Lists::default();
    let listed = futures::executor::block_on(listed.list_models()).expect("a list");
    let choices = model_choices(&listed);
    let ids: Vec<&str> = choices.iter().map(|choice| choice.id.as_str()).collect();

    // The suggested one first, then the rest by name; no image model, none without tools
    // and no batch variant.
    assert_eq!(
        ids,
        [
            SUGGESTED[0].id,
            SUGGESTED[1].id,
            "vendor/private",
            "vendor/fast"
        ]
    );
    assert!(choices[0].suggested && choices[1].suggested && !choices[2].suggested);
    assert_eq!(choices[0].first_token_ms, Some(SUGGESTED[0].first_token_ms));
    assert_eq!(choices[2].first_token_ms, None);

    let fast = &choices[3];
    assert_eq!(fast.name, "Vendor: Zeta Fast");
    assert_eq!(fast.context_length, Some(128_000));
    assert_eq!(fast.input_price, Some(0.25));
    assert_eq!(fast.output_price, Some(1.0));
    assert!(fast.images && !fast.audio);
}

#[test]
fn a_failed_check_says_why_in_plain_words() {
    let model: Model = "openrouter:vendor/x".parse().expect("a model name");
    let said = |error: &str| probe_failure(&model, error);

    assert_eq!(
        said(
            r#"openrouter error: API error 404 Not Found: {"error":{"message":"No endpoints found matching your data policy (Zero data retention). Configure: https://openrouter.ai/settings/privacy","code":404}}"#
        ),
        "vendor/x does not work here: no endpoint matches the privacy settings: it needs a \
         provider that keeps no data and does not train on it."
    );
    assert!(
        said(r#"API error 404 Not Found: {"error":{"message":"No endpoints found for the request with quantization: fp8","code":404}}"#)
            .contains("fp8 precision or better")
    );
    assert!(
        said(r#"API error 400 Bad Request: {"error":{"message":"Model is busy.","code":400}}"#)
            .ends_with("OpenRouter said \"Model is busy\".")
    );
    assert!(said("openrouter error: API error 402 Payment Required: {}").contains("credits"));
}

#[tokio::test]
async fn picking_a_model_saves_without_probing_while_test_checks_routing() {
    let db = TestDb::new().await.expect("a test database");
    let provider = Arc::new(Lists::default());
    let app = with_provider(db.store().await.expect("a store"), provider.clone());
    let owner = user(&app).await;

    let choices = app.owner_model_choices().await;
    assert!(
        choices
            .models
            .iter()
            .any(|choice| choice.id == "openai/gpt-6.3-astra")
    );

    // Picking a listed model saves right away without calling the provider.
    app.set_owner_model(&owner, ModelUse::Chat, Some("vendor/private"))
        .await
        .expect("a listed model saves without probing");
    assert_eq!(app.model_for(TurnKind::Chat).name(), "vendor/private");
    assert!(provider.routed.lock().expect("the routing lock").is_empty());

    // Testing sends a one-token check with the server's private routing.
    let failed = app
        .test_owner_model(&owner, "vendor/private", None)
        .await
        .expect("a test");
    assert!(!failed.ok);
    assert!(
        failed
            .error
            .as_deref()
            .is_some_and(|message| message.contains("privacy settings")),
        "{:?}",
        failed.error
    );

    let ok = app
        .test_owner_model(&owner, "openai/gpt-6.3-astra", None)
        .await
        .expect("a test");
    assert!(ok.ok);

    let routed = provider.routed.lock().expect("the routing lock");
    assert_eq!(routed.len(), 2);
    assert!(
        routed
            .iter()
            .all(|routing| routing.as_ref().and_then(|routing| routing.zdr) == Some(true))
    );
}

#[tokio::test]
async fn the_owner_tests_a_model_and_hears_why_it_failed() {
    let db = TestDb::new().await.expect("a test database");
    let app = app(db.store().await.expect("a store"));
    let owner = user(&app).await;

    let fine = app
        .test_owner_model(&owner, "vendor/fast", None)
        .await
        .expect("a test");
    assert!(fine.ok && fine.error.is_none());
    assert!(fine.first_token_ms.is_some());

    let failed = app
        .test_owner_model(&owner, "vendor/private", None)
        .await
        .expect("a test");
    assert!(!failed.ok);
    assert!(
        failed
            .error
            .as_deref()
            .is_some_and(|error| error.contains("privacy settings"))
    );

    let other = app
        .sign_in(&SecretKey::generate().public())
        .await
        .expect("signing in");
    assert!(other.is_none(), "another key is not the owner's");
}

#[tokio::test]
async fn every_use_case_is_listed_and_the_background_pick_moves_only_memory_keeper() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let default = "openrouter:vendor/default".parse().expect("a model name");
    let mut llm = AgentLlmConfig::new("openrouter:vendor/default".parse().expect("a model name"));
    llm.provider_preferences = Some(zdr());
    let triage: flashmind::types::Model = "openrouter:vendor/triage".parse().unwrap();
    let app = App::new(
        store.clone(),
        Arc::new(Lists::default()),
        llm,
        ServerTools {
            background_models: vec![crate::app::BackgroundModel {
                label: "Event triage",
                job: ModelUse::EventTriage,
                model: triage,
                thinking: ReasoningLevel::Medium,
                tools: true,
            }],
            ..ServerTools::default()
        },
        ModelChoices::only(default),
    );
    let owner = user(&app).await;
    let uses = |listed: &RoutedModels| -> Vec<(ModelPurpose, String, String)> {
        listed
            .uses
            .iter()
            .map(|routed| (routed.purpose, routed.label.clone(), routed.model.clone()))
            .collect()
    };

    let before = app.routed_models(&owner).await.unwrap();
    let listed = uses(&before);
    assert_eq!(
        listed[0],
        (ModelPurpose::Chat, "Chat".into(), "vendor/default".into())
    );
    assert!(
        listed
            .iter()
            .any(|(purpose, ..)| *purpose == ModelPurpose::Live)
    );
    assert!(listed.contains(&(
        ModelPurpose::Background,
        "Event triage".into(),
        "vendor/triage".into()
    )));
    let search = before.uses.last().unwrap();
    assert_eq!(search.purpose, ModelPurpose::Embeddings);
    assert!(!search.tools);

    app.set_owner_model(&owner, ModelUse::Background, Some("vendor/fast"))
        .await
        .expect("the background pick");
    let after = app.routed_models(&owner).await.unwrap();
    let after_uses = uses(&after);
    assert!(after_uses.contains(&(
        ModelPurpose::Background,
        "Memory keeper".into(),
        "vendor/fast".into()
    )));
    assert!(after_uses.contains(&(
        ModelPurpose::Background,
        "Event triage".into(),
        "vendor/triage".into()
    )));
    let keeper = after
        .uses
        .iter()
        .find(|routed| routed.label == "Memory keeper")
        .unwrap();
    assert_eq!(keeper.name, "Vendor: Zeta Fast");
    assert_eq!(
        app.owner_models(&owner)
            .await
            .unwrap()
            .background
            .unwrap()
            .model,
        "vendor/fast"
    );

    // Routing is per model id, so the background model's leaves the chat's be.
    let mine = ProviderRouting {
        only: vec!["Fast".into()],
        ..Default::default()
    };
    let saved = app
        .set_provider_routing(&owner, Some("vendor/fast"), Some(mine.clone()))
        .await
        .unwrap();
    assert_eq!(
        (saved.model.as_str(), &saved.routing),
        ("vendor/fast", &mine)
    );
    assert!(!app.provider_routing(&owner, None).await.unwrap().saved);
    assert!(matches!(
        app.provider_routing(&owner, Some("../../keys")).await,
        Err(ApiError::BadRequest { .. })
    ));

    // The pick outlives a restart.
    let again = with_provider(store, Arc::new(Lists::default()));
    again.load_owner_models().await.unwrap();
    assert_eq!(again.model_for(TurnKind::Background).name(), "vendor/fast");
}

#[tokio::test]
async fn each_job_runs_on_its_own_pick_else_on_its_default() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let default: flashmind::types::Model = "openrouter:vendor/default".parse().unwrap();
    let triage: flashmind::types::Model = "openrouter:vendor/triage".parse().unwrap();
    let app = App::new(
        store.clone(),
        Arc::new(Lists::default()),
        AgentLlmConfig::new(default.clone()),
        ServerTools {
            background_models: vec![crate::app::BackgroundModel {
                label: "Event triage",
                job: ModelUse::EventTriage,
                model: triage,
                thinking: ReasoningLevel::Medium,
                tools: true,
            }],
            ..ServerTools::default()
        },
        ModelChoices::only(default),
    );
    let owner = user(&app).await;
    let job = |models: &OwnerModels, job: ModelUse| {
        models
            .jobs
            .iter()
            .find(|listed| listed.job == job)
            .cloned()
            .expect("the job is listed")
    };

    // Every job is listed, inherits its server default, and follows no other job.
    let before = app.owner_models(&owner).await.unwrap();
    assert_eq!(before.jobs.len(), TurnKind::ALL.len());
    let routines = job(&before, ModelUse::Routines);
    assert_eq!(routines.follows, None);
    assert!(!routines.setting.picked);
    assert_eq!(routines.setting.model, "vendor/default");
    assert_eq!(
        job(&before, ModelUse::EventTriage).setting.model,
        "vendor/triage"
    );
    assert_eq!(
        app.llm_for(TurnKind::Helpers).model.name(),
        DEFAULT_HELPERS_MODEL
    );

    // A job's own pick moves only that job.
    app.set_owner_model(&owner, ModelUse::SubAgents, Some("vendor/fast"))
        .await
        .expect("the sub-agents pick");
    assert_eq!(app.model_for(TurnKind::SubAgents).name(), "vendor/fast");
    assert_eq!(app.model_for(TurnKind::Chat).name(), "vendor/default");
    assert_eq!(app.model_for(TurnKind::Routines).name(), "vendor/default");

    // Picking Chat moves only Chat; unpicked jobs keep the server default.
    app.set_owner_model(&owner, ModelUse::Chat, Some(SUGGESTED[1].id))
        .await
        .expect("the chat pick");
    assert_eq!(app.model_for(TurnKind::Chat).name(), SUGGESTED[1].id);
    assert_eq!(app.model_for(TurnKind::Routines).name(), "vendor/default");
    assert_eq!(
        app.llm_for(TurnKind::Helpers).model.name(),
        DEFAULT_HELPERS_MODEL
    );
    assert_eq!(app.model_for(TurnKind::SubAgents).name(), "vendor/fast");
    let models = app.owner_models(&owner).await.unwrap();
    assert_eq!(
        job(&models, ModelUse::SubAgents).setting.default,
        "vendor/default"
    );

    // Picking Memory keeper leaves Event triage and Skill reviewer on their defaults.
    app.set_owner_model(&owner, ModelUse::Background, Some("vendor/fast"))
        .await
        .expect("the memory keeper pick");
    assert_eq!(app.model_for(TurnKind::EventTriage).name(), "vendor/triage");
    app.set_owner_model(&owner, ModelUse::EventTriage, Some(SUGGESTED[1].id))
        .await
        .expect("the triage pick");
    assert_eq!(app.model_for(TurnKind::EventTriage).name(), SUGGESTED[1].id);
    assert_ne!(app.model_for(TurnKind::SkillReviewer).name(), "vendor/fast");

    // The hosts list names every model a job runs on.
    let routed = app.routed_models(&owner).await.unwrap();
    let model_of = |label: &str| {
        routed
            .uses
            .iter()
            .find(|routed| routed.label == label)
            .map(|routed| routed.model.clone())
    };
    assert_eq!(model_of("Chat").as_deref(), Some(SUGGESTED[1].id));
    assert_eq!(model_of("Sub-agents").as_deref(), Some("vendor/fast"));
    assert_eq!(model_of("Event triage").as_deref(), Some(SUGGESTED[1].id));
    assert_eq!(
        model_of("Small helpers").as_deref(),
        Some(DEFAULT_HELPERS_MODEL)
    );

    // The picks outlive a restart, and going back to none restores the server default.
    let again = with_provider(store, Arc::new(Lists::default()));
    again.load_owner_models().await.unwrap();
    assert_eq!(again.model_for(TurnKind::SubAgents).name(), "vendor/fast");
    app.set_owner_model(&owner, ModelUse::SubAgents, None)
        .await
        .expect("dropping the pick");
    assert_eq!(app.model_for(TurnKind::SubAgents).name(), "vendor/default");
}

#[tokio::test]
async fn each_job_thinks_at_its_own_pick_else_at_its_default() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let default: flashmind::types::Model = "openrouter:vendor/default".parse().unwrap();
    let mut llm = AgentLlmConfig::new(default.clone());
    llm.reasoning = ReasoningLevel::Low;
    let app = App::new(
        store.clone(),
        Arc::new(Lists::default()),
        llm,
        ServerTools {
            background_models: vec![crate::app::BackgroundModel {
                label: "Event triage",
                job: ModelUse::EventTriage,
                model: default.clone(),
                thinking: ReasoningLevel::Medium,
                tools: true,
            }],
            ..ServerTools::default()
        },
        ModelChoices::only(default),
    );
    let owner = user(&app).await;
    let thinking = |models: &OwnerModels, job: ModelUse| {
        let listed = models.jobs.iter().find(|listed| listed.job == job).unwrap();
        (listed.setting.thinking, listed.setting.default_thinking)
    };

    // With no picks each job thinks as the config says.
    let before = app.owner_models(&owner).await.unwrap();
    assert_eq!(
        thinking(&before, ModelUse::Routines),
        (None, Some(ReasoningLevel::Low))
    );
    assert_eq!(
        thinking(&before, ModelUse::EventTriage),
        (None, Some(ReasoningLevel::Medium))
    );
    assert_eq!(app.thinking_pick(TurnKind::Routines), None);

    // Chat's pick moves only Chat; unpicked jobs keep their config default.
    app.set_job_thinking(&owner, ModelUse::Chat, Some(ReasoningLevel::High))
        .await
        .expect("the chat's level");
    app.set_job_thinking(&owner, ModelUse::Helpers, Some(ReasoningLevel::Off))
        .await
        .expect("the helpers' level");
    assert_eq!(app.thinking_for(TurnKind::Chat), ReasoningLevel::High);
    assert_eq!(app.thinking_for(TurnKind::Routines), ReasoningLevel::Low);
    assert_eq!(app.thinking_for(TurnKind::SubAgents), ReasoningLevel::Low);
    assert_eq!(
        app.llm_for(TurnKind::Helpers).reasoning,
        ReasoningLevel::Off
    );
    assert_eq!(
        app.thinking_for(TurnKind::EventTriage),
        ReasoningLevel::Medium
    );
    let after = app.owner_models(&owner).await.unwrap();
    assert_eq!(
        thinking(&after, ModelUse::Helpers),
        (Some(ReasoningLevel::Off), Some(ReasoningLevel::Low))
    );

    // The picks outlive a restart; going back to none restores the config default.
    let again = with_provider(store.clone(), Arc::new(Lists::default()));
    again.load_owner_models().await.unwrap();
    assert_eq!(again.thinking_for(TurnKind::Helpers), ReasoningLevel::Off);
    app.set_job_thinking(&owner, ModelUse::Helpers, None)
        .await
        .expect("dropping the level");
    assert_eq!(app.thinking_for(TurnKind::Helpers), ReasoningLevel::Low);

    // Only the owner picks.
    let SignIn::Account { account, .. } = store
        .sign_in(&SecretKey::generate().public())
        .await
        .expect("an account")
    else {
        panic!("a new key is never revoked");
    };
    let stranger = app.start_user(&account);
    assert!(matches!(
        app.set_job_thinking(&stranger, ModelUse::Chat, None).await,
        Err(ApiError::Unauthorized {})
    ));
}

#[test]
fn decision_model_ids_and_catalog_parse() {
    assert_eq!(
        openrouter_decision_model(" google/gemini-decision-2 ")
            .ok()
            .as_deref(),
        Some("google/gemini-decision-2")
    );
    assert_eq!(
        openrouter_decision_model("~typesafe/jev-latest")
            .ok()
            .as_deref(),
        Some("~typesafe/jev-latest")
    );
    assert_eq!(
        openrouter_decision_model("jev-1.16").ok().as_deref(),
        Some("jev-1.16")
    );

    for bad in ["", "invalid", "vendor/", "/model", "vendor/a b"] {
        assert!(openrouter_decision_model(bad).is_err(), "{bad:?}");
    }

    let body = r#"{"data":[
        {"id":"celeris/celeris-1.1-decision","name":"Celeris: Celeris 1.1","context_length":131072,"pricing":{"prompt":"0.000000004","completion":"0"}},
        {"id":"google/gemini-decision-2","name":"Google: Gemini Decision 2","context_length":262144,"architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0.0000001","completion":"0"}},
        {"id":"subquadratic/subq-snap-1.3","name":"Subquadratic: SubQ Snap 1.3","context_length":393216,"pricing":{"prompt":"0.00000002","completion":"0"}}
    ]}"#;
    let parsed = decision_choices_from_json(body).expect("catalog parses");
    let ids: Vec<&str> = parsed.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "google/gemini-decision-2",
            "subquadratic/subq-snap-1.3",
            "celeris/celeris-1.1-decision",
        ]
    );
    assert!(parsed[0].suggested);
    assert!(parsed[1].suggested);
    assert!(!parsed[2].suggested);
    assert_eq!(parsed[0].reasoning, Some(false));
    assert!(parsed[0].images);
    assert!((parsed[0].input_price.unwrap() - 0.1).abs() < 1e-9);
}

#[tokio::test]
async fn decision_model_defaults_to_gemini_and_can_be_changed_by_owner() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let make = |store: Store| {
        let default: Model = "openrouter:vendor/default".parse().unwrap();
        let decision = Arc::new(
            crate::agent::decision::DecisionTool::new("test-key".into()).expect("decision builds"),
        );
        App::new(
            store,
            Arc::new(Lists::default()),
            AgentLlmConfig::new(default.clone()),
            ServerTools {
                decision: Some(decision),
                ..ServerTools::default()
            },
            ModelChoices::only(default),
        )
    };

    let app = make(store.clone());
    let owner = user(&app).await;
    let before = app.owner_models(&owner).await.expect("owner models");
    let row = before
        .jobs
        .iter()
        .find(|job| job.job == ModelUse::Decisions)
        .expect("decisions row listed");
    assert_eq!(
        row.setting.model,
        crate::agent::decision::DEFAULT_DECISION_MODEL
    );
    assert_eq!(
        row.setting.default,
        crate::agent::decision::DEFAULT_DECISION_MODEL
    );
    assert!(!row.setting.picked);
    assert_eq!(row.setting.default_thinking, None);

    let after = app
        .set_owner_model(
            &owner,
            ModelUse::Decisions,
            Some("subquadratic/subq-snap-1.3"),
        )
        .await
        .expect("pick saves");
    let row = after
        .jobs
        .iter()
        .find(|job| job.job == ModelUse::Decisions)
        .unwrap();
    assert_eq!(row.setting.model, "subquadratic/subq-snap-1.3");
    assert!(row.setting.picked);
    assert_eq!(
        app.decision().unwrap().model(),
        "subquadratic/subq-snap-1.3"
    );

    // Thinking cannot be set on decision models.
    assert!(matches!(
        app.set_job_thinking(&owner, ModelUse::Decisions, Some(ReasoningLevel::Low))
            .await,
        Err(ApiError::BadRequest { .. })
    ));

    // Persists across restart, and clearing restores the default.
    let restarted = make(store);
    restarted.load_owner_models().await.expect("reload");
    assert_eq!(
        restarted.decision().unwrap().model(),
        "subquadratic/subq-snap-1.3"
    );

    let cleared = restarted
        .set_owner_model(&owner, ModelUse::Decisions, None)
        .await
        .expect("clear saves");
    let row = cleared
        .jobs
        .iter()
        .find(|job| job.job == ModelUse::Decisions)
        .unwrap();
    assert_eq!(
        row.setting.model,
        crate::agent::decision::DEFAULT_DECISION_MODEL
    );
    assert!(!row.setting.picked);
}
