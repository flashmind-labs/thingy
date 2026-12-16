use super::*;
use uuid::Uuid;

#[test]
fn target_reads_from_js() {
    let new_chat: CenterTarget =
        serde_json::from_str(r#"{"chat":{"session":null}}"#).expect("a new chat parses");
    assert_eq!(new_chat, CenterTarget::Chat { session: None });
    let memories: CenterTarget = serde_json::from_str(r#""memories""#).expect("parses");
    assert_eq!(memories, CenterTarget::Memories);
    let id = Uuid::new_v4();
    let chat: CenterTarget =
        serde_json::from_str(&format!(r#"{{"chat":{{"session":"{id}"}}}}"#)).expect("parses");
    assert_eq!(chat, CenterTarget::Chat { session: Some(id) });
    let read = |json: &str| serde_json::from_str::<CenterTarget>(json).ok();
    assert_eq!(read(r#""report""#), Some(CenterTarget::Report));
    assert_eq!(
        read(r#"{"ask":{"prompt":"hi"}}"#),
        Some(CenterTarget::Ask {
            prompt: "hi".into()
        })
    );
    assert_eq!(read(r#""terminals""#), None);
}

#[test]
fn a_group_target_reads_as_the_pane_takes_it() {
    let group = CenterTarget::Group { id: "g1".into() };
    assert_eq!(
        serde_json::to_value(&group).expect("serializes"),
        serde_json::json!({ "group": { "id": "g1" } })
    );
}

#[test]
fn pending_is_taken_once() {
    let pending = Pending::default();
    pending.put(CenterTarget::Chats);
    assert_eq!(pending.take(), Some(CenterTarget::Chats));
    assert_eq!(pending.take(), None);
}
