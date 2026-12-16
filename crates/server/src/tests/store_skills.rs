use super::*;
use crate::store::TestDb;

const PADEL: NewSkill = NewSkill {
    name: "Book padel",
    description: "Booking a padel court",
    body: "Ask for 19:00 first.",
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
