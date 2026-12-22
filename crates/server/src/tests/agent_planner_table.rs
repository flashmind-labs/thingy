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
