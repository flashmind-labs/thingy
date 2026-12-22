use super::*;

fn at(place: &str, latitude: f64, longitude: f64) -> Location {
    Location {
        latitude,
        longitude,
        accuracy: 20.0,
        timezone: "Europe/Madrid".to_owned(),
        place: Some(place.to_owned()),
        updated_at: chrono::Utc::now(),
    }
}

#[test]
fn a_new_city_far_away_is_an_arrival() {
    let barcelona = at("Barcelona, Catalonia, Spain", 41.39, 2.16);
    let girona = at("Girona, Catalonia, Spain", 41.98, 2.82);
    let singapore = at("Singapore", 1.28, 103.85);
    let event = arrival(&barcelona, &girona).expect("a new city");
    assert_eq!(event.label, "Arrived in Girona");
    assert_eq!(event.data["new_country"], false);
    let event = arrival(&girona, &singapore).expect("a new country");
    assert_eq!(event.label, "Arrived in Singapore");
    assert_eq!(event.data["new_country"], true);
    assert!(!event.description.contains("Local time"));
}
