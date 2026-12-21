use super::*;
use crate::store::WORDS;
use crate::{
    memory::memories,
    store::{MemoryKind, TestDb, Validity},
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
        refs: Vec::new(),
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

/// Recall of `message` alone in a new chat that was never compacted.
fn recall(message: &str) -> Recall<'_> {
    Recall {
        message,
        with_context: message,
        span: None,
        chat: Uuid::new_v4(),
        compacted: None,
    }
}

/// `fact` learned in `chat` as a memory of `kind`.
fn learned<'a>(content: &'a str, chat: Uuid, kind: MemoryKind) -> Fact<'a> {
    Fact {
        source: MemorySource::Learned {},
        origin: Some(Origin {
            reference: chat.to_string(),
            quote: None,
        }),
        kind: Some(kind),
        ..fact(content)
    }
}

/// The cosine similarity a store score stands for.
fn cosine(score: f32) -> f32 {
    1.0 - 2.0 * (1.0 - score).powi(2)
}

#[tokio::test]
async fn automatic_recall_keeps_current_owned_memories_above_the_floor() {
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
    let low = alice
        .store
        .add_memory(&alice.key, fact("alpha bravo golf charlie"))
        .await
        .unwrap();
    // One shared word in four: below the floor.
    alice
        .store
        .add_memory(&alice.key, fact("alpha zulu yankee xray"))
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
        .prompt_memories(&recall("alpha bravo echo foxtrot"))
        .await
        .unwrap();
    let ids: Vec<&str> = found.iter().map(|found| found.row.id.as_str()).collect();
    assert_eq!(ids, [high.as_str(), low.as_str()]);
    assert!(
        alice
            .prompt_memories(&recall("  "))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_fact_from_another_chat_is_recalled_at_a_realistic_low_cosine() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let id = alice
        .store
        .add_memory(
            &alice.key,
            learned(
                "Marta keeps bees near Girona.",
                Uuid::new_v4(),
                MemoryKind::Fact,
            ),
        )
        .await
        .unwrap();
    let found = alice
        .prompt_memories(&recall("Should Marta's bees get winter feed?"))
        .await
        .unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row.id, id);
    // Found by meaning: well under the old 0.7 cut, over the floor.
    let similarity = cosine(found[0].score);
    assert!((0.35..0.7).contains(&similarity), "{similarity}");
    assert!(similarity > WORDS.thresholds.recall + 0.001, "{similarity}");

    // A short follow-up finds it through the turn before it.
    let follow_up = Recall {
        with_context: "and in December?\nDo Marta's bees need feed?",
        ..recall("and in December?")
    };
    let found = alice.prompt_memories(&follow_up).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row.id, id);
    assert!(
        alice
            .prompt_memories(&recall("and in December?"))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn memories_from_a_named_span_are_capped_and_need_a_question_about_the_past() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let other = Uuid::new_v4();
    let hour_ago = Utc::now() - chrono::Duration::hours(1);

    for content in [
        "Thingy archived invoice 101 for Kappa.",
        "Thingy renamed the Lambda folder.",
        "Thingy booked a haircut with Omicron.",
        "Thingy paid the Sigma plumber.",
        "Thingy muted the Tau group.",
    ] {
        alice
            .store
            .add_memory(
                &alice.key,
                Fact {
                    at: Some(hour_ago),
                    ..learned(content, other, MemoryKind::Action)
                },
            )
            .await
            .unwrap();
    }

    let span = Some((
        Utc::now() - chrono::Duration::days(1),
        Utc::now() + chrono::Duration::hours(1),
    ));
    let summarize = Recall {
        span,
        ..recall("summarize msgs from today")
    };
    assert!(alice.prompt_memories(&summarize).await.unwrap().is_empty());

    let asked = Recall {
        span,
        ..recall("what did we do today?")
    };
    let found = alice.prompt_memories(&asked).await.unwrap();
    assert_eq!(found.len(), 3);
    assert!(
        found
            .iter()
            .all(|found| found.row.kind == MemoryKind::Action)
    );
}

