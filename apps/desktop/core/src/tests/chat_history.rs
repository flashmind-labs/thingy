use super::*;
use thingy_proto::TurnRevision;

fn reply(content: &str, timestamp: i64) -> HistoryEntry {
    HistoryEntry::Assistant {
        content: content.into(),
        timestamp,
        tools: Vec::new(),
        memory_score: None,
        reasoning: String::new(),
        model: String::new(),
    }
}

fn synced(id: i64, at: i64, copied: bool, read_shared: bool) -> SyncedTurn {
    let asked = HistoryEntry::User {
        content: "asked".into(),
        timestamp: at,
        auto: None,
    };
    SyncedTurn {
        revision: TurnRevision {
            id,
            update_id: 1,
            count: 2,
        },
        entries: Some(vec![asked, reply("said", at + 5)]),
        copied,
        read_shared,
    }
}

/// Whether the reply of `at`, read with `GetSession`, is held.
fn held(whose: &Whose, at: i64) -> bool {
    match turn(reply("said", at), &mut Pictures::new(Ok(Vec::new())), whose) {
        Turn::Assistant { read_shared, .. } => read_shared,
        other => panic!("not a reply: {other:?}"),
    }
}

#[test]
fn a_reply_read_without_a_flag_takes_the_one_of_its_turn() {
    let mut whose = Whose::default();
    assert!(!held(&whose, 15));

    whose.add(&[synced(1, 10, false, false), synced(2, 20, false, true)]);
    whose.add(&[synced(3, 30, false, false)]);
    // A time inside its turn is enough: both requests need not agree on it.
    let replies = [5, 15, 25, 27, 35].map(|at| held(&whose, at));
    assert_eq!(replies, [false, false, true, true, false]);

    // Saved after the server said it, so nothing says it of this one.
    assert!(held(&whose, 36));

    whose.unknown = true;
    assert!(held(&whose, 15));
}

#[test]
fn image_edit_preserves_regions_source_files_and_argument_fallbacks() {
    let output = r#"{
        "images": [{ "file": { "id": "f-edited", "name": "wrist-clean.jpg", "mime": "image/jpeg", "size": 52000 } }],
        "prompt": "Remove the tattoo on the wrist",
        "model": "venice:muse-image-2-edit",
        "cost_usd": "0.02",
        "sources": [{ "file_id": "f-orig" }],
        "source_files": [{ "id": "f-orig", "name": "IMG_0042.jpg", "mime": "image/jpeg", "size": 51000 }],
        "locked_pixels": true,
        "crop_edit": true,
        "size": "1K",
        "edit_boxes": [{ "ymin": 410, "xmin": 620, "ymax": 580, "xmax": 790 }],
        "edit_polygons": [{ "points": [{ "x": 620, "y": 410 }, { "x": 790, "y": 410 }, { "x": 700, "y": 580 }] }]
    }"#;
    let step = tool_step("image_edit", "call-1", output, true);
    assert_eq!(step.images.len(), 1);
    let generated = step.images[0]
        .generated
        .as_ref()
        .expect("image_edit populates generated metadata");
    assert_eq!(generated.prompt, "Remove the tattoo on the wrist");
    assert_eq!(generated.model, "venice:muse-image-2-edit");
    assert!(generated.locked_pixels);
    assert!(generated.crop_edit);
    assert_eq!(generated.size.as_deref(), Some("1K"));
    assert_eq!(generated.edit_boxes.len(), 1);
    assert_eq!(generated.edit_boxes[0].ymin, 410);
    assert_eq!(generated.edit_polygons.len(), 1);
    assert_eq!(generated.edit_polygons[0].points.len(), 3);
    assert_eq!(
        generated.sources,
        vec![ImageInputRef::FileId("f-orig".into())]
    );
    assert_eq!(generated.source_files.len(), 1);
    assert_eq!(generated.source_files[0].id, "f-orig");
    assert_eq!(generated.source_files[0].name, "IMG_0042.jpg");

    let bare_output = r#"{
        "images": [{ "file": { "id": "f-2", "name": "out.png", "mime": "image/png", "size": 1000 } }]
    }"#;
    let args = r#"{
        "prompt": "Clean up wrist",
        "model": "venice:qwen-image-3-5-edit",
        "image": { "file_id": "f-src" },
        "crop_edit": true,
        "size": "2K",
        "edit_boxes": [{ "ymin": 100, "xmin": 200, "ymax": 300, "xmax": 400 }]
    }"#;
    let filled = slim_step(7, "image_edit", "call-2", true, "", args, Some(bare_output));
    let filled_gen = filled.images[0]
        .generated
        .as_ref()
        .expect("slim_step fills image_edit arguments");
    assert_eq!(
        filled_gen.sources,
        vec![ImageInputRef::FileId("f-src".into())]
    );
    assert!(filled_gen.crop_edit);
    assert_eq!(filled_gen.size.as_deref(), Some("2K"));
    assert_eq!(filled_gen.edit_boxes.len(), 1);
}
