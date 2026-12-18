use super::*;
use crate::{
    memory::memories,
    store::{TestDb, Validity},
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider,
    StreamEvent,
};

/// A model that always gives the same answer.
struct Answer(String);

/// `Answer` that keeps each request it was sent, as debug text.
struct Recorded {
    answer: Answer,
    requests: std::sync::Mutex<Vec<String>>,
}

#[async_trait]
impl LlmProvider for Recorded {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.requests.lock().unwrap().push(format!("{request:?}"));
        self.answer.complete(request)
    }
}

#[async_trait]
impl LlmProvider for Answer {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        let answer = self.0.clone();
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta(answer));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// A model that spends its first answer thinking, then gives `answer` with prose around it.
struct ThinksFirst {
    answer: String,
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl LlmProvider for ThinksFirst {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        let first = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
        let answer = format!("Here is the plan:\n```json\n{}\n```", self.answer);
        Box::pin(async_stream::stream! {
            if first {
                yield Ok(StreamEvent::ReasoningDelta("Thinking about the memories.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Length));
            } else {
                yield Ok(StreamEvent::ContentDelta(answer));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

fn llm() -> AgentLlmConfig {
    AgentLlmConfig::new("openai:test".parse().unwrap())
}

fn fact(content: &str) -> Fact<'_> {
    Fact {
        content,
        category: None,
        source: MemorySource::User {},
        valid: None,
        origin: None,
        scope: None,
        at: None,
        kind: None,
    }
}

#[tokio::test]
async fn memories_dedupe_within_a_user_and_stay_apart_across_users() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store.clone(), "alice");
    let bob = User::for_test(store, "bob");

    let first = alice.remember(fact("I live in Lisbon")).await.unwrap();
    assert!(!first.replaced);
    let again = alice.remember(fact("I live in Lisbon")).await.unwrap();
    assert!(again.replaced);
    assert_eq!(again.id, first.id);

    // The same words from another user are a new memory, not a replacement.
    let theirs = bob.remember(fact("I live in Lisbon")).await.unwrap();
    assert!(!theirs.replaced);
    assert_ne!(theirs.id, first.id);

    let found = alice
        .search_memories("Lisbon", None, None, 10)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, first.id);
    assert!(!bob.forget(&first.id).await.unwrap());
    assert_eq!(alice.list_memories().await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_same_words_in_two_scopes_are_two_memories() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store, "alice");
    let mac = Scope::Machine(iroh::SecretKey::generate().public());
    let server = Scope::Machine(iroh::SecretKey::generate().public());
    let on = |scope: &Scope| Fact {
        scope: Some(scope.clone()),
        ..fact("gh is signed in.")
    };
    let first = alice.remember(on(&mac)).await.unwrap();
    let other = alice.remember(on(&server)).await.unwrap();
    assert!(!other.replaced, "another machine's fact is its own");
    let again = alice.remember(on(&mac)).await.unwrap();
    assert!(again.replaced);
    assert_eq!(again.id, first.id);
    let about_user = alice.remember(fact("gh is signed in.")).await.unwrap();
    assert!(!about_user.replaced);

    let found = alice
        .search_memories("gh signed in", None, Some(&mac), 10)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, first.id);
    let found = alice
        .search_memories("gh signed in", None, Some(&Scope::User), 10)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, about_user.id);
    let all = alice
        .search_memories("gh signed in", None, None, 10)
        .await
        .unwrap();
    assert_eq!(all.len(), 3);

    let mut rows = alice.memory_rows().await.unwrap();
    // Only memories about the user make the profile, even when core.
    for row in &mut rows {
        row.core = true;
    }

    assert_eq!(
        memories::profile_facts(&rows, alice.today().await),
        ["gh is signed in."]
    );
}

// Under the word embedder these two score above `DUPLICATE`.
const AT_ACME: &str =
    "Works remotely for Acme building mobile apps with the design team from Lisbon every week.";
const MOVED: &str =
    "Works remotely for Acme building mobile apps with the design team from Porto every week.";

#[tokio::test]
async fn automatic_recall_uses_cosine_threshold_and_current_owned_memories() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store.clone(), "alice");
    let bob = User::for_test(store, "bob");
    let today = alice.today().await;
    let high = alice
        .store
        .add_memory(&alice.key, fact("alpha bravo echo golf"))
        .await
        .unwrap();
    alice
        .store
        .add_memory(&alice.key, fact("alpha bravo golf charlie"))
        .await
        .unwrap();
    alice
        .store
        .add_memory(
            &alice.key,
            Fact {
                valid: Some(Validity {
                    from: Some(today.succ_opt().unwrap()),
                    until: None,
                }),
                ..fact("alpha bravo echo foxtrot")
            },
        )
        .await
        .unwrap();
    alice
        .store
        .add_memory(
            &alice.key,
            Fact {
                valid: Some(Validity {
                    from: None,
                    until: Some(today.pred_opt().unwrap()),
                }),
                ..fact("alpha bravo echo foxtrot")
            },
        )
        .await
        .unwrap();
    bob.store
        .add_memory(&bob.key, fact("alpha bravo echo foxtrot"))
        .await
        .unwrap();
    let found = alice
        .prompt_memories("alpha bravo echo foxtrot", None)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row.id, high);
    assert!(alice.prompt_memories("  ", None).await.unwrap().is_empty());
}

