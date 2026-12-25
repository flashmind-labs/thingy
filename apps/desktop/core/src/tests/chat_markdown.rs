#[test]
fn mermaid_waits_for_its_closing_fence() {
    for fence in ["```", "~~~~"] {
        let block = format!("{fence}mermaid\nflowchart LR\n A-->B\n");
        assert!(super::to_html(&block).contains("language-mermaid-pending"));
        let html = super::to_html(&format!("{block}{fence}\n"));
        assert!(html.contains("class=\"language-mermaid\""), "{html}");
        assert!(html.contains("A--&gt;B"), "{html}");
    }
}

use super::*;

#[test]
fn openui_marks_streaming_until_closed() {
    for fence in ["```", "~~~~"] {
        for tag in ["openui", "openui-lang"] {
            let block = format!("{fence}{tag}\nroot = Stack([head])\nhead = Heading(\"Status\")\n");
            let pending = super::to_html(&block);
            assert!(
                pending.contains("class=\"language-openui-streaming\""),
                "{pending}"
            );
            let done = super::to_html(&format!("{block}{fence}\n"));
            assert!(done.contains("class=\"language-openui\""), "{done}");
            assert!(done.contains("root = Stack([head])"), "{done}");
        }
    }
}

#[test]
fn renders_markdown_and_drops_scripts() {
    let html = to_html("**hi** <script>alert(1)</script> [x](javascript:alert(1))");
    assert!(html.contains("<strong>hi</strong>"));
    assert!(!html.contains("script"));
    assert!(!html.contains("javascript:"));
}

#[test]
fn links_bare_addresses() {
    let html = to_html(
        "Join at https://zoom.us/j/9611?pwd=9k1o_HI.1. (see https://en.wikipedia.org/wiki/Foo_(bar))",
    );
    assert!(
            html.contains(r#"<a href="https://zoom.us/j/9611?pwd=9k1o_HI.1" rel="noopener noreferrer">https://zoom.us/j/9611?pwd=9k1o_HI.1</a>. "#),
            "{html}"
        );
    assert!(
        html.contains(r#">https://en.wikipedia.org/wiki/Foo_(bar)</a>)"#),
        "{html}"
    );
    let html =
        to_html("[site](https://a.com) and `see https://b.com`\n\n```sh\ncurl https://c.com\n```");
    assert_eq!(html.matches("<a ").count(), 1, "{html}");
}

#[test]
fn renders_math_in_every_delimiter() {
    for source in [
        "so $A = [s]B$ holds",
        r"so \(A = [s]B\) holds",
        "$$s = \\text{clamp}(x), \\qquad A = [s]B$$",
        "\\[\ns \\ne x\n\\]",
    ] {
        let html = to_html(source);
        assert!(html.contains("<math"), "{source} -> {html}");
    }
    assert!(to_html("$$x$$").contains(r#"display="block""#));
}

#[test]
fn leaves_prices_and_code_alone() {
    assert!(!to_html("it costs $5 and $10").contains("<math"));
    let html = to_html("**fees: ~$4,957**, of which&nbsp;$85 is pending");
    assert!(!html.contains("<math"), "{html}");
    assert!(html.contains("<strong>fees: ~$4,957</strong>"), "{html}");
    assert!(to_html("$x$ costs $5").contains("<math"));
    assert!(to_html(r"$a$, $b$ and \$c").matches("<math").count() == 2);
    assert!(!to_html(r"`\(x\)` and `$y$`").contains("<math"));
    assert!(!to_html("```\n\\[x\\]\n```").contains("<math"));
}

#[test]
fn math_is_cleaned_too() {
    let html = to_html(
        r#"$\operatorname{<img src=x onerror=alert(1)>}$ <math><mi onclick="x" style="position:fixed">a</mi></math>"#,
    );
    assert!(html.contains("<math"), "{html}");
    assert!(!html.contains("onerror"), "{html}");
    assert!(!html.contains("onclick"), "{html}");
    assert!(!html.contains("position"), "{html}");
    let colored = to_html(r"$\color{red}{a}$");
    assert!(colored.contains("style=\"color: rgb("), "{colored}");
}

#[test]
fn bad_product_shows_as_code_unless_still_streaming() {
    let html = to_html("```product\n{\"title\": oops}\n```");
    assert!(html.contains("<pre>"), "{html}");
    assert!(!html.contains("dprod"), "{html}");

    let streaming = to_html("Picks:\n\n```product\n{\"title\":\"Ket");
    assert!(streaming.contains("dprod pending"), "{streaming}");
    assert!(!streaming.contains("<pre>"), "{streaming}");

    let quoted = to_html("> ```product\n> {\"title\": oops}\n> ```");
    assert!(quoted.contains("<pre>"), "{quoted}");
    assert!(!quoted.contains("dprod"), "{quoted}");
}

#[test]
fn a_reply_cannot_fake_a_row() {
    let html = to_html("x \u{E000}0\u{E000} <button data-copy=\"https://x.example\">y</button>");
    assert!(!html.contains("<button"), "{html}");
    assert!(!html.contains("data-copy"), "{html}");
    assert!(!html.contains(ROW_MARK), "{html}");
}

#[test]
fn a_prompt_keeps_its_line_breaks_and_draws_fences_as_code() {
    let html =
        prompt_html("first line\nsecond line\n\n```rust\nfn main() {}\n```\n\nuse `x` and **y**");
    assert!(html.contains("first line<br>\nsecond line"), "{html}");
    assert!(
        html.contains("<pre><code class=\"language-rust\">fn main() {}\n</code></pre>"),
        "{html}"
    );
    assert!(html.contains("<code>x</code>"), "{html}");
    assert!(html.contains("<strong>y</strong>"), "{html}");
    assert!(!html.contains("```"), "{html}");
}

#[test]
fn a_prompt_leaves_reply_fences_as_code_and_drops_scripts() {
    let html = prompt_html(
        "```product\n{\"title\":\"x\"}\n```\n\n```mermaid\nflowchart LR\n```\n\n```openui\nroot = Stack([])\n\n<script>alert(1)</script>",
    );
    assert!(html.contains("class=\"language-product\""), "{html}");
    assert!(html.contains("class=\"language-mermaid-source\""), "{html}");
    assert!(!html.contains("language-mermaid\""), "{html}");
    assert!(html.contains("class=\"language-openui\""), "{html}");
    assert!(!html.contains("openui-streaming"), "{html}");
    assert!(!html.contains("<script"), "{html}");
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
