use super::*;

fn seen(name: &str, x: f64) -> Seen {
    Seen {
        role: "AXButton".into(),
        name: name.into(),
        frame: Some(Frame {
            x,
            y: 20.0,
            width: 80.0,
            height: 24.0,
        }),
        enabled: true,
    }
}

#[test]
fn an_older_table_stays_usable_until_it_drops_out() {
    let mut tables = Tables::new();
    let first = tables.add(vec!["save", "open"]);
    let second = tables.add(vec!["send"]);

    assert_ne!(first, second);
    assert_eq!(tables.get(first, 2), Ok(&"open"));
    assert_eq!(tables.get(second, 1), Ok(&"send"));
    assert_eq!(tables.get(second, 2), Err(Stale::NoElement(2)));
    assert_eq!(tables.get(second, 0), Err(Stale::NoElement(0)));

    for _ in 0..KEPT {
        tables.add(vec![]);
    }

    assert_eq!(tables.get(first, 1), Err(Stale::OldTable));
}

#[test]
fn the_same_element_in_place_passes() {
    let was = seen("Save", 100.0);
    assert_eq!(check(&was, Some(&seen("Save", 100.6))), Ok(()));
}

#[test]
fn a_renamed_moved_gone_or_greyed_element_is_refused() {
    let was = seen("Save", 100.0);
    assert!(matches!(
        check(&was, Some(&seen("Delete", 100.0))),
        Err(Stale::Changed { .. })
    ));
    assert_eq!(check(&was, Some(&seen("Save", 140.0))), Err(Stale::Moved));
    assert_eq!(check(&was, None), Err(Stale::Gone));
    let off = Seen {
        enabled: false,
        ..seen("Save", 100.0)
    };
    assert_eq!(check(&was, Some(&off)), Err(Stale::Disabled));
    assert!(
        Stale::Moved.to_string().starts_with("stale_target:"),
        "the server reads the kind first"
    );
}
