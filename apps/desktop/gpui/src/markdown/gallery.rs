//! `--markdown`: the cases `chat/markdown.rs` is tested on, drawn as
//! replies, a page at a time, with one that streams in. It is for checking
//! the native renderer against the Tauri app's HTML.

use super::{Author, Blocks, Reply, ReplyMessages};
use crate::{
    theme::{SkinId, Tokens},
    ui::{Button, Text, section_label},
};
use gpui_kit::{
    App, Context, Entity, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled,
    Task, Window, div, prelude::*, px,
};
use std::time::Duration;

/// Which page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumIter, strum::IntoStaticStr)]
pub enum Page {
    Text,
    Links,
    Math,
    Blocks,
}

/// A case: its page, title, author and Markdown.
pub const SAMPLES: &[(Page, &str, Author, &str)] = &[
    (
        Page::Text,
        "Headings, lists and code",
        Author::Thingy,
        "## Plan for the week\n\nHere is what I found, in **order** of *urgency*, with `inline code` and ~~old news~~.\n\n1. Answer the landlord\n2. Book the dentist\n   - Tuesday works\n   - Thursday too\n3. Renew the passport\n\n- [x] Read the mail\n- [ ] Pay the bill\n\n### Code\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n> A quote stays muted,\n> beside its rule.\n\n---\n\nThat is all for now.",
    ),
    (
        Page::Text,
        "A table",
        Author::Thingy,
        "| Store | Price | Note |\n|---|---|---|\n| Shop A | €40 | `fast` delivery |\n| Shop B | €38 | slower |\n\nThe second is cheaper.",
    ),
    (
        Page::Text,
        "Scripts drop out",
        Author::Thingy,
        "**hi** <script>alert(1)</script> [x](javascript:alert(1))\n\nx \u{E000}0\u{E000} <button data-copy=\"https://x.example\">y</button>",
    ),
    (
        Page::Text,
        "What the user typed",
        Author::User,
        "first line\nsecond line\n\n```rust\nfn main() {}\n```\n\nuse `x` and **y**\n\n```product\n{\"title\":\"x\"}\n```\n\n```mermaid\nflowchart LR\n```",
    ),
    (
        Page::Links,
        "Bare addresses",
        Author::Thingy,
        "Join at https://zoom.us/j/9611?pwd=9k1o_HI.1. (see https://en.wikipedia.org/wiki/Foo_(bar))\n\n[site](https://a.com) and `see https://b.com`\n\n```sh\ncurl https://c.com\n```",
    ),
    (
        Page::Links,
        "Addresses in code",
        Author::Thingy,
        "Open `http://[2001:db8::1]:8791/desktop/index.html#board`.\n\n```\nhttp://[2001:db8::1]:8791/desktop/index.html#board\n```\n\n```\nhttp://[2001:db8::1]:8791/a\nhttp://[2001:db8::1]:8791/b\n```\n\n[`https://a.com`](https://b.com)",
    ),
    (
        Page::Links,
        "IPv6 links",
        Author::Thingy,
        "[docs](http://[fd00::1]:8080/a%5Db/) and [b](https://[fd00::2]/)",
    ),
    (
        Page::Math,
        "Every delimiter",
        Author::Thingy,
        "so $A = [s]B$ holds\n\nso \\(A = [s]B\\) holds\n\n$$s = \\text{clamp}(x), \\qquad A = [s]B$$\n\n\\[\ns \\ne x\n\\]",
    ),
    (
        Page::Math,
        "Prices and code",
        Author::Thingy,
        "it costs $5 and $10\n\n**fees: ~$4,957**, of which&nbsp;$85 is pending\n\n$x$ costs $5\n\n$a$, $b$ and \\$c\n\n`\\(x\\)` and `$y$`\n\n```\n\\[x\\]\n```",
    ),
    (
        Page::Math,
        "Spaces, color and mistakes",
        Author::Thingy,
        "$m > 0,\\ n = 0$ and $a~b$\n\n$\\color{red}{a} + b$\n\nsee $\\frac{1$ here\n\nThe roots are $x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}$ and\n\n$$\\int_0^1 x^2\\,dx = \\frac{1}{3}$$",
    ),
    (
        Page::Blocks,
        "Products in a row",
        Author::Thingy,
        "Two picks:\n\n```product\n{\"title\":\"Kettle\",\"url\":\"https://shop.example/k\",\"price\":\"€40\",\"was\":\"€55\",\"rating\":4.6,\"reviews\":1204,\"note\":\"Quietest\"}\n```\n\n```product\n{\"title\":\"Toaster with a long name that wraps onto two lines and more\",\"url\":\"https://shop.example/t\"}\n```\n\nThe kettle is better.",
    ),
    (
        Page::Blocks,
        "Bad and streaming products",
        Author::Thingy,
        "```product\n{\"title\": oops}\n```\n\nPicks:\n\n```product\n{\"title\":\"Ket",
    ),
    (
        Page::Blocks,
        "Mermaid waits for its hook; OpenUI draws",
        Author::Thingy,
        concat!(
            "```mermaid\nflowchart LR\n A-->B\n```\n\n```openui\n",
            include_str!("../../../../../crates/openui/tests/corpus/forms.oui"),
            "```"
        ),
    ),
];

