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

#[test]
fn the_strip_sits_at_the_top_centre_of_the_free_area() {
    // A display without a notch, on a Retina screen: under the menu bar.
    let plain = Area {
        x: 0.0,
        y: 50.0,
        width: 2880.0,
        height: 1700.0,
    };
    assert_eq!(
        strip_at(plain, 2.0),
        PhysicalPosition::new(1440 - 520, 50 + 12)
    );

    // A notched display with the menu bar hidden: the free area starts
    // under the housing, so the strip does too.
    let notched = Area {
        x: 0.0,
        y: 64.0,
        width: 2940.0,
        height: 1784.0,
    };
    assert_eq!(
        strip_at(notched, 2.0),
        PhysicalPosition::new(1470 - 520, 64 + 12)
    );
}
