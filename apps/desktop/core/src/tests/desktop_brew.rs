use super::*;

#[test]
fn brew_is_the_first_of_its_places_that_exists() {
    let dir = std::env::temp_dir().join(format!("thingy-brew-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let brew = dir.join("brew");
    std::fs::write(&brew, "").unwrap();
    let missing = dir.join("missing");

    let found = find_brew([missing.as_path(), brew.as_path()].into_iter());
    assert_eq!(found.as_deref(), Some(brew.as_path()));
    assert_eq!(find_brew([missing.as_path()].into_iter()), None);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn long_output_keeps_its_end() {
    assert_eq!(tail("short", 10), "short");
    assert_eq!(tail("abcdefghij", 4), "...ghij");
    // A cut inside a character moves past it.
    assert_eq!(tail("aé", 1), "...");
}
