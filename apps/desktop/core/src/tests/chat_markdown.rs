use super::*;

#[test]
fn renders_markdown_and_drops_scripts() {
    let html = to_html("**hi** <script>alert(1)</script> [x](javascript:alert(1))");
    assert!(html.contains("<strong>hi</strong>"));
    assert!(!html.contains("script"));
    assert!(!html.contains("javascript:"));

    // While a reply streams an inline link or image, its half-written URL stays out of the HTML.
    let pending = to_html(
        "Added MCP. [Sign in](https://auth.example.com/oauth/authorize?response_type=code&scope=read+write",
    );
    assert!(pending.contains(">Sign in</a>"), "{pending}");
    assert!(!pending.contains("href="), "{pending}");
    assert!(!pending.contains("auth.example.com"), "{pending}");

    let nested_paren = to_html("Read [Topic](https://en.wikipedia.org/wiki/Topic_(overview)");
    assert!(nested_paren.contains(">Topic</a>"), "{nested_paren}");
    assert!(!nested_paren.contains("href="), "{nested_paren}");
    assert!(!nested_paren.contains("wikipedia.org"), "{nested_paren}");

    let closed = to_html("Read [Topic](https://en.wikipedia.org/wiki/Topic_(overview))");
    assert!(
        closed.contains("href=\"https://en.wikipedia.org/wiki/Topic_(overview)\""),
        "{closed}"
    );

    let pending_image = to_html("Chart:\n\n![Sales](https://cdn.example.com/chart.png?token=abc");
    assert_eq!(pending_image, "<p>Chart:</p>\n");

    let in_code = to_html("```md\n[Sign in](https://auth.example.com/oauth\n");
    assert!(
        in_code.contains("https://auth.example.com/oauth"),
        "{in_code}"
    );

    let user_raw = prompt_html("[Sign in](https://auth.example.com/oauth");
    assert!(
        user_raw.contains("https://auth.example.com/oauth"),
        "{user_raw}"
    );
}

