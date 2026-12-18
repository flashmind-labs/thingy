use super::*;

fn blocked(html: &str) -> CleanEmail {
    clean_email_html(html, Pictures::Blocked)
}

#[test]
fn nothing_that_runs_or_submits_stays() {
    let html = r#"<p onclick="steal()">Hi</p><script>steal()</script>
        <form action="https://evil.example/"><input name="pw"><button>Go</button></form>
        <iframe src="https://evil.example/"></iframe><object data="x"></object>
        <a href="javascript:steal()">bad</a><a href="data:text/html,x">data</a><meta http-equiv="refresh" content="0;url=https://evil.example/">
        <base href="https://evil.example/"><link rel="stylesheet" href="https://evil.example/a.css">"#;
    let clean = blocked(html).html;

    for gone in [
        "script",
        "steal",
        "<form",
        "<input",
        "<button",
        "<iframe",
        "<object",
        "javascript:",
        "<meta",
        "<base",
        "<link",
        "onclick",
        "data:text",
    ] {
        assert!(!clean.contains(gone), "{gone} in {clean}");
    }

    assert!(clean.contains("<p>Hi</p>"), "{clean}");
}

#[test]
fn remote_pictures_wait_until_shown() {
    let html = r#"<img src="https://track.example/p.gif" width="1"><img src="data:image/png;base64,AAAA"><img src="cid:logo">"#;
    let shut = blocked(html);
    assert!(shut.remote);
    assert!(!shut.html.contains("track.example"), "{}", shut.html);
    assert!(shut.html.contains("data:image/png;base64,AAAA"));
    assert!(!shut.html.contains("cid:"));

    let shown = clean_email_html(html, Pictures::Shown);
    assert!(shown.html.contains("https://track.example/p.gif"));
    assert!(shown.remote);
}

#[test]
fn remote_backgrounds_and_imports_load_nothing_until_shown() {
    let html = r#"<style>@import url(https://x.example/a.css); .h { background: url('https://x.example/bg.png') }</style>
        <table><tr><td style="background-image:url(//x.example/td.png); color: red">Hi</td></tr></table>"#;
    let shut = blocked(html);
    assert!(shut.remote);
    assert!(!shut.html.contains("x.example"), "{}", shut.html);
    assert!(shut.html.contains("color: red"), "{}", shut.html);
    assert!(shut.html.contains("<style>"), "{}", shut.html);

    let shown = clean_email_html(html, Pictures::Shown);
    assert!(shown.html.contains("https://x.example/bg.png"));
    // An import loads CSS, never only a picture, so it goes either way.
    assert!(!shown.html.contains("a.css"), "{}", shown.html);
}

#[test]
fn an_email_without_remote_pictures_says_so() {
    let clean = blocked(
        r#"<table bgcolor="white"><tr><td align="center"><a href="https://example.com/">Read</a></td></tr></table>"#,
    );
    assert!(!clean.remote);
    assert!(clean.html.contains(r#"bgcolor="white""#), "{}", clean.html);
    assert!(
        clean.html.contains(r#"href="https://example.com/""#),
        "{}",
        clean.html
    );
    assert!(clean.html.contains("noopener"), "{}", clean.html);
}

#[test]
fn a_whole_document_keeps_its_body_and_drops_its_title() {
    let clean = blocked("<html><head><title>Secret title</title><style>p{color:red}</style></head><body><p>Body</p></body></html>").html;
    assert!(!clean.contains("Secret title"), "{clean}");
    assert!(clean.contains("<p>Body</p>"), "{clean}");
}

#[test]
fn a_text_email_stays_text() {
    let view = EmailView::from(Email {
        subject: "Hi".into(),
        from: "a@example.com".into(),
        to: String::new(),
        cc: String::new(),
        date: None,
        body: EmailBody::Text {
            text: "<b>not html</b>".into(),
        },
        attachments: Vec::new(),
    });
    assert_eq!(
        view.body,
        EmailViewBody::Text {
            text: "<b>not html</b>".into()
        }
    );
}