#[tokio::test]
async fn logs_stay_out_of_automatic_recall_but_the_memory_tool_finds_them() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let chat = Uuid::new_v4();
    let log = alice
        .store
        .add_memory(
            &alice.key,
            learned(
                "Thingy moved the Zephyr invoices to Archive.",
                chat,
                MemoryKind::Action,
            ),
        )
        .await
        .unwrap();
    alice
        .store
        .add_memory(
            &alice.key,
            learned(
                "Thingy trashed the Zephyr newsletters.",
                chat,
                MemoryKind::Action,
            ),
        )
        .await
        .unwrap();

    assert!(
        alice
            .prompt_memories(&recall("Zephyr invoices"))
            .await
            .unwrap()
            .is_empty()
    );
    let tool = alice
        .search_memories("Zephyr invoices", None, None, 10)
        .await
        .unwrap();
    assert!(tool.iter().any(|hit| hit.id == log));

    // Once the chat is over, the task's log becomes one summary that recall finds.
    let counted = alice
        .merge_logs(Merge::DryRun, std::time::Duration::ZERO, None)
        .await
        .unwrap();
    assert_eq!(
        counted,
        Merged {
            clusters: 1,
            logs: 2,
            summaries: 0
        }
    );
    let answer = Answer("2026-03-14: Thingy tidied the Zephyr invoices and newsletters.".into());
    let llm = llm();
    let generator = Generator {
        provider: &answer,
        llm: &llm,
        user: "alice",
        reasoning: flashmind::types::ReasoningLevel::Low,
    };
    // A chat still going is left alone.
    let busy = alice
        .merge_logs(
            Merge::Apply(generator),
            std::time::Duration::from_secs(3600),
            None,
        )
        .await
        .unwrap();
    assert_eq!(busy, Merged::default());
    let merged = alice
        .merge_logs(Merge::Apply(generator), std::time::Duration::ZERO, None)
        .await
        .unwrap();
    assert_eq!(merged.summaries, 1);

    let rows = alice.memory_rows().await.unwrap();
    let summary = rows
        .iter()
        .find(|row| row.kind == MemoryKind::Summary)
        .unwrap();
    assert!(
        rows.iter()
            .filter(|row| row.kind == MemoryKind::Action)
            .all(|row| row.merged_into.as_deref() == Some(summary.id.as_str()))
    );
    let found = alice
        .prompt_memories(&recall("Zephyr invoices"))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row.id, summary.id);
    assert_eq!(
        alice
            .merge_logs(Merge::DryRun, std::time::Duration::ZERO, None)
            .await
            .unwrap(),
        Merged::default()
    );
}

#[tokio::test]
async fn keyword_search_finds_an_exact_name_the_vector_misses() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let id = alice
        .store
        .add_memory(
            &alice.key,
            fact("Kestrel Analytics invoices are due monthly on the first business day."),
        )
        .await
        .unwrap();
    // Shares only a stop word with the message.
    alice
        .store
        .add_memory(&alice.key, fact("Notes about the weekly plan."))
        .await
        .unwrap();
    let message = "what about Kestrel";
    let by_meaning = alice
        .store
        .similar_memories(&alice.key, message, Cut::Recall, 10)
        .await
        .unwrap();
    assert!(by_meaning.is_empty());

    let found = alice.prompt_memories(&recall(message)).await.unwrap();
    let ids: Vec<&str> = found.iter().map(|found| found.row.id.as_str()).collect();
    assert_eq!(ids, [id.as_str()]);
}

#[tokio::test]
async fn what_the_chat_still_shows_is_not_recalled_again() {
    let db = TestDb::new().await.unwrap();
    let alice = User::for_test(db.store().await.unwrap(), "alice");
    let chat = Uuid::new_v4();
    let id = alice
        .store
        .add_memory(
            &alice.key,
            learned("Marta keeps bees near Girona.", chat, MemoryKind::Fact),
        )
        .await
        .unwrap();
    let message = "Should Marta's bees get winter feed?";
    let here = Recall {
        chat,
        ..recall(message)
    };
    assert!(alice.prompt_memories(&here).await.unwrap().is_empty());

    // Learned before the last compaction, the chat no longer shows it.
    let compacted = Recall {
        compacted: Some(Utc::now() + chrono::Duration::minutes(1)),
        ..here
    };
    let found = alice.prompt_memories(&compacted).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row.id, id);

    let elsewhere = alice.prompt_memories(&recall(message)).await.unwrap();
    assert_eq!(elsewhere.len(), 1);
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
            refs: Vec::new(),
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
        .apply_all(&[], ops, MemorySource::Email {}, "mail-1", &[], &|_| None)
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

