use super::*;
use crate::desktop::tables::Frame;

fn node(role: &str, title: Option<&str>, handle: u32, children: Vec<Node<u32>>) -> Node<u32> {
    Node {
        role: role.into(),
        title: title.map(str::to_owned),
        enabled: true,
        visible: true,
        children,
        handle,
        ..Node::default()
    }
}

#[test]
fn containers_drop_out_and_controls_are_numbered() {
    let mut field = node("AXTextField", None, 4, vec![]);
    field.description = Some("Search".into());
    field.value = Some("rust".into());
    field.focused = true;
    let mut text = node("AXStaticText", None, 5, vec![]);
    text.value = Some("3 results".into());
    let mut off = node("AXButton", Some("Next"), 6, vec![]);
    off.enabled = false;
    let hidden = Node {
        visible: false,
        ..node("AXButton", Some("Hidden"), 7, vec![])
    };
    let window = node(
        "AXWindow",
        Some("Docs"),
        1,
        vec![node(
            "AXGroup",
            None,
            2,
            vec![
                node("AXButton", Some("Back"), 3, vec![]),
                node("AXScrollArea", None, 8, vec![field, text]),
                off,
                hidden,
            ],
        )],
    );
    let compact = compact(window, 10);
    assert_eq!(
        compact.text,
        "window \"Docs\"\n  \
             [1] button \"Back\"\n  \
             [2] text field \"Search\" value=\"rust\" (focused)\n  \
             text \"3 results\"\n  \
             [3] button \"Next\" (disabled)"
    );
    assert_eq!(compact.handles, [3, 4, 6]);
    assert!(!compact.truncated);
}

#[test]
fn a_pressable_element_is_numbered_whatever_its_role() {
    let mut image = node("AXImage", Some("Avatar"), 2, vec![]);
    image.pressable = true;
    let compact = compact(node("AXWindow", None, 1, vec![image]), 10);
    assert_eq!(compact.text, "window\n  [1] image \"Avatar\"");
}

#[test]
fn long_trees_are_cut_at_the_limit() {
    let buttons = (0..50)
        .map(|i| node("AXButton", Some(&format!("b{i}")), i, vec![]))
        .collect();
    let compact = compact(node("AXWindow", Some("w"), 99, buttons), 5);
    assert_eq!(compact.handles.len(), 5);
    assert!(compact.truncated);
}

#[test]
fn a_numbered_element_ends_with_its_centre() {
    let mut save = node("AXButton", Some("Save"), 2, vec![]);
    save.frame = Some(Frame {
        x: 724.4,
        y: 133.6,
        width: 20.0,
        height: 20.0,
    });
    let mut text = node("AXStaticText", None, 3, vec![]);
    text.value = Some("Draft".into());
    text.frame = Some(Frame {
        x: 0.0,
        y: 0.0,
        width: 20.0,
        height: 20.0,
    });
    let window = node("AXWindow", Some("Docs"), 1, vec![save, text]);
    let compact = compact(window, 10);
    assert_eq!(
        compact.text,
        "window \"Docs\"\n  [1] button \"Save\" @734,144\n  text \"Draft\""
    );
}

fn at(mut node: Node<u32>, x: f64, y: f64) -> Node<u32> {
    node.frame = Some(Frame {
        x: x - 10.0,
        y: y - 0.5,
        width: 20.0,
        height: 1.0,
    });
    node
}

