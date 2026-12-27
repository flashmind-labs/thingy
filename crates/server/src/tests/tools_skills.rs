use super::*;
use crate::store::TestDb;
use serde_json::json;
use tokio_util::sync::CancellationToken;

#[test]
fn builtin_openui_skill_can_be_viewed_and_cannot_be_modified() {
    let cancel = CancellationToken::new();

    let ctx_view = ToolContext::new(
        "c1",
        json!({"action": "view", "name": "openui"}),
        None,
        &cancel,
    );
    let viewed = handle_builtin(&ctx_view, Action::View, "openui").expect("openui handled");
    assert!(viewed.is_success(), "{}", viewed.output());
    assert!(viewed.output().contains("# openui"));
    assert!(viewed.output().contains("## Interface blocks"));
    assert!(viewed.output().contains("Map("));

    let ctx_create = ToolContext::new(
        "c2",
        json!({"action": "create", "name": "OpenUI", "description": "x", "body": "y"}),
        None,
        &cancel,
    );
    let created = handle_builtin(&ctx_create, Action::Create, "OpenUI").expect("openui guarded");
    assert!(!created.is_success());
    assert!(created.output().contains("built-in"));

    let ctx_update = ToolContext::new(
        "c3",
        json!({"action": "update", "name": "openui", "body": "y"}),
        None,
        &cancel,
    );
    let updated = handle_builtin(&ctx_update, Action::Update, "openui").expect("openui guarded");
    assert!(!updated.is_success());
    assert!(updated.output().contains("built-in"));

    let ctx_other = ToolContext::new(
        "c4",
        json!({"action": "view", "name": "custom-skill"}),
        None,
        &cancel,
    );
    assert!(handle_builtin(&ctx_other, Action::View, "custom-skill").is_none());
}

#[test]
fn the_web_dashboard_skill_tells_how_a_page_gets_its_data() {
    let cancel = CancellationToken::new();
    let view = ToolContext::new(
        "c1",
        json!({"action": "view", "name": "web-dashboard"}),
        None,
        &cancel,
    );
    let viewed = handle_builtin(&view, Action::View, "web-dashboard").expect("handled");
    assert!(viewed.output().contains("thingy.data("));
}

#[tokio::test]
async fn a_folder_skill_is_read_from_its_folder() {
    let db = TestDb::new().await.expect("a database");
    let store = db.store().await.expect("a store");
    let owner = UserKey::for_test("alice");
    let new = NewSkill {
        name: "pdf",
        description: "PDFs",
        body: "pointer",
        by_user: true,
    };
    let id = store
        .create_skill(&owner, new)
        .await
        .expect("saved")
        .expect("new");
    let root = tempfile::tempdir().expect("a folder");
    let folder = skill_folder::installed(root.path(), id);
    std::fs::create_dir_all(&folder).expect("made");
    let steps = format!("First step.\n{}", "x".repeat(skills::BODY_MAX));
    let file = format!("---\nname: pdf\n---\n{steps}");
    std::fs::write(folder.join("SKILL.md"), file).expect("written");
    let tool = SkillTool {
        store,
        owner,
        folders: root.path().to_owned(),
    };
    let cancel = CancellationToken::new();
    let call = ToolContext::new(
        "c1",
        json!({"action": "view", "name": "pdf"}),
        None,
        &cancel,
    );

    let viewed = tool.execute(call).await.expect("ran");

    assert!(viewed.output().contains(&steps), "{}", viewed.output());
    assert!(viewed.output().contains(&folder.display().to_string()));
}

#[test]
fn teach_me_is_listed_off_the_desktop_and_can_be_viewed() {
    let listed = skills::index(skills::INDEX_HEADER, &[], false).expect("listed");
    assert!(listed.contains("\n- teach-me: "));
    assert!(!listed.contains("\n- openui: "));

    let cancel = CancellationToken::new();
    let view = ToolContext::new(
        "c1",
        json!({"action": "view", "name": "teach-me"}),
        None,
        &cancel,
    );
    let viewed = handle_builtin(&view, Action::View, "teach-me").expect("handled");
    assert!(viewed.output().contains("one idea at a time"));
}

#[tokio::test]
async fn skills_past_the_described_ones_are_named_and_listed_on_demand() {
    let db = crate::store::TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store opens");
    let owner = crate::account::user::User::for_test(store.clone(), "alice").skill_owner();

    for at in 0..35 {
        store
            .create_skill(
                &owner,
                NewSkill {
                    name: &format!("skill-{at}"),
                    description: &format!("applies to case {at}."),
                    body: "Do it.",
                    by_user: true,
                },
            )
            .await
            .expect("saved")
            .expect("room for it");
    }

    let owned = store.visible_skills(&owner).await.expect("skills");
    let index = skills::index("Skills:", &owned, false).expect("an index");
    assert_eq!(index.matches("applies to case").count(), 30);

    for at in 0..35 {
        assert!(
            index.contains(&format!("skill-{at}")),
            "skill-{at} is named"
        );
    }

    let cancel = CancellationToken::new();
    let root = tempfile::tempdir().expect("a folder");
    let tool = SkillTool {
        store,
        owner,
        folders: root.path().to_owned(),
    };
    let listed = tool
        .execute(ToolContext::new(
            "c1",
            json!({"action": "list"}),
            None,
            &cancel,
        ))
        .await
        .expect("listed");
    assert_eq!(listed.output().matches("applies to case").count(), 35);
}

#[test]
fn named_skills_are_not_listed_but_can_be_viewed() {
    let listed = skills::index(skills::INDEX_HEADER, &[], true).expect("listed");
    let cancel = CancellationToken::new();

    for (name, holds) in [
        ("3d-scenes", "```3d"),
        ("3d-scenes", "`model`"),
        ("3d-scenes", "`send_file`"),
        ("webhook-setup", "webhook_verify_public_url"),
        ("mac-permissions", "Full Disk Access"),
    ] {
        assert!(!listed.contains(name), "{name} should not be listed");

        let view = ToolContext::new("c1", json!({"action": "view", "name": name}), None, &cancel);
        let viewed = handle_builtin(&view, Action::View, name).expect("handled");
        assert!(viewed.output().contains(holds), "{name} holds its steps");
    }
}
