use super::*;
use serde_json::json;

#[test]
fn the_pages_read_work_by_its_kind() {
    let begin = Work::Begin {
        goal: "Book a table".into(),
    };
    assert_eq!(
        serde_json::to_value(begin).unwrap(),
        json!({ "kind": "begin", "goal": "Book a table" })
    );
    assert_eq!(
        serde_json::to_value(Work::Point { x: 10.0, y: 20.5 }).unwrap(),
        json!({ "kind": "point", "x": 10.0, "y": 20.5 })
    );
    assert_eq!(
        serde_json::to_value(Work::End).unwrap(),
        json!({ "kind": "end" })
    );
    let place = Work::Place {
        place: Place::Background {
            app: Some("Notes".into()),
        }
        .into(),
    };
    assert_eq!(
        serde_json::to_value(place).unwrap(),
        json!({ "kind": "place", "place": { "background": true, "app": "Notes" } })
    );
    assert_eq!(
        serde_json::to_value(Work::Place {
            place: Place::Front.into()
        })
        .unwrap(),
        json!({ "kind": "place", "place": { "background": false, "app": null } })
    );
}
