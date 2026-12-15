use super::*;

#[test]
fn a_key_press_reads_the_way_people_write_it() {
    let press: KeyPress = "Shift+CMD+t".parse().unwrap();
    assert_eq!(press.to_string(), "cmd+shift+t");
    assert_eq!("cmd++".parse::<KeyPress>().unwrap().key, "+");
    assert_eq!("esc".parse::<KeyPress>().unwrap().key, "escape");
    assert!("hyper+a".parse::<KeyPress>().is_err());
    assert!("cmd+".parse::<KeyPress>().is_err());
}

#[tokio::test]
async fn frames_go_both_ways_and_a_finished_stream_reads_as_none() {
    let (mut a, mut b) = tokio::io::duplex(1024);
    let sent = Request::Click {
        target: Target::Element { index: 12 },
        button: MouseButton::Left,
        count: 1,
    };

    write_frame(&mut a, &sent).await.unwrap();
    write_frame(
        &mut a,
        &Request::Begin {
            goal: "Reply to Ana".into(),
        },
    )
    .await
    .unwrap();
    drop(a);

    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(
        read_frame::<Request>(&mut b).await.unwrap(),
        Some(Request::Begin {
            goal: "Reply to Ana".into()
        })
    );
    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), None);
}

#[tokio::test]
async fn a_frame_past_the_limit_is_refused() {
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&(MAX_FRAME as u32 + 1).to_be_bytes())
        .await
        .unwrap();
    assert!(read_frame::<Reply>(&mut b).await.is_err());
}

#[tokio::test]
async fn browser_requests_and_their_replies_go_both_ways() {
    let (mut a, mut b) = tokio::io::duplex(4096);
    let sent = Request::BrowserType {
        tab: Some(TabId(41)),
        element: ElementRef(3),
        text: "ci".into(),
        submit: true,
    };
    let page = Reply::Page(Page {
        tab: TabId(41),
        title: "Pulls".into(),
        url: "https://example.com/pulls".into(),
        text: "[3] textbox \"Filter\"".into(),
        truncated: false,
    });

    write_frame(&mut a, &sent).await.unwrap();
    write_frame(&mut a, &page).await.unwrap();
    write_frame(
        &mut a,
        &Reply::Failed {
            reason: "off".into(),
            missing: Some(Permission::ChromeJavaScript),
        },
    )
    .await
    .unwrap();

    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(read_frame::<Reply>(&mut b).await.unwrap(), Some(page));
    assert!(matches!(
        read_frame::<Reply>(&mut b).await.unwrap(),
        Some(Reply::Failed {
            missing: Some(Permission::ChromeJavaScript),
            ..
        })
    ));
}

#[tokio::test]
async fn connect_app_goes_through_and_add_defaults_to_false() {
    let (mut a, mut b) = tokio::io::duplex(1024);
    let sent = Request::ConnectApp {
        slug: "fastmail".into(),
        add: true,
    };
    write_frame(&mut a, &sent).await.unwrap();
    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));

    #[derive(Serialize)]
    enum Bare {
        ConnectApp { slug: String },
    }
    let bare = Bare::ConnectApp {
        slug: "fastmail".into(),
    };
    write_frame(&mut a, &bare).await.unwrap();
    assert_eq!(
        read_frame::<Request>(&mut b).await.unwrap(),
        Some(Request::ConnectApp {
            slug: "fastmail".into(),
            add: false,
        })
    );
}

#[test]
fn a_brew_name_cannot_be_an_option_or_carry_a_path() {
    assert_eq!("ripgrep".parse::<BrewName>().unwrap().as_ref(), "ripgrep");
    assert!("python@3.12".parse::<BrewName>().is_ok());
    assert!("visual-studio-code".parse::<BrewName>().is_ok());
    assert!("-v".parse::<BrewName>().is_err());
    assert!("--HEAD".parse::<BrewName>().is_err());
    assert!("user/tap/thing".parse::<BrewName>().is_err());
    assert!("rip grep".parse::<BrewName>().is_err());
    assert!("Ripgrep".parse::<BrewName>().is_err());
    assert!("".parse::<BrewName>().is_err());
}

