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

#[test]
fn svg_and_3d_wait_for_closing_fence_and_stay_source_in_user_prompts() {
    for (tag, expected) in [
        ("svg", "svg"),
        ("SVG", "svg"),
        ("3d", "3d"),
        ("scene3d", "3d"),
    ] {
        let open = format!("```{tag}\n<svg></svg>\n");
        let pending = super::to_html(&open);
        assert!(
            pending.contains(&format!("class=\"language-{expected}-pending\"")),
            "{pending}"
        );

        let closed_block = format!("{open}```\n");
        let reply = super::to_html(&closed_block);
        assert!(
            reply.contains(&format!("class=\"language-{expected}\"")),
            "{reply}"
        );

        let user = super::prompt_html(&closed_block);
        assert!(
            user.contains(&format!("class=\"language-{expected}-source\"")),
            "{user}"
        );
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
fn a_link_to_an_ipv6_address_stays_a_link() {
    let html = to_html("[docs](http://[fd00::1]:8080/a%5Db/) and [b](https://[fd00::2]/)");
    assert!(
        html.contains(r#"href="http://[fd00::1]:8080/a%5Db/""#),
        "{html}"
    );
    assert!(html.contains(r#"href="https://[fd00::2]/""#), "{html}");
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
fn links_an_address_in_inline_code() {
    let url = "http://[2001:db8::1]:8791/desktop/index.html#board";
    let linked = format!(r#"<a href="{url}" rel="noopener noreferrer"><code>{url}</code></a>"#);

    let html = to_html(&format!("Open `{url}`."));
    assert!(html.contains(&linked), "{html}");

    // A code block that holds one address, and nothing else, links it too.
    for block in [format!("```\n{url}\n```"), format!("```text\n{url}\n```")] {
        let html = to_html(&block);
        assert!(
            html.contains(&format!(r#"<a href="{url}" rel="noopener noreferrer">"#)),
            "{html}"
        );
    }
    let html = to_html(&format!("```\n{url}\n{url}\n```"));
    assert!(!html.contains("<a "), "{html}");

    let html = to_html(&format!("Open {url}."));
    assert!(
        html.contains(&format!(
            r#"<a href="{url}" rel="noopener noreferrer">{url}</a>."#
        )),
        "{html}"
    );
    let html = to_html("[`https://a.com`](https://b.com)");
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
fn leaves_every_kind_of_code_alone() {
    for code in [
        "~~~\n\\[x\\] costs $5\n~~~\n",
        "````\n```\n\\[x\\] costs $5\n```\n````\n",
        "> ```\n> \\[x\\] costs $5\n> ```\n",
        "``a ` \\(x\\) costs $5``\n",
    ] {
        assert_eq!(dollar_delimiters(code), code);
    }
    // Text after a closed fence is still read.
    assert!(to_html("~~~\ncode\n~~~\n\\(x\\)").contains("<math"));
    assert!(to_html("````\n```\n````\n\\(x\\)").contains("<math"));
    // A lone backtick is text, so the math after it still renders.
    assert!(to_html(r"a ` then \(x\)").contains("<math"));
}

#[test]
fn latex_spaces_are_spaces() {
    let html = to_html(r"$m > 0,\ n = 0$ and $a~b$");
    assert!(!html.contains("&amp;"), "{html}");
    assert_eq!(html.matches("<mtext>&nbsp;</mtext>").count(), 2, "{html}");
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
fn product_blocks_in_a_row_share_one_row() {
    let a = r#"{"title":"Kettle","url":"https://shop.example/k","price":"€40"}"#;
    let b = r#"{"title":"Toaster","url":"https://shop.example/t"}"#;
    let html = to_html(&format!(
        "Two picks:\n\n```product\n{a}\n```\n\n```product\n{b}\n```\n\nThe kettle is better."
    ));
    assert_eq!(html.matches("class=\"dprods\"").count(), 1, "{html}");
    assert_eq!(html.matches("class=\"dprod\"").count(), 2, "{html}");
    assert!(html.contains("<p>The kettle is better.</p>"), "{html}");
    assert!(!html.contains(ROW_MARK), "{html}");
    assert!(!html.contains("<pre>"), "{html}");

    let apart = to_html(&format!("```product\n{a}\n```\nand\n```product\n{b}\n```"));
    assert_eq!(apart.matches("class=\"dprods\"").count(), 2, "{apart}");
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
fn bad_latex_shows_as_code() {
    let html = to_html(r"see $\frac{1$ here");
    assert!(!html.contains("<math"), "{html}");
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
fn native_reply_reads_math_and_prices() {
    assert_eq!(native_reply(r"so \(x\) holds"), "so $x$ holds");
    assert_eq!(
        native_reply("it costs $5 and $10"),
        r"it costs \$5 and \$10"
    );
    assert_eq!(native_reply("\\[\ns \\ne x\n\\]"), "$$\ns \\ne x\n$$");
    assert_eq!(native_reply("$$x = 1$$\nnext"), "$$\nx = 1\n$$\nnext");
    // A formula inside a line, or inside code, stays where it is.
    assert_eq!(native_reply("a $$x$$ b"), "a $$x$$ b");
    assert_eq!(native_reply("```\n$$x$$\n```"), "```\n$$x$$\n```");
}

#[test]
fn native_reply_joins_product_rows() {
    let a = r#"{"title":"Kettle","url":"https://shop.example/k"}"#;
    let b = r#"{"title":"Toaster","url":"https://shop.example/t"}"#;
    let joined = native_reply(&format!(
        "Two picks:\n\n```product\n{a}\n```\n\n```product\n{b}\n```\n\nDone."
    ));
    assert_eq!(
        joined,
        format!("Two picks:\n\n```product\n{a}\n{b}\n```\n\nDone.")
    );

    let apart = format!("```product\n{a}\n```\nand\n```product\n{b}\n```");
    assert_eq!(native_reply(&apart), apart);
    let quoted = format!("> ```product\n> {a}\n> ```\n\n> ```product\n> {b}\n> ```");
    assert_eq!(native_reply(&quoted), quoted);
    // A block still streaming in after a whole one joins it too.
    let streaming = native_reply(&format!("```product\n{a}\n```\n\n```product\n{{\"ti"));
    assert_eq!(streaming, format!("```product\n{a}\n{{\"ti"));
}

#[test]
fn native_reply_links_an_address_in_inline_code() {
    let url = "http://[2001:db8::1]:8791/desktop/index.html#board";
    assert_eq!(
        native_reply(&format!("Open `{url}`.")),
        format!("Open [`{url}`](<{url}>).")
    );
    let linked = "[`https://a.com`](https://b.com) and `see https://b.com`";
    assert_eq!(native_reply(linked), linked);
    assert_eq!(code_block_link("text", &format!("{url}\n")), Some(url));
    assert_eq!(code_block_link("sh", url), None);
    assert_eq!(code_block_link("", &format!("{url}\n{url}")), None);
}

#[test]
fn native_prompt_keeps_its_line_breaks() {
    assert_eq!(
        native_prompt("first line\nsecond line  \nthird\n\n```rust\nfn main() {}\n```"),
        // Two spaces already end a line with a break.
        "first line\\\nsecond line  \nthird\n\n```rust\nfn main() {}\n```"
    );
    let products = "```product\n{}\n```\n\n```product\n{}\n```";
    assert_eq!(native_prompt(products), products);
}

#[test]
fn native_reply_leaves_out_html() {
    assert_eq!(
        native_reply("**hi** <script>alert(1)</script> [x](y)"),
        "**hi**  [x](y)"
    );
    assert_eq!(
        native_reply("x \u{E000}0\u{E000} <button data-copy=\"https://x.example\">y</button>"),
        "x 0 y"
    );
    assert_eq!(
        native_reply("<div>\n<script>\nbad()\n</script>\n</div>\n\nok"),
        "\nok"
    );
    assert_eq!(native_reply("`<b>` and a < b"), "`<b>` and a < b");
}
