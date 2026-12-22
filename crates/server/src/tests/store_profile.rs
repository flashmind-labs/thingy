use super::*;
use crate::store::TestDb;

#[tokio::test]
async fn a_started_read_is_remembered_and_reset_forgets_it() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    assert_eq!(
        store.profile_read(&alice, "gmail").await.unwrap(),
        ProfileRead::default()
    );

    store.start_profile_read(&alice, "gmail").await.unwrap();
    let read = store.profile_read(&alice, "gmail").await.unwrap();
    assert!(read.attempted_at.is_some());
    assert!(!read.finished);

    // Saving a year keeps when the read started.
    store
        .add_profile_notes(&alice, "gmail", &[], Some(Utc::now()))
        .await
        .unwrap();
    let saved = store.profile_read(&alice, "gmail").await.unwrap();
    assert_eq!(saved.attempted_at, read.attempted_at);

    store.reset_profile_read(&alice, "gmail").await.unwrap();
    assert_eq!(
        store.profile_read(&alice, "gmail").await.unwrap(),
        ProfileRead::default()
    );
}

#[tokio::test]
async fn condensed_notes_are_left_out_of_the_next_condensing() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let note = |text: &str| ProfileNote {
        date: None,
        text: text.to_owned(),
    };
    store
        .add_profile_notes(&alice, "gmail", &[note("Lives in Lisbon.")], None)
        .await
        .unwrap();
    let first = store.profile_notes(&alice).await.unwrap();
    assert_eq!(first.len(), 1);

    store
        .add_profile_notes(&alice, "fastmail", &[note("Runs on Sundays.")], None)
        .await
        .unwrap();
    store
        .condensed_profile_notes(&alice, &[first[0].id])
        .await
        .unwrap();
    let left = store.profile_notes(&alice).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].note.text, "Runs on Sundays.");
}

