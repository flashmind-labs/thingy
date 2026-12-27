use super::*;

fn at(start: Instant, ms: u64) -> Instant {
    start + Duration::from_millis(ms)
}

/// A screen of one shade.
fn shade(luma: u8) -> Vec<u8> {
    vec![luma; GRID.0 * GRID.1]
}

fn show(recent: &mut Recent, luma: u8, now: Instant) {
    assert!(recent.changed(shade(luma)));
    recent.keep(vec![luma], now);
}

fn told(recent: &Recent, now: Instant) -> Vec<(u8, u32)> {
    recent
        .frames(now)
        .iter()
        .map(|frame| (frame.jpeg[0], frame.age_ms))
        .collect()
}

#[test]
fn keeps_the_four_newest_changes() {
    let start = Instant::now();
    let mut recent = Recent::default();

    for step in 0..6u8 {
        show(&mut recent, step * 40, at(start, u64::from(step) * 500));
    }

    // Each was there until the next one took its place.
    assert_eq!(
        told(&recent, at(start, 3000)),
        [(80, 1500), (120, 1000), (160, 500), (200, 0)]
    );
}

#[test]
fn a_still_screen_keeps_its_picture() {
    let start = Instant::now();
    let mut recent = Recent::default();
    assert!(recent.frames(start).is_empty());

    show(&mut recent, 10, start);

    assert!(!recent.changed(shade(10)));
    assert_eq!(told(&recent, at(start, 600_000)), [(10, 0)]);
}

#[test]
fn a_small_change_after_many_adds_up() {
    let start = Instant::now();
    let mut recent = Recent::default();
    show(&mut recent, 100, start);

    // Each step is too small to count, until they are not together.
    assert!(!recent.changed(shade(103)));
    assert!(!recent.changed(shade(106)));
    assert!(recent.changed(shade(109)));
}

#[test]
fn a_picture_that_could_not_be_kept_is_taken_again() {
    let start = Instant::now();
    let mut recent = Recent::default();
    show(&mut recent, 10, start);

    assert!(recent.changed(shade(90)));
    recent.missed();

    assert!(recent.changed(shade(90)));
}

#[test]
fn a_change_too_small_to_count_still_shows_in_the_last_picture() {
    let start = Instant::now();
    let mut recent = Recent::default();
    show(&mut recent, 10, start);
    show(&mut recent, 90, at(start, 500));

    recent.touch_up(vec![91]);

    assert_eq!(told(&recent, at(start, 2000)), [(10, 1500), (91, 0)]);
}

#[tokio::test]
async fn a_question_waits_for_a_picture_taken_after_it() {
    let (tell, recent) = watch::channel(Recent::default());
    let (look, asked) = mpsc::channel();
    let pictures = Pictures { recent, look };
    tell.send_modify(|recent| {
        recent.changed(shade(10));
        recent.keep(vec![10], Instant::now());
        recent.looked = Some(Instant::now());
    });
    let question = tokio::spawn(async move { pictures.now().await });

    tokio::task::spawn_blocking(move || asked.recv())
        .await
        .expect("waited")
        .expect("a look was asked for");
    tell.send_modify(|recent| {
        recent.touch_up(vec![11]);
        recent.looked = Some(Instant::now());
    });

    let frames = question.await.expect("asked");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].jpeg, [11]);
}

#[tokio::test]
async fn a_question_after_sharing_ended_has_no_picture() {
    let (_tell, recent) = watch::channel(Recent::default());
    let (look, asked) = mpsc::channel();
    drop(asked);

    assert!(Pictures { recent, look }.now().await.is_empty());
}