#[tokio::test]
async fn curation_splits_a_memory_and_preserves_its_metadata() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let scope = Scope::project("example").unwrap();
    let origin = Origin {
        reference: "session-1".into(),
        quote: Some("two facts".into()),
    };
    let id = alice
        .remember(Fact {
            content: "The project uses Rust and runs on Linux.",
            category: Some("work"),
            source: MemorySource::Learned {},
            valid: None,
            origin: Some(origin.clone()),
            scope: Some(scope.clone()),
            at: None,
            kind: None,
        })
        .await
        .unwrap()
        .id;
    let answer = Answer(format!(
        r#"{{"ops":[{{"op":"forget","id":"{id}"}},{{"op":"split","id":"{id}","contents":["The project uses Rust.","The project runs on Linux."]}}]}}"#
    ));
    let llm = llm();
    let generator = Generator {
        provider: &answer,
        llm: &llm,
        user: "alice",
        reasoning: flashmind::types::ReasoningLevel::Low,
    };
    alice.split_existing_memories(generator).await.unwrap();
    let rows = alice.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 2);

    for content in ["The project uses Rust.", "The project runs on Linux."] {
        let row = rows.iter().find(|row| row.content == content).unwrap();
        assert_eq!(
            row.origin.as_ref().map(|origin| origin.reference.as_str()),
            Some(origin.reference.as_str())
        );
        assert!(
            row.origin
                .as_ref()
                .is_some_and(|origin| origin.quote.is_none())
        );
        assert_eq!(row.scope, scope);
        assert_eq!(row.category, "work");
        assert_eq!(row.source, MemorySource::Learned {});
    }

    assert!(alice.memory_history(&id).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_replaced_memory_is_kept_as_hidden_history() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store, "alice");
    let first = alice.remember(fact(AT_ACME)).await.unwrap();
    let again = alice.remember(fact(AT_ACME)).await.unwrap();
    assert!(again.replaced);
    assert!(
        alice.memory_history(&first.id).await.unwrap().is_empty(),
        "the same words change nothing to keep"
    );
    assert!(alice.replace_memory(&first.id, fact(MOVED)).await.unwrap());

    let history = alice.memory_history(&first.id).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].row.content, AT_ACME);
    assert!(!history[0].superseded_at.is_empty());

    // Recall, the Memories screen and the profile see only the current one.
    let found = alice
        .search_memories("Acme Lisbon design team", None, None, 10)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].content, MOVED);
    assert_eq!(alice.list_memories().await.unwrap().len(), 1);
    let mut rows = alice.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 1);
    rows[0].core = true;
    assert_eq!(memories::profile_facts(&rows, alice.today().await), [MOVED]);
    // Another user cannot read it.
    let bob = User::for_test(alice.store.clone(), "bob");
    assert!(bob.memory_history(&first.id).await.unwrap().is_empty());

    // Forgetting a memory forgets its history.
    assert!(alice.forget(&first.id).await.unwrap());
    assert!(alice.memory_history(&first.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn curation_merges_within_one_scope_and_keeps_what_it_replaced() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store, "alice");
    let mac = Scope::Machine(iroh::SecretKey::generate().public());
    let on = |content| Fact {
        scope: Some(mac.clone()),
        ..fact(content)
    };
    let docker = alice.remember(on("Has Docker.")).await.unwrap().id;
    let compose = alice.remember(on("Runs Compose stacks.")).await.unwrap().id;
    let mine = alice.remember(fact("Lives in Lisbon.")).await.unwrap().id;

    for _ in 0..3 {
        alice
            .store
            .note_signal(&alice.key, &mac, Signal::Close)
            .await
            .unwrap();
    }

    let needs = alice.curation_needs().await.unwrap();
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].scope, mac);

    // The answer's user memory and profile do not belong to a machine's curation.
    let answer = Answer(format!(
        r#"{{"ops":[{{"op":"merge","ids":["{docker}","{compose}"],"content":"Runs Compose stacks on Docker."}},
        {{"op":"forget","id":"{mine}"}}],"core":["{docker}","{mine}"]}}"#
    ));
    let llm = llm();
    let generator = Generator {
        provider: &answer,
        llm: &llm,
        user: "alice",
        reasoning: flashmind::types::ReasoningLevel::Low,
    };
    alice.curate_if_needed(generator).await;

    let rows = alice.memory_rows().await.unwrap();
    let contents: Vec<&str> = rows.iter().map(|row| row.content.as_str()).collect();
    assert_eq!(rows.len(), 2, "{contents:?}");
    let merged = rows.iter().find(|row| row.scope == mac).unwrap();
    assert_eq!(merged.content, "Runs Compose stacks on Docker.");
    assert!(!merged.core);
    let user_row = rows.iter().find(|row| row.scope == Scope::User).unwrap();
    assert_eq!(user_row.id, mine);
    assert!(!user_row.core);

    let mut was: Vec<String> = alice
        .memory_history(&merged.id)
        .await
        .unwrap()
        .into_iter()
        .map(|old| old.row.content)
        .collect();
    was.sort();
    assert_eq!(was, ["Has Docker.", "Runs Compose stacks."]);
    let dropped = if merged.id == docker {
        &compose
    } else {
        &docker
    };
    assert!(
        !alice.forget(dropped).await.unwrap(),
        "merged away, not a memory"
    );

    // Curated: the signals are cleared and the size recorded.
    let states = alice.store.curation_states(&alice.key).await.unwrap();
    assert_eq!(states[&mac].close, 0);
    assert_eq!(states[&mac].size, 1);
    assert!(states[&mac].curated_at.is_some());
    assert!(alice.curation_needs().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_memory_names_its_chat_while_the_chat_is_kept() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store.clone(), "alice");
    let (kept, deleted) = (
        crate::store::test_chat("kept"),
        crate::store::test_chat("deleted"),
    );
    for chat in [kept, deleted] {
        crate::store::test_turn(
            &store,
            &alice.key,
            chat,
            "Does Ducat have contracts?",
            1_000,
        )
        .await
        .unwrap();
    }
    let from = |content, source, reference: String| Fact {
        source,
        origin: Some(Origin {
            reference,
            quote: None,
        }),
        ..fact(content)
    };
    alice
        .remember(from(
            "Asked about Ducat.",
            MemorySource::Learned {},
            kept.to_string(),
        ))
        .await
        .unwrap();
    alice
        .remember(from(
            "Told Thingy about Lisbon.",
            MemorySource::User {},
            deleted.to_string(),
        ))
        .await
        .unwrap();
    alice
        .remember(from(
            "Booked a flight.",
            MemorySource::Email {},
            "18c2f1".to_owned(),
        ))
        .await
        .unwrap();
    alice.remember(fact("Likes tea.")).await.unwrap();
    assert!(alice.delete_session(deleted).await.unwrap());

    let listed = alice.list_memories().await.unwrap();
    let get = |content: &str| listed.iter().find(|m| m.content == content).unwrap();
    assert_eq!(get("Asked about Ducat.").chat, Some(kept));
    assert!(!get("Asked about Ducat.").chat_deleted);
    assert_eq!(get("Told Thingy about Lisbon.").chat, None);
    assert!(get("Told Thingy about Lisbon.").chat_deleted);
    for content in ["Booked a flight.", "Likes tea."] {
        assert_eq!(get(content).chat, None);
        assert!(!get(content).chat_deleted);
    }

    // Another user never sees Alice's chat through a memory.
    let bob = User::for_test(store, "bob");
    bob.remember(from("Copied.", MemorySource::Learned {}, kept.to_string()))
        .await
        .unwrap();
    let copied = bob.list_memories().await.unwrap();
    assert_eq!(copied[0].chat, None);
    assert!(copied[0].chat_deleted);
}

