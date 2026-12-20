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
            holds: true,
            work: None,
        },
    )
    .await
    .unwrap();
    drop(a);

    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(
        read_frame::<Request>(&mut b).await.unwrap(),
        Some(Request::Begin {
            goal: "Reply to Ana".into(),
            holds: true,
            work: None,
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

#[tokio::test]
async fn a_pushed_screen_goes_through_and_an_unknown_cause_reads_as_other() {
    let (mut a, mut b) = tokio::io::duplex(8192);
    let pushed = Push::Screen(ScreenUpdate {
        seq: 4,
        tree: Tree {
            app: "Google Chrome".into(),
            window: Some("GitHub".into()),
            text: "[1] text field \"Address and search bar\" @300,40".into(),
            elements: 1,
            truncated: false,
            table: Some(TableId(9)),
        },
        focused: Some("text field \"Address and search bar\" = \"github.com\"".into()),
        url: Some("https://github.com/".into()),
        loading: true,
        noticed: vec![Noticed::Title, Noticed::Pixels],
        frame: Some(Frame {
            seq: 2,
            jpeg: vec![0xff, 0xd8, 0xff, 0xd9],
            width: 1280,
            height: 800,
            display: Display {
                x: 0.0,
                y: 0.0,
                width: 1512.0,
                height: 945.0,
            },
        }),
        held: None,
    });

    write_frame(&mut a, &pushed).await.unwrap();
    drop(a);
    assert_eq!(read_frame::<Push>(&mut b).await.unwrap(), Some(pushed));

    #[derive(serde::Serialize)]
    enum Later {
        Scrolled,
    }
    let bytes = rmp_serde::to_vec_named(&vec![Later::Scrolled]).unwrap();
    let noticed: Vec<Noticed> = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(noticed, vec![Noticed::Other]);
}

#[test]
fn a_screen_update_from_an_app_that_sends_only_the_tree_reads() {
    #[derive(serde::Serialize)]
    struct Bare {
        seq: u64,
        tree: Tree,
    }
    let tree = Tree {
        app: "Notes".into(),
        window: None,
        text: String::new(),
        elements: 0,
        truncated: false,
        table: None,
    };
    let bytes = rmp_serde::to_vec_named(&Bare {
        seq: 1,
        tree: tree.clone(),
    })
    .unwrap();
    let update: ScreenUpdate = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(update.tree, tree);
    assert_eq!(update.focused, None);
    assert!(!update.loading);
    assert!(update.noticed.is_empty());
    assert_eq!(update.frame, None);
}

#[test]
fn a_server_released_before_pictures_reads_an_update_that_carries_one() {
    #[derive(Debug, serde::Deserialize)]
    struct Older {
        seq: u64,
        tree: Tree,
        #[serde(default)]
        noticed: Vec<Noticed>,
    }
    let update = ScreenUpdate {
        seq: 3,
        tree: Tree {
            app: "Notes".into(),
            window: None,
            text: String::new(),
            elements: 0,
            truncated: false,
            table: Some(TableId(1)),
        },
        focused: None,
        url: None,
        loading: false,
        noticed: vec![Noticed::Pixels],
        frame: Some(Frame {
            seq: 1,
            jpeg: vec![1, 2, 3],
            width: 2,
            height: 1,
            display: Display::default(),
        }),
        held: None,
    };
    let bytes = rmp_serde::to_vec_named(&update).unwrap();
    let older: Older = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(older.seq, 3);
    assert_eq!(older.tree, update.tree);
    assert_eq!(older.noticed, vec![Noticed::Pixels]);
}

#[tokio::test]
async fn a_command_and_how_it_ran_go_both_ways() {
    let (mut a, mut b) = tokio::io::duplex(4096);
    let sent = Request::RunCommand {
        command: "ls -la".into(),
        cwd: Some("/tmp".into()),
        timeout_secs: 120,
    };
    let reply = Reply::Ran(CommandRun {
        exit_code: Some(0),
        stdout: "total 0".into(),
        stderr: String::new(),
        timed_out: false,
    });

    write_frame(&mut a, &sent).await.unwrap();
    write_frame(&mut a, &reply).await.unwrap();
    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(read_frame::<Reply>(&mut b).await.unwrap(), Some(reply));

    // The names on the wire, and a request with no folder.
    #[derive(Serialize)]
    enum Bare {
        RunCommand { command: String, timeout_secs: u64 },
    }
    write_frame(
        &mut a,
        &Bare::RunCommand {
            command: "pwd".into(),
            timeout_secs: 5,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        read_frame::<Request>(&mut b).await.unwrap(),
        Some(Request::RunCommand {
            command: "pwd".into(),
            cwd: None,
            timeout_secs: 5,
        })
    );
}

#[tokio::test]
async fn a_command_with_secrets_and_its_tunnel_go_both_ways() {
    let (mut a, mut b) = tokio::io::duplex(4096);
    let key = TunnelKey::generate();
    let sent = Request::RunWithSecrets {
        command: "gh api user".into(),
        cwd: None,
        timeout_secs: 60,
        secrets: SecretsProxy {
            tunnel: key.clone(),
            placeholders: [("GITHUB_TOKEN".to_owned(), "thingy-secret-x".to_owned())].into(),
            ca_pem: "-----BEGIN CERTIFICATE-----".into(),
        },
    };
    let opened = MacStream::Tunnel { key: key.clone() };

    write_frame(&mut a, &sent).await.unwrap();
    write_frame(&mut a, &opened).await.unwrap();
    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(read_frame::<MacStream>(&mut b).await.unwrap(), Some(opened));

    // Two keys differ, and neither shows in a log.
    assert_ne!(key, TunnelKey::generate());
    assert_eq!(format!("{key:?}"), "TunnelKey(..)");
}

#[tokio::test]
async fn a_file_read_and_its_bytes_go_both_ways() {
    let (mut a, mut b) = tokio::io::duplex(4096);
    let sent = Request::ReadFile {
        path: "~/Desktop/report.pdf".into(),
    };
    let reply = Reply::File(MacFile {
        name: "report.pdf".into(),
        data: b"%PDF-1.7".to_vec(),
    });

    write_frame(&mut a, &sent).await.unwrap();
    write_frame(&mut a, &reply).await.unwrap();
    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(read_frame::<Reply>(&mut b).await.unwrap(), Some(reply));
}

#[tokio::test]
async fn a_file_to_save_and_where_it_went_go_both_ways() {
    let (mut a, mut b) = tokio::io::duplex(4096);
    let sent = Request::SaveFile {
        path: "~/Documents/statement.pdf".into(),
        data: FileBytes(b"%PDF-1.7".to_vec()),
        overwrite: true,
    };
    let reply = Reply::Saved(SavedFile {
        path: "/Users/someone/Documents/statement.pdf".into(),
        size: 8,
    });

    write_frame(&mut a, &sent).await.unwrap();
    write_frame(&mut a, &reply).await.unwrap();
    assert_eq!(read_frame::<Request>(&mut b).await.unwrap(), Some(sent));
    assert_eq!(read_frame::<Reply>(&mut b).await.unwrap(), Some(reply));
    assert_eq!(format!("{:?}", FileBytes(vec![0; 3])), "3 bytes");
}

/// `SaveFile` as a server that leaves out `overwrite` sends it.
#[derive(Serialize)]
enum BareSave {
    SaveFile {
        path: PathBuf,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
}

#[test]
fn a_save_without_overwrite_keeps_an_existing_file() {
    let bytes = rmp_serde::to_vec_named(&BareSave::SaveFile {
        path: "/tmp/a.txt".into(),
        data: b"hi".to_vec(),
    })
    .unwrap();

    assert_eq!(
        rmp_serde::from_slice::<Request>(&bytes).unwrap(),
        Request::SaveFile {
            path: "/tmp/a.txt".into(),
            data: FileBytes(b"hi".to_vec()),
            overwrite: false,
        }
    );
}

/// `Begin` as apps released before `holds` read it.
#[derive(Debug, PartialEq, Deserialize)]
enum OldRequest {
    Begin { goal: String },
}

/// `Begin` as servers released before `holds` send it.
#[derive(Serialize)]
enum OldBegin {
    Begin { goal: String },
}

#[test]
fn holds_reaches_new_apps_and_old_ones_and_old_servers_hold_nothing() {
    let new = rmp_serde::to_vec_named(&Request::Begin {
        goal: "Reply to Ana".into(),
        holds: true,
        work: None,
    })
    .unwrap();
    assert_eq!(
        rmp_serde::from_slice::<OldRequest>(&new).unwrap(),
        OldRequest::Begin {
            goal: "Reply to Ana".into()
        }
    );

    let old = rmp_serde::to_vec_named(&OldBegin::Begin {
        goal: "Reply to Ana".into(),
    })
    .unwrap();
    assert_eq!(
        rmp_serde::from_slice::<Request>(&old).unwrap(),
        Request::Begin {
            goal: "Reply to Ana".into(),
            holds: false,
            work: None,
        }
    );
}

#[test]
fn work_reaches_new_apps_and_old_ones_ignore_it() {
    let background = rmp_serde::to_vec_named(&Request::Begin {
        goal: "Reply to Ana".into(),
        holds: true,
        work: Some(Work::Background),
    })
    .unwrap();
    assert_eq!(
        rmp_serde::from_slice::<OldRequest>(&background).unwrap(),
        OldRequest::Begin {
            goal: "Reply to Ana".into()
        }
    );
    assert_eq!(
        rmp_serde::from_slice::<Request>(&background).unwrap(),
        Request::Begin {
            goal: "Reply to Ana".into(),
            holds: true,
            work: Some(Work::Background),
        }
    );

    // Left to the setting, `Begin` is sent as before it had `work`.
    let unset = Request::Begin {
        goal: "Reply to Ana".into(),
        holds: true,
        work: None,
    };
    #[derive(Serialize)]
    enum HoldsBegin {
        Begin { goal: String, holds: bool },
    }
    let before = HoldsBegin::Begin {
        goal: "Reply to Ana".into(),
        holds: true,
    };
    assert_eq!(
        rmp_serde::to_vec_named(&unset).unwrap(),
        rmp_serde::to_vec_named(&before).unwrap()
    );
}

#[tokio::test]
async fn holding_goes_through_before_the_reply() {
    let (mut a, mut b) = tokio::io::duplex(1024);
    let holding = Reply::Holding { held: Held::Paused };
    let done = Reply::Done {
        detail: "Clicked.".into(),
    };

    write_frame(&mut a, &holding).await.unwrap();
    write_frame(&mut a, &done).await.unwrap();
    drop(a);

    assert_eq!(read_frame::<Reply>(&mut b).await.unwrap(), Some(holding));
    assert_eq!(read_frame::<Reply>(&mut b).await.unwrap(), Some(done));
    assert!(HOLDING_EVERY < std::time::Duration::from_secs(60));
}

#[tokio::test]
async fn pushed_access_goes_through_and_a_missing_group_reads_as_allowed() {
    let (mut a, mut b) = tokio::io::duplex(1024);
    let pushed = Push::Access(Access {
        commands: true,
        screen: false,
    });

    write_frame(&mut a, &pushed).await.unwrap();
    assert_eq!(read_frame::<Push>(&mut b).await.unwrap(), Some(pushed));

    #[derive(Serialize)]
    struct OnlyCommands {
        commands: bool,
    }
    let only_commands = rmp_serde::to_vec_named(&OnlyCommands { commands: false }).unwrap();
    let read: Access = rmp_serde::from_slice(&only_commands).unwrap();
    assert_eq!(
        read,
        Access {
            commands: false,
            screen: true,
        }
    );
    assert_eq!(Access::default(), Access::ALL);
    assert!(
        !Access {
            commands: false,
            screen: false
        }
        .any()
    );
}