use serde_json::{Value, json};

struct IndexAgent(Vec<(&'static str, Value)>);

#[async_trait]
impl LlmProvider for IndexAgent {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        assert!(matches!(request.tools.len(), 3 | 4));
        assert!(request.tools.iter().all(|tool| matches!(
            tool.name.as_str(),
            "set_observation" | "set_relation" | "skip_memory" | "search_related_memories"
        )));
        let turn = request
            .messages
            .iter()
            .filter(|m| m.role == flashmind::types::Role::Tool)
            .count();
        let Some((name, args)) = self.0.get(turn).cloned() else {
            return Answer("Finished.".into()).complete(request);
        };

        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ToolCallStart { index:0, id:Uuid::new_v4().to_string(),name:name.into() });
            yield Ok(StreamEvent::ToolCallDelta {index:0, arguments:args.to_string()});
            yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
        })
    }
}

async fn index(user: &User, calls: Vec<(&'static str, Value)>) -> Result<usize> {
    user.index_observations(index_app(user, calls).await.as_ref())
        .await
}

async fn index_app(
    user: &User,
    calls: Vec<(&'static str, Value)>,
) -> std::sync::Arc<crate::app::App> {
    use crate::{
        agent::models::ModelChoices,
        app::{App, ServerTools},
    };
    let provider = std::sync::Arc::new(IndexAgent(calls));
    let choices = ModelChoices::resolve(provider.as_ref(), llm().model, Vec::new()).await;
    App::new(
        user.store.clone(),
        provider,
        llm(),
        ServerTools::default(),
        choices,
    )
}

fn sibling(id: &str) -> (&'static str, Value) {
    (
        "set_observation",
        json!({"id":id,"subject":{"id":-1,"kind":"person","name":"Ana"},"predicate":"sibling"}),
    )
}

fn employer(id: &str, person: i32) -> (&'static str, Value) {
    (
        "set_relation",
        json!({"id":id,"subject":{"id":person,"kind":"person","name":"Ana"},"predicate":"employer","object":{"id":-1,"kind":"organization","name":"Acme"}}),
    )
}

#[tokio::test]
async fn observations_enrich_recall_and_follow_two_links_until_a_fact_changes() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let sister = user.add_memory(fact("Ana sister")).await.unwrap();
    assert!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(index(&user, vec![]).await.unwrap(), 0);
    let invalid = (
        "set_observation",
        json!({"id":sister,"predicate":"x".repeat(121)}),
    );
    assert_eq!(
        index(&user, vec![invalid, sibling(&sister)]).await.unwrap(),
        1
    );
    assert_eq!(index(&user, vec![]).await.unwrap(), 0);

    let job = user.add_memory(fact("Ana works at Acme")).await.unwrap();
    assert_eq!(index(&user, vec![employer(&job, 1)]).await.unwrap(), 1);
    let hours = user.add_memory(fact("Acme closes weekends")).await.unwrap();
    let schedule = (
        "set_observation",
        json!({"id":hours,"subject":{"id":2,"kind":"organization","name":"Acme"},"predicate":"schedule"}),
    );
    assert_eq!(index(&user, vec![schedule]).await.unwrap(), 1);
    let found = user.prompt_memories(&recall("sibling")).await.unwrap();
    assert_eq!(
        found.iter().map(|hit| &hit.row.id).collect::<Vec<_>>(),
        [&sister, &job, &hours]
    );
    assert_eq!(found[0].row.content, "Ana sister");

    user.set_embedding_model(Some(crate::store::WORDS_32.id))
        .await
        .unwrap();
    while user.move_memories(10).await.unwrap() != Moved::Done {}
    assert_eq!(index(&user, vec![]).await.unwrap(), 3);
    assert_eq!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .len(),
        3
    );

    user.edit_memory(&job, "Retired").await.unwrap();
    assert_eq!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(user.forget(&sister).await.unwrap());
    assert!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn observations_reject_unknown_references_and_keep_namesakes_separate() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let other = User::for_test(store, "bob");
    let sister = user.add_memory(fact("Ana sister")).await.unwrap();
    assert_eq!(index(&user, vec![sibling(&sister)]).await.unwrap(), 1);
    let theirs = other.add_memory(fact("Ana works at Acme")).await.unwrap();
    assert_eq!(index(&other, vec![employer(&theirs, 1)]).await.unwrap(), 0);
    assert!(
        other
            .prompt_memories(&recall("employer"))
            .await
            .unwrap()
            .is_empty()
    );

    let job = user
        .add_memory(Fact {
            scope: Some(Scope::project("demo").unwrap()),
            ..fact("Ana works at Acme")
        })
        .await
        .unwrap();
    index(&user, vec![employer(&job, 1)]).await.unwrap();
    assert!(
        user.prompt_memories(&recall("employer"))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        index(&user, vec![("skip_memory", json!({"id":job}))])
            .await
            .unwrap(),
        1
    );
    let different = user.add_memory(fact("Ana works at Acme")).await.unwrap();
    assert_eq!(
        index(&user, vec![employer(&different, -2)]).await.unwrap(),
        1
    );
    assert_eq!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn observations_do_not_follow_expired_or_echoed_links() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let sister = user.add_memory(fact("Ana sister")).await.unwrap();
    index(&user, vec![sibling(&sister)]).await.unwrap();
    let chat = Uuid::new_v4();
    let job = user
        .add_memory(learned("Ana works at Acme", chat, MemoryKind::Fact))
        .await
        .unwrap();
    index(&user, vec![employer(&job, 1)]).await.unwrap();
    let here = Recall {
        chat,
        ..recall("sibling")
    };
    assert_eq!(user.prompt_memories(&here).await.unwrap().len(), 1);
    assert_eq!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .len(),
        2
    );

    let yesterday = user.today().await.pred_opt().unwrap();
    user.update_memory(
        &job,
        Fact {
            valid: Some(Validity {
                from: None,
                until: Some(yesterday),
            }),
            ..fact("Ana works at Acme")
        },
    )
    .await
    .unwrap();
    assert_eq!(index(&user, vec![employer(&job, 1)]).await.unwrap(), 1);
    assert_eq!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn graph_edits_respect_ownership_scope_and_original_facts() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let other = User::for_test(store, "bob");
    let id = user.add_memory(fact("Ana sister")).await.unwrap();
    index(&user, vec![sibling(&id)]).await.unwrap();
    let one = user
        .memory_graph()
        .await
        .unwrap()
        .pop()
        .unwrap()
        .subject
        .unwrap()
        .id;
    let job = user.add_memory(fact("Ana works at Acme")).await.unwrap();
    index(&user, vec![employer(&job, -2)]).await.unwrap();
    let graph = user.memory_graph().await.unwrap();
    let work = graph.iter().find(|r| r.id == job).unwrap();
    let two = work.subject.as_ref().unwrap().id;
    let company = work.object.as_ref().unwrap().id;
    assert_ne!(one, two);
    assert!(other.memory_graph().await.unwrap().is_empty());
    assert!(!other.merge_entities(one, two).await.unwrap());
    assert!(!user.merge_entities(one, company).await.unwrap());
    assert!(
        !other
            .relabel_memory(&job, "employer", "workplace")
            .await
            .unwrap()
    );
    assert!(
        user.relabel_memory(&job, "employer", "workplace")
            .await
            .unwrap()
    );
    assert!(
        !user
            .relabel_memory(&job, "employer", "another")
            .await
            .unwrap()
    );
    let scoped = user
        .add_memory(Fact {
            scope: Some(Scope::project("demo").unwrap()),
            ..fact("Ana sister")
        })
        .await
        .unwrap();
    index(&user, vec![sibling(&scoped)]).await.unwrap();
    let graph = user.memory_graph().await.unwrap();
    let third = graph
        .iter()
        .find(|r| r.id == scoped)
        .unwrap()
        .subject
        .as_ref()
        .unwrap()
        .id;
    assert!(!user.merge_entities(one, third).await.unwrap());
    assert!(user.merge_entities(two, one).await.unwrap());
    let graph = user.memory_graph().await.unwrap();
    let edited = graph.iter().find(|r| r.id == job).unwrap();
    assert_eq!(edited.predicate, "workplace");
    assert_eq!(edited.subject.as_ref().unwrap().id, one);
    assert_eq!(edited.object.as_ref().unwrap().id, company);
    assert_eq!(
        user.memories_by_ids(std::slice::from_ref(&job))
            .await
            .unwrap()[0]
            .content,
        "Ana works at Acme"
    );
    assert!(
        user.prompt_memories(&recall("sibling"))
            .await
            .unwrap()
            .iter()
            .any(|r| r.row.id == job)
    );
}

