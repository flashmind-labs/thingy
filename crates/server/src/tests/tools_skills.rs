use super::*;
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