#[tokio::test]
async fn mail_does_not_store_what_a_memory_already_says() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let home = alice
        .remember(Fact {
            source: MemorySource::Email {},
            ..fact("Lives at 4 Elm Street, Oslo.")
        })
        .await
        .unwrap()
        .id;
    let ops = memories::parse_learn_ops(
        r#"{"ops":[
        {"op":"add","content":"Lives in Oslo at Elm Street 4."},
        {"op":"add","content":"Has a cat named Tom."}]}"#,
    )
    .unwrap();

    let learned = alice
        .apply_all(&[], ops, MemorySource::Email {}, "mail-1", &|_| None)
        .await;
    let stored: Vec<&str> = learned.iter().map(|l| l.content.as_str()).collect();
    assert_eq!(stored, ["Has a cat named Tom."]);
    let rows = alice.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.id == home));
}

#[tokio::test]
async fn tidying_merges_duplicates_keeping_history_and_picks_the_profile_once() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let place = |content| Fact {
        category: Some("place"),
        source: MemorySource::Email {},
        ..fact(content)
    };
    let first = alice
        .store
        .add_memory(&alice.key, place("Lives at 4 Elm Street, Oslo."))
        .await
        .unwrap();
    let second = alice
        .store
        .add_memory(&alice.key, place("Lives in Oslo at Elm Street 4."))
        .await
        .unwrap();
    let identity = |content| Fact {
        category: Some("identity"),
        ..fact(content)
    };
    let name = alice
        .store
        .add_memory(&alice.key, identity("Is called Sam."))
        .await
        .unwrap();
    let away = alice
        .store
        .add_memory(
            &alice.key,
            Fact {
                source: MemorySource::Learned {},
                ..identity("Is not in Europe.")
            },
        )
        .await
        .unwrap();
    alice.store.set_core(&alice.key, &away, true).await.unwrap();
    let today = alice.today().await;
    let stay = alice
        .store
        .add_memory(
            &alice.key,
            Fact {
                category: Some("plan"),
                valid: Some(Validity {
                    from: today.pred_opt(),
                    until: today.checked_add_days(chrono::Days::new(10)),
                }),
                ..fact("Is in Rome for the holidays.")
            },
        )
        .await
        .unwrap();
    let recorded = Recorded {
        answer: Answer(format!(
            r#"{{"ops":[{{"op":"merge","ids":["{first}","{second}"],"content":"Lives at 4 Elm Street, Oslo."}},
            {{"op":"supersede","id":"{away}","by":"{stay}"}}],
            "core":["{name}"]}}"#
        )),
        requests: Default::default(),
    };
    let llm = llm();
    let generator = Generator {
        provider: &recorded,
        llm: &llm,
        user: "alice",
        reasoning: flashmind::types::ReasoningLevel::Low,
    };

    alice.tidy_memories(generator).await.unwrap();

    // The stay that holds now is read beside the identity memories it may overrule.
    let requests = recorded.requests.lock().unwrap().clone();
    assert!(
        requests
            .iter()
            .any(|request| request.contains("leaves the profile alone")
                && request.contains(&away)
                && request.contains(&stay)),
        "{requests:?}"
    );
    assert!(
        !alice.forget(&away).await.unwrap(),
        "superseded by the stay"
    );
    assert_eq!(
        alice.memory_history(&stay).await.unwrap()[0].row.content,
        "Is not in Europe."
    );

    let rows = alice.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 3);
    let home = rows.iter().find(|row| row.category == "place").unwrap();
    assert_eq!(home.content, "Lives at 4 Elm Street, Oslo.");
    assert!(!home.core);
    assert!(rows.iter().any(|row| row.id == name && row.core));
    let was: Vec<String> = alice
        .memory_history(&home.id)
        .await
        .unwrap()
        .into_iter()
        .map(|old| old.row.content)
        .collect();
    assert_eq!(home.id, first);
    assert_eq!(was, ["Lives in Oslo at Elm Street 4."]);
}

#[tokio::test]
async fn tidying_asks_again_when_the_answer_is_only_thinking() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let place = |content| Fact {
        category: Some("place"),
        ..fact(content)
    };
    let first = alice
        .store
        .add_memory(&alice.key, place("Lives at 4 Elm Street, Oslo."))
        .await
        .unwrap();
    let second = alice
        .store
        .add_memory(&alice.key, place("Lives in Oslo at Elm Street 4."))
        .await
        .unwrap();
    let thinks = ThinksFirst {
        answer: format!(
            r#"{{"ops":[{{"op":"merge","ids":["{first}","{second}"],"content":"Lives at 4 Elm Street, Oslo."}}]}}"#
        ),
        calls: Default::default(),
    };
    let llm = llm();
    let generator = Generator {
        provider: &thinks,
        llm: &llm,
        user: "alice",
        reasoning: flashmind::types::ReasoningLevel::Off,
    };

    alice.tidy_memories(generator).await.unwrap();

    let rows = alice.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, first);
    // The tidy batch, its retry, then the profile pass.
    assert_eq!(thinks.calls.load(std::sync::atomic::Ordering::SeqCst), 3);
}