/// A post as X's timeline lists it: author links, its text and its row of
/// buttons, every control centred at height `y`.
fn post(author: &str, text: &str, likes: &str, y: f64, handles: &mut u32) -> Node<u32> {
    let mut next = |role: &str, title: &str| {
        *handles += 1;
        at(node(role, Some(title), *handles, vec![]), 600.0, y)
    };
    let mut body = next("AXStaticText", "");
    body.title = None;
    body.value = Some(text.into());
    let mut controls = vec![
        next("AXLink", &format!("@{author}")),
        next("AXLink", author),
        next("AXPopUpButton", "Verified account"),
        next("AXLink", "3h"),
        next("AXPopUpButton", "More"),
        body,
        next("AXLink", "Image"),
        next("AXButton", "88 Replies. Reply"),
        next("AXCheckBox", "372 reposts. Repost"),
        next("AXCheckBox", &format!("{likes} Likes. Like")),
        next("AXButton", "Explain this post"),
        next("AXCheckBox", "Bookmark"),
        next("AXPopUpButton", "Share"),
    ];
    // Quoted posts and videos bring a dozen more controls.
    controls.extend((0..12).map(|i| next("AXButton", &format!("Play {i}"))));
    *handles += 1;
    node("AXGroup", None, *handles, controls)
}

#[test]
fn a_long_timeline_keeps_the_post_in_view() {
    let mut handles = 1000;
    let toolbar = (0..35)
        .map(|i| {
            at(
                node("AXButton", Some(&format!("Tab {i}")), i, vec![]),
                20.0 * f64::from(i),
                93.0,
            )
        })
        .collect();
    // Chrome reports posts scrolled above the view as slivers on its top
    // edge, and the timeline keeps several of them.
    let mut posts: Vec<_> = (0..6)
        .map(|i| {
            post(
                &format!("above{i}"),
                "an older post",
                "12",
                152.0,
                &mut handles,
            )
        })
        .collect();
    posts.push(post(
        "Stacey Moore",
        "the chart everyone is talking about",
        "2.7K",
        900.0,
        &mut handles,
    ));
    posts.extend((0..3).map(|i| {
        post(
            &format!("below{i}"),
            "a newer post",
            "5",
            1745.0,
            &mut handles,
        )
    }));
    let mut page = node("AXWebArea", Some("Home / X"), 99, posts);
    page.frame = Some(Frame {
        x: 0.0,
        y: 146.0,
        width: 1470.0,
        height: 1600.0,
    });
    let window = node(
        "AXWindow",
        Some("Home / X - Google Chrome"),
        1,
        vec![node("AXToolbar", None, 2, toolbar), page],
    );

    let compact = compact(window, 150);

    assert!(compact.truncated);
    assert_eq!(compact.handles.len(), 150);
    let line = |name: &str| {
        compact
            .text
            .lines()
            .find(|line| line.contains(name))
            .unwrap_or_else(|| panic!("{name} is not listed:\n{}", compact.text))
    };
    assert!(
        line("\"2.7K Likes. Like\" @600,900")
            .trim_start()
            .starts_with('[')
    );
    assert!(line("\"Stacey Moore\"").trim_start().starts_with('['));
    line("the chart everyone is talking about");
    line("\"Tab 0\"");
    // Numbers follow the page from top to bottom.
    let author = compact.text.find("\"Stacey Moore\"");
    let like = compact.text.find("\"2.7K Likes. Like\"");
    assert!(author < like);
}

#[test]
fn without_a_page_the_list_keeps_tree_order() {
    let buttons = (0..10)
        .map(|i| {
            at(
                node("AXButton", Some(&format!("b{i}")), i, vec![]),
                10.0,
                1000.0 - f64::from(i),
            )
        })
        .collect();
    let compact = compact(node("AXWindow", Some("w"), 99, buttons), 3);
    assert_eq!(compact.handles, [0, 1, 2]);
}

#[test]
fn the_focused_element_reads_as_a_line_with_what_a_field_holds() {
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        focused(
            "AXTextField",
            [&None, &some("Address and search bar"), &some("github.com")]
        ),
        "text field \"Address and search bar\" = \"github.com\""
    );
    assert_eq!(
        focused(
            "AXSecureTextField",
            [&some("Password"), &None, &some("hunter2")]
        ),
        "secure text field \"Password\""
    );
    assert_eq!(
        focused("AXButton", [&some("Save"), &None, &None]),
        "button \"Save\""
    );
}
