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
