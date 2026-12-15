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