#[tokio::test]
async fn a_brew_request_with_a_bad_name_does_not_decode() {
    let (mut a, mut b) = tokio::io::duplex(1024);
    let sent = Request::BrewInstall {
        name: "ripgrep".parse().unwrap(),
        cask: false,
    };

    write_frame(&mut a, &sent).await.unwrap();
    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));

    #[derive(Serialize)]
    enum Forged {
        BrewInstall { name: String, cask: bool },
    }
    write_frame(
        &mut a,
        &Forged::BrewInstall {
            name: "--force".into(),
            cask: false,
        },
    )
    .await
    .unwrap();
    assert!(read_frame::<Request>(&mut b).await.is_err());
}

#[test]
fn a_tree_from_an_app_without_tables_reads_with_no_table() {
    #[derive(serde::Serialize)]
    struct OldTree {
        app: &'static str,
        window: Option<&'static str>,
        text: &'static str,
        elements: u32,
        truncated: bool,
    }
    let old = OldTree {
        app: "Notes",
        window: None,
        text: "[1] button \"Save\"",
        elements: 1,
        truncated: false,
    };
    let bytes = rmp_serde::to_vec_named(&old).unwrap();
    let tree: Tree = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(tree.table, None);
    assert_eq!(tree.elements, 1);
}

#[tokio::test]
async fn an_act_and_its_reply_go_both_ways() {
    let (mut a, mut b) = tokio::io::duplex(4096);
    let sent = Request::Act {
        action: Box::new(Request::Click {
            target: Target::Ref {
                table: TableId(7),
                index: 3,
            },
            button: MouseButton::Left,
            count: 1,
        }),
        settle_ms: 1500,
        max_elements: 150,
    };
    let reply = Reply::Acted(Acted {
        detail: "Pressed [3] \"Save\".".into(),
        screen: None,
        changed: true,
        timing: ActTiming {
            act_ms: 4,
            settle_ms: 120,
            read_ms: 60,
        },
    });

    write_frame(&mut a, &sent).await.unwrap();
    write_frame(&mut a, &reply).await.unwrap();
    drop(a);

    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(read_frame::<Reply>(&mut b).await.unwrap(), Some(reply));
}

#[test]
fn keys_that_close_more_than_a_tab_are_known() {
    let closes = |press: &str| press.parse::<KeyPress>().unwrap().closes_more();

    assert_eq!(closes("cmd+q"), Some(Closes::App));
    assert_eq!(closes("cmd+option+escape"), Some(Closes::App));
    assert_eq!(closes("cmd+shift+w"), Some(Closes::Window));
    assert_eq!(closes("shift+cmd+w"), Some(Closes::Window));
    assert_eq!(closes("cmd+option+w"), Some(Closes::Windows));
    assert_eq!(closes("cmd+alt+shift+w"), Some(Closes::Windows));
    assert_eq!(closes("cmd+shift+q"), Some(Closes::Session));
    assert_eq!(closes("fn+cmd+q"), Some(Closes::App));

    for one in [
        "cmd+w",
        "cmd+t",
        "cmd+shift+t",
        "ctrl+cmd+q",
        "q",
        "w",
        "cmd+l",
    ] {
        assert_eq!(closes(one), None, "{one}");
    }
}

#[test]
fn only_words_that_name_the_scope_allow_it() {
    assert!(Closes::App.asked_in("Quit Chrome"));
    assert!(Closes::App.asked_in("sal de Chrome, por favor"));
    assert!(Closes::Window.asked_in("close this window"));
    assert!(Closes::Window.asked_in("cierra la ventana"));
    assert!(Closes::Window.asked_in("quit it"));
    assert!(Closes::Windows.asked_in("close all the windows"));
    assert!(Closes::Windows.asked_in("close the windows"));
    assert!(Closes::Session.asked_in("log out of the Mac"));
    assert!(Closes::Session.asked_in("cerrar sesión"));

    for words in [
        "Close GitHub.",
        "Close it. Okay.",
        "Now close this screen.",
        "close the tab",
        "close all my tabs",
        "exit full screen",
        "",
    ] {
        assert!(!Closes::App.asked_in(words), "{words}");
        assert!(!Closes::Window.asked_in(words), "{words}");
        assert!(!Closes::Windows.asked_in(words), "{words}");
        assert!(!Closes::Session.asked_in(words), "{words}");
    }

    // A window is not every window, nor the app.
    assert!(!Closes::Windows.asked_in("close the window"));
    assert!(!Closes::App.asked_in("close the window"));
}
