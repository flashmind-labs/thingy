use super::*;
use crate::store::TestDb;

const PADEL: NewSkill = NewSkill {
    name: "Book padel",
    description: "Booking a padel court",
    body: "Ask for 19:00 first.",
    by_user: false,
};

fn patch_body(body: &str) -> SkillPatch<'_> {
    SkillPatch {
        body: Some(body),
        ..SkillPatch::default()
    }
}

#[tokio::test]
async fn skills_reach_their_owner_only() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let (alice, bob) = (UserKey::for_test("alice"), UserKey::for_test("bob"));
    let id = store.create_skill(&alice, PADEL).await.unwrap().unwrap();

    assert_eq!(store.visible_skills(&alice).await.unwrap().len(), 1);
    assert!(store.visible_skills(&bob).await.unwrap().is_empty());
    assert!(!store.delete_skill(&bob, id).await.unwrap());
    assert_eq!(
        store.edit_skill(&bob, id, patch_body("x")).await.unwrap(),
        None
    );
    assert_eq!(
        store
            .learn_skill_change(&bob, id, patch_body("x"))
            .await
            .unwrap(),
        None
    );

    let used = store
        .use_skill(&alice, "Book padel")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(used.uses, 1);
    assert!(store.delete_skill(&alice, id).await.unwrap());
}

/// Moves skill `id`'s last use and creation `days` into the past.
async fn age(store: &Store, id: Uuid, days: i32, used: bool) {
    sqlx::query(
        "UPDATE skills SET created_at = now() - make_interval(days => $2),
            last_used = CASE WHEN $3 THEN now() - make_interval(days => $2) END
         WHERE id = $1",
    )
    .bind(id)
    .bind(days)
    .bind(used)
    .execute(store.pool())
    .await
    .unwrap();
}

#[tokio::test]
async fn only_learned_skills_unused_for_the_idle_time_are_retired() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let new = |name, by_user| NewSkill {
        name,
        by_user,
        ..PADEL
    };
    let old_used = store
        .create_skill(&alice, new("old used", false))
        .await
        .unwrap()
        .unwrap();
    let never_used = store
        .create_skill(&alice, new("never used", false))
        .await
        .unwrap()
        .unwrap();
    let recent = store
        .create_skill(&alice, new("recent", false))
        .await
        .unwrap()
        .unwrap();
    let new_unused = store
        .create_skill(&alice, new("new unused", false))
        .await
        .unwrap()
        .unwrap();
    let edited = store
        .create_skill(&alice, new("edited", false))
        .await
        .unwrap()
        .unwrap();
    let asked = store
        .create_skill(&alice, new("asked", true))
        .await
        .unwrap()
        .unwrap();

    store
        .edit_skill(&alice, edited, patch_body("Mine."))
        .await
        .unwrap()
        .unwrap();
    age(&store, old_used, 40, true).await;
    age(&store, never_used, 31, false).await;
    sqlx::query("UPDATE skills SET created_at = now() - interval '90 days', last_used = now() - interval '2 days' WHERE id = $1")
        .bind(recent)
        .execute(store.pool())
        .await
        .unwrap();
    age(&store, new_unused, 5, false).await;
    age(&store, edited, 60, false).await;
    age(&store, asked, 60, false).await;

    let idle = crate::memory::memories::SKILL_IDLE;
    assert_eq!(store.retire_unused_skills(idle).await.unwrap(), 2);
    assert_eq!(store.retire_unused_skills(idle).await.unwrap(), 0);

    for skill in store.visible_skills(&alice).await.unwrap() {
        let retired = skill.id == old_used || skill.id == never_used;
        assert_eq!(skill.enabled, !retired, "{}", skill.name);
        assert_eq!(skill.retired_at.is_some(), retired, "{}", skill.name);
    }
}

#[tokio::test]
async fn switching_a_retired_skill_on_clears_why_and_counts_as_a_use() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let id = store.create_skill(&alice, PADEL).await.unwrap().unwrap();
    let idle = crate::memory::memories::SKILL_IDLE;
    let switch = |enabled| SkillPatch {
        enabled: Some(enabled),
        ..SkillPatch::default()
    };

    age(&store, id, 45, false).await;
    assert_eq!(store.retire_unused_skills(idle).await.unwrap(), 1);

    let on = store
        .edit_skill(&alice, id, switch(true))
        .await
        .unwrap()
        .unwrap();
    assert!(on.enabled && on.retired_at.is_none() && !on.edited);
    assert_eq!(on.uses, 1);
    assert!(on.last_used.is_some());
    assert_eq!(store.retire_unused_skills(idle).await.unwrap(), 0);

    let again = store
        .edit_skill(&alice, id, switch(true))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again.uses, 1, "an on skill switched on is not a use");

    age(&store, id, 45, true).await;
    assert_eq!(store.retire_unused_skills(idle).await.unwrap(), 1);
    let off = store
        .edit_skill(&alice, id, switch(false))
        .await
        .unwrap()
        .unwrap();
    assert!(
        !off.enabled && off.retired_at.is_none(),
        "the user's own pause has no reason"
    );
}
