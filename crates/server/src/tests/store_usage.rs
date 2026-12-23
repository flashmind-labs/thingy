use super::*;
use crate::{
    account::user::UserKey,
    protocol::Run,
    store::{CreateRun, RunStatus, TestDb, test_chat},
};
use flashmind::types::TokenUsage;

fn call(prompt: u32, cached: u32, completion: u32, cost: f64, charge: &Charge) -> CallUsage {
    CallUsage {
        model: "openrouter:vendor/model".to_owned(),
        tokens: TokenUsage {
            prompt_tokens: prompt,
            completion_tokens: completion,
            total_tokens: prompt + completion,
            cache_read_tokens: cached,
            ..Default::default()
        },
        cost,
        charge: Some(charge.clone()),
        job: None,
        agent: None,
    }
}

async fn run(store: &Store, user: &UserKey, chat: Uuid, request: &str) -> Run {
    let CreateRun::Created(run) = store
        .create_run(user, chat, request, "hello")
        .await
        .expect("the run is created")
    else {
        panic!("the run was not created");
    };
    run
}

async fn add(store: &Store, charge: &Charge, call: CallUsage) {
    store
        .add_chat_usage("alice", charge, &call)
        .await
        .expect("the usage is saved");
}

#[tokio::test]
async fn a_chat_sums_its_turns_keeps_upkeep_apart_and_knows_its_last_turn() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("usage");

    assert_eq!(
        store.chat_usage(chat).await.unwrap(),
        ChatUsage {
            turns: None,
            background: None,
            last_turn: None,
            served_by: Vec::new(),
            background_served_by: Vec::new(),
        }
    );

    let first_run = run(&store, &alice, chat, "req-1").await;
    let first = Charge::turn(chat, &first_run.id);
    add(&store, &first, call(1000, 200, 50, 0.01, &first)).await;
    add(&store, &first, call(1500, 1000, 70, 0.02, &first)).await;
    let upkeep = Charge::background(chat);
    add(&store, &upkeep, call(4000, 0, 300, 0.004, &upkeep)).await;
    // A turn takes some time; the later one is the last.
    sqlx::query("UPDATE chat_usage SET created_at = created_at - interval '1 minute'")
        .execute(store.pool())
        .await
        .unwrap();
    store
        .finish(&alice, &first_run, None, RunStatus::Completed)
        .await
        .unwrap();
    let second = Charge::turn(chat, &run(&store, &alice, chat, "req-2").await.id);
    let mut reasoned = call(3000, 2500, 40, 0.005, &second);
    reasoned.tokens.reasoning_tokens = 25;
    add(&store, &second, reasoned).await;

    let usage = store.chat_usage(chat).await.unwrap();
    let turns = usage.turns.expect("the turns are counted");
    assert_eq!(turns.calls, 3);
    assert_eq!(turns.input_tokens, 5500);
    assert_eq!(turns.cached_tokens, 3700);
    assert_eq!(turns.output_tokens, 160);
    // Only the call that reasoned reported any.
    assert_eq!(turns.reasoning_tokens, Some(25));
    assert!((turns.cost - 0.035).abs() < 1e-9);

    let background = usage.background.expect("the upkeep is counted");
    assert_eq!((background.calls, background.input_tokens), (1, 4000));
    assert_eq!(background.reasoning_tokens, None);

    let last = usage.last_turn.expect("the last turn is counted");
    assert_eq!(
        (last.calls, last.input_tokens, last.output_tokens),
        (1, 3000, 40)
    );

    // Another chat sees none of it, and a deleted chat takes its usage along.
    assert_eq!(
        store.chat_usage(test_chat("other")).await.unwrap().turns,
        None
    );
    assert!(store.delete_session(&alice, chat).await.unwrap());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM chat_usage")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
}
