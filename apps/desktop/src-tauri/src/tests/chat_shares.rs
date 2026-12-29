use super::{OpenedLinks, SecretText};

fn texts(links: &[SecretText]) -> Vec<&str> {
    links.iter().map(SecretText::expose).collect()
}

/// Links that come while the window still loads must all reach it.
#[test]
fn links_wait_for_the_window_each_once_and_the_newest_twenty() {
    let opened = OpenedLinks::default();
    for link in ["a", "b", "a"] {
        opened.push(SecretText::new(link));
    }
    assert_eq!(texts(&opened.take()), ["b", "a"]);
    assert!(opened.take().is_empty());

    for number in 1..=30 {
        opened.push(SecretText::new(number.to_string()));
    }
    let newest: Vec<String> = (11..=30).map(|number| number.to_string()).collect();
    assert_eq!(texts(&opened.take()), newest);
}