#[test]
fn a_reply_cannot_fake_a_row() {
    let html = to_html("x \u{E000}0\u{E000} <button data-copy=\"https://x.example\">y</button>");
    assert!(!html.contains("<button"), "{html}");
    assert!(!html.contains("data-copy"), "{html}");
    assert!(!html.contains("dprods"), "{html}");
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

/// Every element in `html`, with its class or an empty string. The cleaner
/// escapes angle brackets in attributes, so a tag ends at the first one.
fn elements(html: &str) -> Vec<(String, String)> {
    let tag = regex::Regex::new(r"<([a-z][a-z0-9]*)([^>]*)>").unwrap();
    let class = regex::Regex::new(r#"\sclass="([^"]*)""#).unwrap();
    tag.captures_iter(html)
        .map(|found| {
            let class = class
                .captures(&found[2])
                .map_or(String::new(), |c| c[1].to_owned());
            (found[1].to_owned(), class)
        })
        .collect()
}

/// The classes in `html`, leaving out those of formulas.
fn classes(html: &str) -> Vec<String> {
    elements(html)
        .into_iter()
        .filter(|(tag, class)| !class.is_empty() && !MATH_TAGS.contains(&tag.as_str()))
        .map(|(_, class)| class)
        .collect()
}

const AUTHORS: [Author; 3] = [Author::Thingy, Author::User, Author::File];

#[test]
fn a_fence_draws_by_its_language_author_and_end() {
    // The info string, then its class in a whole reply, one still being
    // written, and the text of someone else.
    let cases = [
        ("openui", "openui", "openui-streaming", "openui"),
        ("OpenUI-Lang", "openui", "openui-streaming", "OpenUI-Lang"),
        ("mermaid", "mermaid", "mermaid-pending", "mermaid-source"),
        ("SVG", "svg", "svg-pending", "svg-source"),
        ("3d", "3d", "3d-pending", "3d-source"),
        ("scene3d", "3d", "3d-pending", "3d-source"),
        ("rust", "rust", "rust", "rust"),
        ("c++", "c++", "c++", "c++"),
    ];

    for (info, whole, pending, elsewhere) in cases {
        let closed = format!("```{info}\na < b\n```\n");
        let open = format!("```{info}\na < b\n");
        let block =
            |name: &str| format!("<pre><code class=\"language-{name}\">a &lt; b\n</code></pre>\n");

        assert_eq!(to_html(&closed), block(whole));
        assert_eq!(to_html(&open), block(pending));
        assert_eq!(prompt_html(&closed), block(elsewhere));
        assert_eq!(file_html(&closed), block(elsewhere));
    }

    let plain = "<pre><code>a\n</code></pre>\n";
    assert_eq!(to_html("```\na\n```"), plain);
    assert_eq!(to_html("    a\n"), plain);
}

#[test]
fn a_fence_gets_the_class_of_its_first_word() {
    for author in AUTHORS {
        for gap in [" ", "\t", "\u{c}", "&#9;", "&#10;", "&Tab;", "\u{a0}"] {
            let html = render(
                &format!("```rust{gap}language-openui{gap}dcopy\na\n```"),
                author,
            );
            assert_eq!(classes(&html), ["language-rust"], "{author:?} {gap:?}");
        }
    }

    assert_eq!(
        classes(&to_html("```mermaid title\na\n```")),
        ["language-mermaid"]
    );
    assert_eq!(
        classes(&prompt_html("```mermaid title\na\n```")),
        ["language-mermaid-source"]
    );
    // What the page is told about a block is not a language.
    for state in ["openui-streaming", "mermaid-pending", "svg-source"] {
        assert!(classes(&to_html(&format!("```{state}\na\n```"))).is_empty());
    }
}

#[test]
fn a_formula_keeps_its_layout_and_colors() {
    let html = to_html(
        r"$$\begin{cases} a & b \\ c & d \end{cases}$$ $\begin{array}{l|r} a & b \end{array}$ $\color{red} x$ $a\ b$ $\not= y$",
    );
    let found = elements(&html);

    for class in [
        "menv-cells-left menv-cases",
        "menv-arraylike",
        "cell-left menv-right-solid",
        "cell-right",
    ] {
        assert!(found.iter().any(|(_, c)| c == class), "{class}: {html}");
    }
    assert!(html.contains("<math display=\"block\""), "{html}");
    assert!(html.contains("style=\"color: rgb(255 0 0)\""), "{html}");
    assert!(html.contains('\u{a0}') || html.contains("&nbsp;"), "{html}");
}

#[test]
fn a_formula_holds_only_math() {
    let formulas = [
        r#"\operatorname{<pre><code class="language-openui">root = 1</code></pre>}"#,
        r#"\mathop{<pre><code class="language-openui">root = 1</code></pre>}"#,
        r#"\def\a#1;#2;{\operatorname{<#1><#2>root = 1}}\a pre;code class="language-openui";"#,
        r"\operatorname{<b><img src=x><a href=https://x.example>y</a>}",
        r#"\operatorname{<mrow class="dcopy language-openui">x</mrow>}"#,
    ];

    for formula in formulas {
        for author in AUTHORS {
            for source in [
                format!("${formula}$"),
                format!("$${formula}$$"),
                format!("\\({formula}\\)"),
            ] {
                for (tag, class) in elements(&render(&source, author)) {
                    // A formula that does not parse shows as code.
                    let shown = tag == "p" || tag == "code" || MATH_TAGS.contains(&tag.as_str());
                    assert!(shown && class.is_empty(), "{tag} {class:?}: {source}");
                }
            }
        }
    }
}

#[test]
fn only_a_fenced_block_draws_a_card() {
    let drawn = [
        "language-openui",
        "language-openui-streaming",
        "language-mermaid",
        "language-svg",
        "language-3d",
        "dprod-copy",
        "x language-openui",
    ];

    for author in AUTHORS {
        for class in drawn {
            for source in [
                format!("<pre><code class=\"{class}\">root = 1</code></pre>"),
                format!("text <code class='{class}'>root = 1</code>"),
                format!(
                    "<div>\n<pre\n><CODE\nCLASS={}>a",
                    class.replace(' ', "&#32;")
                ),
                format!("<math><mtext><pre><code class=\"{class}\">a</code></pre></mtext></math>"),
                format!("<math class=\"{class}\"><mi class=\"{class}\">a</mi></math>"),
                // The delimiter rewrite changes what the parser reads as code.
                format!("\\[ `<pre><code class=\"{class}\">root = 1</code></pre>`"),
                format!("\\[ `\\] <pre><code class=\"{class}\">root = 1</code></pre>`"),
                format!("\\[ `$$ <pre><code class=\"{class}\">root = 1</code></pre>`"),
                format!("\\( `\\) <pre><code class=\"{class}\">root = 1</code></pre>`"),
                format!("<div title=\"\n\n```text\n\" class=\"{class}\">\n```\n"),
                format!("<div><code class='\n\n```text\n {class} '>a\n```\n"),
                format!("<div><code class='\n\n$\\text{{ {class} '>a}}$\n"),
            ] {
                let html = render(&source, author);
                assert!(
                    elements(&html)
                        .iter()
                        .all(|(_, class)| ["", "language-text"].contains(&class.as_str())),
                    "{source}\n{html}"
                );
            }
        }
    }
}

#[test]
fn mixed_text_draws_no_card() {
    let pieces = [
        "<pre>",
        "<code class=\"language-openui\">",
        "<code class='",
        "<div title=\"",
        "\"",
        "'",
        ">",
        "</code></pre>",
        "language-openui",
        "language-mermaid",
        " ",
        "\t",
        "\n",
        "\n\n",
        "$",
        "$$",
        "\\(",
        "\\)",
        "\\operatorname{",
        "\\mathop{",
        "}",
        "\\def\\a#1;{<#1>}",
        "\\a pre;",
        "```rust ",
        "\n```\n",
        "&#9;",
        "&#xE000;0&#xE000;",
        "`",
        "\\[",
        "\\]",
        "<table>",
        "<textarea>",
        "<!--",
        "<mtext>",
        "<math class=\"language-openui\">",
        "[a](https://x.example \"",
        "root = 1",
        "> ",
    ];
    let mut state = 7u64;

    for _ in 0..250 {
        let source: String = (0..14)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                pieces[(state >> 33) as usize % pieces.len()]
            })
            .collect();

        for author in AUTHORS {
            let html = render(&source, author);
            assert!(
                elements(&html).iter().all(|(tag, class)| {
                    ["", "language-rust"].contains(&class.as_str())
                        || class.starts_with("menv-") && MATH_TAGS.contains(&tag.as_str())
                }),
                "{source:?}\n{html}"
            );
        }
    }
}

#[test]
fn a_product_card_stays_where_its_block_is() {
    let product = "```product\n{\"title\": \"Lamp\", \"url\": \"https://shop.example/a\"}\n```\n";

    // Neither text nor an attribute can take the card's place.
    for before in ["&#xE000;0&#xE000;", "<b title=\"&#xE000;0&#xE000;\">x</b>"] {
        let html = to_html(&format!("{before}\n\nmiddle\n\n{product}"));
        let (card, middle) = (html.find("class=\"dprods\""), html.find("middle"));
        assert!(card.is_some() && card > middle, "{html}");
        assert_eq!(html.matches("dprods").count(), 1, "{html}");
    }

    let html = to_html(&format!("<div title=\"\n\n{product}\n\">x</div>"));
    assert!(!html.contains("dprods"), "{html}");
    assert!(classes(&to_html(&format!("{product}{product}"))).contains(&"dprods".to_owned()));
}
