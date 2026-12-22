use super::*;

fn gym(radius: u32) -> SavedPlace {
    SavedPlace {
        id: Uuid::nil(),
        name: "Gym".to_owned(),
        latitude: 41.4,
        longitude: 2.2,
        radius,
        address: None,
        created_at: Utc::now(),
        inside: false,
        last_here_at: None,
        routines: 0,
    }
}

/// A fix `metres` north of the gym.
fn north(metres: f64, accuracy: f64) -> Location {
    Location {
        latitude: 41.4 + metres / 111_195.0,
        longitude: 2.2,
        accuracy,
        timezone: "Europe/Madrid".to_owned(),
        place: None,
        updated_at: Utc::now(),
    }
}

#[test]
fn arriving_needs_a_fix_inside_the_radius() {
    let place = gym(100);
    assert_eq!(
        crossing(&place, false, &north(80.0, 20.0)),
        Some(PlaceEvent::Arrive)
    );
    assert_eq!(crossing(&place, false, &north(130.0, 20.0)), None);
    // Too vague to say.
    assert_eq!(crossing(&place, false, &north(10.0, 500.0)), None);
    // Already there.
    assert_eq!(crossing(&place, true, &north(10.0, 20.0)), None);
}

#[test]
fn leaving_needs_a_fix_clearly_outside() {
    let place = gym(100);
    // Past the radius, but inside the margin of 50 m.
    assert_eq!(crossing(&place, true, &north(140.0, 10.0)), None);
    // Past the margin, but the fix could still be inside.
    assert_eq!(crossing(&place, true, &north(160.0, 80.0)), None);
    assert_eq!(
        crossing(&place, true, &north(160.0, 20.0)),
        Some(PlaceEvent::Leave)
    );
    assert_eq!(
        crossing(&place, true, &north(5000.0, 1000.0)),
        Some(PlaceEvent::Leave)
    );
    // A big place leaves at half its radius past the edge.
    let park = gym(400);
    assert_eq!(crossing(&park, true, &north(590.0, 10.0)), None);
    assert_eq!(
        crossing(&park, true, &north(610.0, 10.0)),
        Some(PlaceEvent::Leave)
    );
}
