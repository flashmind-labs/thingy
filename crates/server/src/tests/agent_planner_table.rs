use super::*;
use std::fmt::Write;

/// A long feed: a toolbar, then posts each with its author and buttons.
fn feed(posts: u32) -> String {
    let mut text = "window \"Home\"\n  [1] button \"Back\" @20,90\n  [2] text field \"Address\" value=\"example.com\" (focused) @500,90\n".to_owned();
    let mut number = 3;

    for post in 0..posts {
        let author = if post == posts - 2 {
            "Ada Lovelace"
        } else {
            "Someone Else"
        };
        let _ = writeln!(
            text,
            "  group \"Post\"\n    text \"{author}\"\n    text \"A post\""
        );

        for button in ["Reply", "Repost", "Like", "Share"] {
            let _ = writeln!(
                text,
                "    [{number}] button \"{button}\" @300,{}",
                200 + number
            );
            number += 1;
        }
    }

    text
}

#[test]
fn a_short_list_is_left_whole() {
    assert_eq!(relevant(&feed(5), "like the post from Ada"), None);
}

#[test]
fn a_long_list_keeps_what_the_words_point_at() {
    let text = feed(40);
    let cut = relevant(&text, "like the post from Ada Lovelace").expect("a cut list");
    let numbered = cut
        .lines()
        .filter(|line| line.trim_start().starts_with('['))
        .count();

    assert!(numbered <= SHOWN, "{numbered} elements shown");
    // The author's post and its buttons, the focused field and the toolbar.
    assert!(cut.contains("text \"Ada Lovelace\""));
    let ada = 3 + 38 * 4;
    assert!(
        cut.contains(&format!("[{}] button \"Like\"", ada + 2)),
        "{cut}"
    );
    assert!(cut.contains("(focused)"));
    assert!(cut.contains("[1] button \"Back\""));
    // Lines keep their container and the way to see more.
    assert!(cut.starts_with("window \"Home\""));
    assert!(cut.ends_with(
        "look more for all of them, or find \"words\". Unlisted elements can be clicked by name.)"
    ));
}

#[test]
fn every_like_button_matches_a_request_for_likes() {
    let cut = relevant(&feed(40), "like").expect("a cut list");
    let likes = cut.lines().filter(|line| line.contains("\"Like\"")).count();
    assert!(likes >= 30, "{likes} like buttons");
}

#[test]
fn posts_stacked_out_of_view_give_way_to_the_one_in_view() {
    // Twenty posts scrolled away share the top edge's points; the last one is in view.
    let mut text = "window \"Home\"\n".to_owned();
    let mut number = 1;

    for _ in 0..20 {
        for (button, x) in [("Reply", 400), ("Like", 700), ("Share", 900)] {
            let _ = writeln!(text, "  [{number}] button \"{button}\" @{x},152");
            number += 1;
        }
    }

    for (button, x) in [("Reply", 400), ("Like", 700), ("Share", 900)] {
        let _ = writeln!(text, "  [{number}] button \"{button}\" @{x},600");
        number += 1;
    }

    for row in 0..20 {
        let _ = writeln!(
            text,
            "  [{number}] link \"Trend {row}\" @1200,{}",
            200 + row * 40
        );
        number += 1;
    }

    let cut = relevant(&text, "like the tweet").expect("a cut list");
    assert!(cut.contains("[62] button \"Like\" @700,600"), "{cut}");
    let first_like = cut.lines().find(|line| line.contains("\"Like\"")).unwrap();
    assert!(first_like.contains("@700,152") || first_like.contains("@700,600"));
}