#[tokio::test]
async fn memory_audit_links_local_entities_and_protects_manual_reviews() {
    use crate::protocol::{MemoryEndpoint, MemoryRelation, ReviewMemory};
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let other = User::for_test(store, "bob");
    let source = user.add_memory(fact("Ana sister")).await.unwrap();
    let content = "Ana joined Acme";
    let job = user.add_memory(fact(content)).await.unwrap();
    let app = index_app(&user, vec![sibling(&source)]).await;
    assert!(
        user.build_relations(&app, &vec![source.clone(); 17])
            .await
            .is_err()
    );
    assert_eq!(
        user.build_relations(&app, &[job.clone(), source.clone()])
            .await
            .unwrap(),
        vec![source.clone()]
    );
    let entity = user
        .memory_graph()
        .await
        .unwrap()
        .pop()
        .unwrap()
        .subject
        .unwrap();
    let mut review = ReviewMemory {
        id: job.clone(),
        content: content.into(),
        previous: None,
        relation: Some(MemoryRelation {
            subject: Some(MemoryEndpoint {
                id: Some(entity.id),
                name: entity.name,
                kind: entity.kind,
            }),
            predicate: "employer".into(),
            object: Some(MemoryEndpoint {
                id: None,
                name: "Acme".into(),
                kind: "organization".into(),
            }),
        }),
    };
    assert!(other.review_memory(&review).await.is_err());
    let foreign = other.add_memory(fact(content)).await.unwrap();
    assert!(
        other
            .review_memory(&ReviewMemory {
                id: foreign,
                ..review.clone()
            })
            .await
            .is_err()
    );
    let scoped = user
        .add_memory(Fact {
            scope: Some(Scope::project("demo").unwrap()),
            ..fact(content)
        })
        .await
        .unwrap();
    assert!(
        user.build_relations(&app, &[job.clone(), scoped.clone()])
            .await
            .is_err()
    );
    assert!(
        user.review_memory(&ReviewMemory {
            id: scoped,
            ..review.clone()
        })
        .await
        .is_err()
    );
    assert!(
        user.review_memory(&ReviewMemory {
            content: "Old".into(),
            ..review.clone()
        })
        .await
        .is_err()
    );
    let link = user.review_memory(&review).await.unwrap().unwrap();
    assert_eq!(link.subject.as_ref().unwrap().id, entity.id);
    assert_ne!(link.object.as_ref().unwrap().id, entity.id);
    assert!(user.review_memory(&review).await.is_err());
    assert_eq!(
        user.memory_audit().await.unwrap().reviewed,
        vec![job.clone()]
    );
    let app = index_app(&user, vec![sibling(&job)]).await;
    assert!(
        user.build_relations(&app, std::slice::from_ref(&job))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(user.memory_graph().await.unwrap().contains(&link));
    review.previous = Some(link);
    review.relation = None;
    assert!(user.review_memory(&review).await.unwrap().is_none());
    assert!(
        user.build_relations(&app, std::slice::from_ref(&job))
            .await
            .unwrap()
            .is_empty()
    );
    let audit = user.memory_audit().await.unwrap();
    assert_eq!(audit.links.len(), 1);
    assert_eq!(audit.reviewed, vec![job.clone()]);
    assert!(user.edit_memory(&job, "Ana left Acme").await.unwrap());
    assert!(user.memory_audit().await.unwrap().reviewed.is_empty());
}

#[tokio::test]
async fn manual_improvement_resumes_across_visits_and_counts_committed_results() {
    use crate::protocol::{ImprovementStatus as Status, ReviewMemory};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let other = User::for_test(store.clone(), "bob");
    let sister = user.add_memory(fact("Ana sister")).await.unwrap();
    let job = user.add_memory(fact("Ana joined Acme")).await.unwrap();
    let extra = user.add_memory(fact("Tea with milk")).await.unwrap();
    let foreign = other.add_memory(fact("Ana sibling")).await.unwrap();
    let ids = [sister.clone(), job.clone(), extra.clone(), foreign];
    let run = user.start_improvement(&ids, false).await.unwrap();
    assert_eq!(run.total, 3);
    assert_eq!(run.status, Status::Queued);
    assert!(other.memory_improvements().await.unwrap().is_empty());
    assert!(other.pause_improvement(run.id, true).await.is_err());
    assert!(user.start_improvement(&ids, false).await.is_err());
    assert_eq!(
        user.pause_improvement(run.id, true).await.unwrap().status,
        Status::Paused
    );

    let app = index_app(
        &user,
        vec![
            ("search_related_memories", json!({"term":"Ana"})),
            sibling(&sister),
            ("set_relation", json!({"id":job,"subject":{"id":-1,"kind":"person","name":"Ana"},"predicate":"employer","object":{"id":-2,"kind":"organization","name":"Acme"}})),
        ],
    )
    .await;
    user.improve_next(&app, false).await.unwrap();
    assert_eq!(user.memory_improvements().await.unwrap()[0].batches, 0);
    user.review_memory(&ReviewMemory {
        id: extra.clone(),
        content: "Tea with milk".into(),
        previous: None,
        relation: None,
    })
    .await
    .unwrap();
    user.pause_improvement(run.id, false).await.unwrap();
    drop(user);

    let user = User::for_test(store, "alice");
    user.improve_next(&app, false).await.unwrap();
    let report = &user.memory_improvements().await.unwrap()[0];
    assert_eq!(report.id, run.id);
    assert_eq!(report.status, Status::Completed);
    assert_eq!(
        (report.relations, report.observations, report.skipped),
        (1, 1, 1)
    );
    assert!(
        report
            .activity
            .iter()
            .any(|e| e.message.contains("related memories"))
    );
    assert!(!serde_json::to_string(report).unwrap().contains("Ana"));
    assert_eq!(user.memory_graph().await.unwrap().len(), 2);
    assert!(user.start_improvement(&[extra], false).await.is_err());

    user.start_improvement(std::slice::from_ref(&job), false)
        .await
        .unwrap();
    let app = index_app(&user, vec![("skip_memory", json!({"id":job}))]).await;
    user.improve_next(&app, false).await.unwrap();
    assert_eq!(user.memory_improvements().await.unwrap()[0].skipped, 1);
    assert_eq!(user.memory_graph().await.unwrap().len(), 2);
}

#[tokio::test]
async fn failed_manual_improvement_retries_only_the_unsaved_memories() {
    use crate::protocol::ImprovementStatus as Status;

    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let one = user.add_memory(fact("Ana sister")).await.unwrap();
    let two = user.add_memory(fact("Prefers green tea")).await.unwrap();
    let run = user
        .start_improvement(&[one.clone(), two.clone()], true)
        .await
        .unwrap();
    user.improve_next(index_app(&user, vec![sibling(&one)]).await.as_ref(), false)
        .await
        .unwrap();
    user.improve_next(index_app(&user, vec![]).await.as_ref(), false)
        .await
        .unwrap();
    let report = &user.memory_improvements().await.unwrap()[0];
    assert_eq!(report.status, Status::Failed);
    assert!(
        report
            .activity
            .iter()
            .any(|e| e.message.contains("Using memories only"))
    );
    assert_eq!(report.observations, 1);
    user.pause_improvement(run.id, false).await.unwrap();
    let app = index_app(&user, vec![("skip_memory", json!({"id":two}))]).await;
    user.improve_next(&app, false).await.unwrap();
    let report = &user.memory_improvements().await.unwrap()[0];
    assert_eq!(report.status, Status::Completed);
    assert_eq!(
        (report.observations, report.skipped, report.batches),
        (1, 1, 3)
    );
}
