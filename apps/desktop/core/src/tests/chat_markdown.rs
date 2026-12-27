use super::*;

#[test]
fn renders_markdown_and_drops_scripts() {
    let html = to_html("**hi** <script>alert(1)</script> [x](javascript:alert(1))");
    assert!(html.contains("<strong>hi</strong>"));
    assert!(!html.contains("script"));
    assert!(!html.contains("javascript:"));
}

#[test]
fn a_reply_cannot_fake_a_row() {
    let html = to_html("x \u{E000}0\u{E000} <button data-copy=\"https://x.example\">y</button>");
    assert!(!html.contains("<button"), "{html}");
    assert!(!html.contains("data-copy"), "{html}");
    assert!(!html.contains(ROW_MARK), "{html}");
}

#[test]
fn a_file_joins_wrapped_lines_and_runs_nothing() {
    let html = file_html(
        "# Title\n\nfirst line\nsecond line\n\n```openui\nroot = Stack([])\n```\n\n<script>alert(1)</script>",
    );
    assert!(html.contains("<h1"), "{html}");
    assert!(html.contains("first line\nsecond line"), "{html}");
    assert!(html.contains("class=\"language-openui\""), "{html}");
    assert!(!html.contains("<script"), "{html}");
}