#[tokio::test]
async fn profile_entries_people_and_curation_state_round_trip() {
    use crate::{
        account::user::User,
        memory::profile::view,
        protocol::{MemoryEntity, MemoryLink, MemorySource},
        store::{Fact, Scope},
    };

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store.clone(), "alice");
    let key = UserKey::for_test("alice");

    // Timezone defaults to UTC with timezone_set = false until saved.
    let initial = alice.user_profile().await.unwrap();
    assert_eq!(initial.timezone, "UTC");
    assert!(!initial.timezone_set);

    alice.set_timezone("Europe/Madrid").await.unwrap();

    // User-added profile entry creates a backing memory and survives assembly without duplication.
    let saved_entry = alice
        .save_user_profile_entry(
            None,
            ProfileSection::Likes,
            "Likes espresso in the morning.",
            None,
        )
        .await
        .unwrap();
    assert_eq!(saved_entry.section, ProfileSection::Likes);
    assert_eq!(saved_entry.source, ProfileSource::User);
    assert_eq!(saved_entry.memory_ids.len(), 1);

    // Uncurated memories automatically fall back into profile sections.
    alice
        .remember(Fact {
            content: "Dislikes cilantro.",
            category: Some("preference"),
            source: MemorySource::Learned {},
            valid: None,
            origin: None,
            scope: Some(Scope::User),
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();
    alice
        .remember(Fact {
            content: "Visited Kyoto in October 2025.",
            category: Some("place"),
            source: MemorySource::Learned {},
            valid: None,
            origin: None,
            scope: Some(Scope::User),
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();

    // Curated person profile + entity_id upsert and relation storage.
    let wife_entity = Uuid::new_v4();
    let office_entity = Uuid::new_v4();
    let person = store
        .upsert_person_profile(
            &key,
            NewPersonProfile {
                id: None,
                entity_id: Some(wife_entity),
                name: "Ana",
                relation: "Wife",
                summary: "Architect who loves ceramics.",
                aliases: &["Ani".to_owned()],
                facts: &["Birthday is May 14.".to_owned()],
                relations: &[PersonRelation {
                    predicate: "works at".to_owned(),
                    target_name: "Studio North".to_owned(),
                    target_kind: "organization".to_owned(),
                    target_entity_id: Some(office_entity),
                    memory_id: None,
                    incoming: false,
                }],
                memory_ids: &[],
                source: ProfileSource::Curated,
            },
        )
        .await
        .unwrap();

    // Second upsert on the same entity_id updates the existing row instead of duplicating it.
    let updated_person = store
        .upsert_person_profile(
            &key,
            NewPersonProfile {
                id: None,
                entity_id: Some(wife_entity),
                name: "Ana",
                relation: "Wife",
                summary: "Architect based in Lisbon.",
                aliases: &["Ani".to_owned()],
                facts: &["Birthday is May 14.".to_owned()],
                relations: &person.relations,
                memory_ids: &[],
                source: ProfileSource::Curated,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated_person.id, person.id);
    assert_eq!(updated_person.summary, "Architect based in Lisbon.");

    // Graph evidence enriches existing person profiles and surfaces uncurated people.
    let colleague_entity = Uuid::new_v4();
    let links = vec![
        MemoryLink {
            id: "mem-1".to_owned(),
            scope: String::new(),
            subject: Some(MemoryEntity {
                id: wife_entity,
                name: "Ana".to_owned(),
                kind: "person".to_owned(),
                aliases: vec![],
            }),
            predicate: "friends with".to_owned(),
            object: Some(MemoryEntity {
                id: colleague_entity,
                name: "Sam".to_owned(),
                kind: "person".to_owned(),
                aliases: vec![],
            }),
        },
        MemoryLink {
            id: "mem-2".to_owned(),
            scope: String::new(),
            subject: None,
            predicate: "colleague".to_owned(),
            object: Some(MemoryEntity {
                id: colleague_entity,
                name: "Sam".to_owned(),
                kind: "person".to_owned(),
                aliases: vec![],
            }),
        },
    ];
    let people = view::build_people(vec![updated_person], &[], &links);
    assert_eq!(people.len(), 2);
    let ana = people.iter().find(|p| p.name == "Ana").unwrap();
    assert!(
        ana.relations
            .iter()
            .any(|r| r.target_name == "Studio North")
    );
    assert!(
        ana.relations
            .iter()
            .any(|r| r.target_name == "Sam" && !r.incoming)
    );
    let sam = people.iter().find(|p| p.name == "Sam").unwrap();
    assert_eq!(sam.relation, "Colleague");
    assert!(
        sam.relations
            .iter()
            .any(|r| r.target_name == "Ana" && r.incoming)
    );

    // Profile assembly reflects timezone, curated/user entries, fallback memories, and curation state.
    let sample_activity = vec![crate::protocol::ProfileActivityEvent {
        at: "2026-12-22T10:00:00Z".to_owned(),
        kind: "summary".to_owned(),
        message: "Organized 3 memories.".to_owned(),
    }];
    store
        .mark_profile_curated(&key, 3, 2, &sample_activity, Some("Organized 3 memories."))
        .await
        .unwrap();
    let state = store.profile_curation_state(&key).await.unwrap();
    assert!(state.curated_at.is_some());
    assert_eq!(state.memory_count, 3);
    assert_eq!(state.observation_count, 2);
    assert_eq!(state.activity.len(), 1);
    assert_eq!(state.summary.as_deref(), Some("Organized 3 memories."));

    let assembled = alice.user_profile().await.unwrap();
    assert_eq!(assembled.timezone, "Europe/Madrid");
    assert!(assembled.timezone_set);
    assert!(assembled.last_curated_at.is_some());
    assert!(
        assembled
            .entries
            .iter()
            .any(|e| e.section == ProfileSection::Likes && e.text.contains("espresso"))
    );
    assert!(
        assembled
            .entries
            .iter()
            .any(|e| e.section == ProfileSection::Dislikes && e.text.contains("cilantro"))
    );
    assert!(
        assembled
            .entries
            .iter()
            .any(|e| e.section == ProfileSection::PlacesVisited && e.text.contains("Kyoto"))
    );

    // Assistant context includes curated key people.
    let ctx = alice.memory_profile().await.unwrap().unwrap();
    assert!(ctx.contains("Key people:"));
    assert!(ctx.contains("Ana (Wife)"));

    // Remapping a merged entity updates both direct entity_id and target_entity_id relations.
    let merged_office = Uuid::new_v4();
    let remapped = store
        .remap_person_entity(&key, office_entity, merged_office)
        .await
        .unwrap();
    assert_eq!(remapped, 1);
    let ana_after = store
        .get_person_profile(&key, person.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ana_after.relations[0].target_entity_id, Some(merged_office));

    let dup_entity = Uuid::new_v4();
    let dup_person = store
        .upsert_person_profile(
            &key,
            NewPersonProfile {
                id: None,
                entity_id: Some(dup_entity),
                name: "Ana Duplicate",
                relation: "Wife",
                summary: "",
                aliases: &[],
                facts: &[],
                relations: &[],
                memory_ids: &[],
                source: ProfileSource::Curated,
            },
        )
        .await
        .unwrap();
    // Target entity (wife_entity) already belongs to `person`, so `dup_person` clears its entity_id
    // instead of violating the unique index.
    assert_eq!(
        store
            .remap_person_entity(&key, dup_entity, wife_entity)
            .await
            .unwrap(),
        1
    );
    let dup_after = store
        .get_person_profile(&key, dup_person.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dup_after.entity_id, None);
    store
        .delete_person_profile(&key, dup_person.id)
        .await
        .unwrap();

    // Deleting a user entry removes it cleanly.
    assert!(
        alice
            .remove_user_profile_entry(&saved_entry.id)
            .await
            .unwrap()
    );
    assert!(
        alice
            .remove_user_person_profile(&person.id.to_string())
            .await
            .unwrap()
    );

    // Once curated entries exist, discarded uncurated memories are not dumped back into Profile.
    store
        .upsert_profile_entry(
            &key,
            NewProfileEntry {
                id: None,
                section: ProfileSection::About,
                text: "Based in Madrid",
                detail: None,
                source: ProfileSource::Curated,
                memory_ids: &[],
            },
        )
        .await
        .unwrap();
    let curated_view = alice.user_profile().await.unwrap();
    assert_eq!(curated_view.entries.len(), 1);
    assert_eq!(curated_view.entries[0].text, "Based in Madrid");
}