/// Streamed into the last case of the blocks page, a few words at a time.
const STREAMED: &str = concat!(
    "Streaming, word by word: **finished blocks keep their layout** while new words fade in.\n\n- One item\n- Another with $e^{i\\pi} + 1 = 0$\n\n```openui\n",
    "root = Stack([form])\n$name = \"\"\n",
    "form = Form(\"note\", [Input(\"name\", \"Name\", $name, \"Type while it streams\", true), TextArea(\"notes\", \"Notes\", \"\", \"What stays\", 2)], \"Send\")\n",
    "```\n\nDone."
);

pub struct MarkdownGallery {
    page: Page,
    replies: Vec<(Page, &'static str, Entity<Reply>)>,
    stream: Entity<Reply>,
    /// What the OpenUI blocks sent, newest first.
    sent: Vec<SharedString>,
    _streaming: Task<()>,
}

impl MarkdownGallery {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = cx.entity().downgrade();
        cx.set_global(ReplyMessages(std::rc::Rc::new(move |text, _, cx| {
            let text = SharedString::from(text.to_owned());
            me.update(cx, |gallery, cx| {
                gallery.sent.insert(0, text);
                cx.notify();
            })
            .ok();
        })));
        let blocks = Blocks::reply();
        let replies = SAMPLES
            .iter()
            .map(|&(page, title, author, source)| {
                let blocks = blocks.clone();
                (
                    page,
                    title,
                    cx.new(|cx| Reply::new(author, source, blocks, cx)),
                )
            })
            .collect();
        let stream = cx.new(|cx| Reply::new(Author::Thingy, "", blocks, cx));
        let page = std::env::var("THINGY_MARKDOWN_PAGE")
            .ok()
            .and_then(|name| {
                <Page as strum::IntoEnumIterator>::iter()
                    .find(|page| Into::<&str>::into(*page).eq_ignore_ascii_case(&name))
            })
            .unwrap_or(Page::Text);
        let streaming = Self::stream(stream.clone(), window, cx);

        Self {
            page,
            replies,
            stream,
            sent: Vec::new(),
            _streaming: streaming,
        }
    }

    /// Feeds [`STREAMED`] into `reply` a few characters each 60 ms, again
    /// and again, holding a while before the OpenUI block closes, so its
    /// fields can be typed in while it streams.
    fn stream(reply: Entity<Reply>, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |_, cx| {
            let hold = STREAMED.find("```\n\nDone").unwrap_or(STREAMED.len());

            loop {
                let mut end = 0;

                while end < STREAMED.len() {
                    let next = (end + 3).min(STREAMED.len());
                    let pause = match end < hold && next >= hold {
                        true => Duration::from_secs(4),
                        false => Duration::from_millis(60),
                    };
                    end = next;
                    while !STREAMED.is_char_boundary(end) {
                        end += 1;
                    }
                    let text = &STREAMED[..end];
                    reply.update(cx, |reply, cx| reply.set_markdown(text, cx));
                    cx.background_executor().timer(pause).await;
                }

                cx.background_executor().timer(Duration::from_secs(3)).await;
            }
        })
    }

    fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Tokens::global(cx).skin;
        let skin = |id: SkinId, label: &'static str| {
            let button = Button::new(label, label).on_click(move |_, _, cx| Tokens::switch(id, cx));
            if now == id { button.primary() } else { button }
        };
        let pages = <Page as strum::IntoEnumIterator>::iter().map(|page| {
            let label: &'static str = page.into();
            let button =
                Button::new(label, label).on_click(cx.listener(move |gallery, _, _, cx| {
                    gallery.page = page;
                    cx.notify();
                }));
            if page == self.page {
                button.primary()
            } else {
                button
            }
        });

        div()
            .flex()
            .gap(px(8.))
            .children(pages)
            .child(div().w(px(16.)))
            .child(skin(SkinId::Classic, "Classic"))
            .child(skin(SkinId::Paper, "Paper"))
    }
}

impl Render for MarkdownGallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let mut cases: Vec<_> = self
            .replies
            .iter()
            .filter(|(page, ..)| *page == self.page)
            .map(|(_, title, reply)| (SharedString::from(*title), reply.clone()))
            .collect();
        if self.page == Page::Blocks {
            cases.push(("Streaming".into(), self.stream.clone()));
        }
        let half = cases.len().div_ceil(2);
        let column = |cases: &[(SharedString, Entity<Reply>)], cx: &App| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(24.))
                .children(cases.iter().map(|(title, reply)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(section_label(title.clone(), cx))
                        .child(reply.clone())
                }))
        };

        div()
            .id("markdown-gallery")
            .size_full()
            .overflow_y_scroll()
            .bg(t.ink)
            .text_color(t.fg)
            .font_family(t.body.clone())
            .child(
                div()
                    .pt(px(38.))
                    .px(px(24.))
                    .pb(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(Text::Title.size())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(SharedString::from(format!(
                                        "Markdown, {}",
                                        Into::<&str>::into(t.skin)
                                    ))),
                            )
                            .child(self.pages(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(40.))
                            .items_start()
                            .child(column(&cases[..half], cx))
                            .child(column(&cases[half..], cx)),
                    )
                    .when(self.page == Page::Blocks && !self.sent.is_empty(), |this| {
                        this.child(section_label("Sent", cx))
                            .children(self.sent.iter().map(|text| {
                                div()
                                    .text_size(Text::Small.size())
                                    .text_color(t.muted)
                                    .whitespace_normal()
                                    .child(text.clone())
                            }))
                    }),
            )
    }
}
