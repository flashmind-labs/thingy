//! `--openui`: blocks that use every component, from the parser's corpus
//! and the assistant's instructions, and one that streams in, for checking
//! the native blocks against the Tauri app. What a block sends shows at the
//! top.

use super::{OnMessage, OpenUiBlock};
use crate::{
    theme::{SkinId, Tokens},
    ui::{Button, Text, section_label},
};
use gpui_kit::{
    Context, Entity, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Task,
    Window, div, prelude::*, px,
};
use std::{rc::Rc, time::Duration};

/// The samples, each with its caption.
const SAMPLES: &[(&str, &str)] = &[
    (
        "Trip: stats, chart, table, form, button",
        include_str!("../../../../../crates/openui/tests/corpus/trip.oui"),
    ),
    (
        "The instructions' example: a bound toggle filters a list",
        PROMPT_EXAMPLE,
    ),
    (
        "Layout: grid of cards, tabs, table with badges, compared bars, divider",
        include_str!("../../../../../crates/openui/tests/corpus/layout.oui"),
    ),
    (
        "Every look: text and badge tones, callouts, details, buttons, links",
        EVERY_LOOK,
    ),
    (
        "Bound fields",
        include_str!("../../../../../crates/openui/tests/corpus/forms.oui"),
    ),
    (
        "State: a select, a toggle, @Set and @Reset",
        include_str!("../../../../../crates/openui/tests/corpus/state.oui"),
    ),
    (
        "Buttons that open pages and send with context",
        include_str!("../../../../../crates/openui/tests/corpus/links.oui"),
    ),
    (
        "@Each rows and buttons",
        include_str!("../../../../../crates/openui/tests/corpus/each-actions.oui"),
    ),
    (
        "Built-ins",
        include_str!("../../../../../crates/openui/tests/corpus/prompt-taught.oui"),
    ),
    (
        "Not OpenUI: shows as code",
        include_str!("../../../../../crates/openui/tests/corpus/not-openui.oui"),
    ),
];

const PROMPT_EXAMPLE: &str = r#"root = Stack([head, show, mail, acts])
$unread = false
head = Heading("Inbox", "2 need a reply")
show = Toggle("unread", "Unread only", "", $unread)
mail = List($unread ? [m1] : [m1, m2])
m1 = Row("Ana Example", "Dinner on Saturday?", "new", "accent")
m2 = Row("Example Air", "Check-in opens at 14:00", "today")
acts = Actions([a1, a2])
a1 = Button("Reply to Ana", @ToAssistant("Draft a reply to Ana saying yes"), "primary")
a2 = Button("Archive both", @ToAssistant("Archive both emails"))"#;

const EVERY_LOOK: &str = r#"root = Stack([texts, badges, notes, details, acts], "column", "l")
texts = Stack([Text("Plain text"), Text("Muted", "muted"), Text("Good", "ok"), Text("Careful", "warn"), Text("Failed", "err"), Text("Accent", "accent")], "row", "m")
badges = Stack([Badge("muted"), Badge("ok", "ok"), Badge("warn", "warn"), Badge("err", "err"), Badge("accent", "accent"), Badge(42)], "row", "s")
notes = Grid([Callout("ok", "The backup finished at 03:10.", "Done"), Callout("err", "The card was declined.", "Payment failed"), Callout("accent", "A plain note without a title.")])
details = Card([Heading("Order 1042", "Placed on Monday"), KV("Total", "84.20 EUR"), KV("Status", "Shipped", "ok"), KV("Arrives", "Thursday", "accent"), Divider(), List([Row("Desk lamp", "Black, 1 item", "in stock", "ok"), KV("Shipping", "free"), KV("Tax", "14.03 EUR")])])
acts = Actions([Button("Approve", @ToAssistant("Approve order 1042"), "primary"), Button("Details", "Show the details"), Button("Later", @ToAssistant("Remind me tomorrow"), "quiet"), Button("Cancel order", @ToAssistant("Cancel order 1042"), "danger"), Link("Track parcel", "https://example.com/track")])"#;

/// The block that streams in, and its closing.
const STREAMED: &str = r#"root = Stack([head, stats, form, acts])
head = Heading("Weekly review", "streaming in line by line")
stats = Grid([Stat("Mail", 38, "12 need a reply", "warn"), Stat("Meetings", 9, "2 moved", "accent"), Stat("Focus", "11 h", "+3 h", "ok")])
form = Form("plan", [Input("goal", "Goal for next week", "", "Ship the release"), Select("pace", "Pace", ["steady", "push", "light"]), Toggle("remind", "Remind me Monday", "At 09:00", true)], "Plan it")
acts = Actions([Button("Summarize", @ToAssistant("Summarize my week"), "primary"), Button("Skip")])"#;

/// How much of the streamed block arrives at a time, and how often.
const CHUNK: usize = 7;
const TICK: Duration = Duration::from_millis(45);
/// How long the finished block stays open before its fence closes.
const HOLD: Duration = Duration::from_secs(6);

pub struct OpenUiGallery {
    blocks: Vec<(&'static str, Entity<OpenUiBlock>)>,
    streamed: Entity<OpenUiBlock>,
    stream: Option<Task<()>>,
    /// What the blocks sent, newest first.
    sent: Vec<SharedString>,
}

impl OpenUiGallery {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = cx.entity().downgrade();
        let on_message: OnMessage = Rc::new(move |text, _, cx| {
            let text = SharedString::from(text.to_owned());
            me.update(cx, |gallery, cx| {
                gallery.sent.insert(0, text);
                cx.notify();
            })
            .ok();
        });

        let blocks = SAMPLES
            .iter()
            .map(|(caption, source)| {
                let on_message = on_message.clone();
                (
                    *caption,
                    cx.new(|cx| OpenUiBlock::new(source, false, on_message, window, cx)),
                )
            })
            .collect();
        let streamed = cx.new(|cx| OpenUiBlock::new("", true, on_message, window, cx));

        let mut gallery = Self {
            blocks,
            streamed,
            stream: None,
            sent: Vec::new(),
        };
        gallery.restart(window, cx);
        gallery
    }

    /// Streams the block in again from nothing.
    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let streamed = self.streamed.clone();
        streamed.update(cx, |block, cx| block.set_source("", true, window, cx));

        self.stream = Some(cx.spawn_in(window, async move |_, cx| {
            let mut at = 0;
            while at < STREAMED.len() {
                cx.background_executor().timer(TICK).await;
                at = (at + CHUNK).min(STREAMED.len());
                while !STREAMED.is_char_boundary(at) {
                    at += 1;
                }
                let so_far = &STREAMED[..at];
                if streamed
                    .update_in(cx, |block, window, cx| {
                        block.set_source(so_far, true, window, cx)
                    })
                    .is_err()
                {
                    return;
                }
            }

            cx.background_executor().timer(HOLD).await;
            streamed
                .update_in(cx, |block, window, cx| {
                    block.set_source(STREAMED, false, window, cx)
                })
                .ok();
        }));
    }
}

impl Render for OpenUiGallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let skin = |id: SkinId, label: &'static str| {
            let button = Button::new(label, label).on_click(move |_, _, cx| Tokens::switch(id, cx));
            if t.skin == id {
                button.primary()
            } else {
                button
            }
        };
        let restart = Button::new("restart", "Stream again")
            .on_click(cx.listener(|this, _, window, cx| this.restart(window, cx)));
        let sent = self
            .sent
            .first()
            .cloned()
            .unwrap_or_else(|| "Nothing yet".into());
        let sample = |caption: &'static str, block: &Entity<OpenUiBlock>| {
            div()
                .flex()
                .flex_col()
                .gap(px(26.))
                .child(section_label(caption, cx))
                .child(block.clone())
        };

        div()
            .id("openui-gallery")
            .size_full()
            .overflow_y_scroll()
            .bg(t.ink)
            .text_color(t.fg)
            .font_family(t.body.clone())
            .text_size(Text::Body.size())
            .child(
                div()
                    .w_full()
                    .max_w(px(760.))
                    .mx_auto()
                    .pt(px(38.))
                    .px(px(20.))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(28.))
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
                                        "OpenUI, {}",
                                        Into::<&str>::into(t.skin)
                                    ))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .child(restart)
                                    .child(skin(SkinId::Classic, "Classic"))
                                    .child(skin(SkinId::Paper, "Paper")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .p(px(10.))
                            .rounded(t.radius)
                            .border_1()
                            .border_color(t.border)
                            .text_size(Text::Small.size())
                            .child(section_label("Last sent", cx))
                            .child(
                                div()
                                    .font_family(t.mono.clone())
                                    .text_size(px(12.))
                                    .children(sent.lines().map(|line| {
                                        div().child(SharedString::from(line.to_owned()))
                                    })),
                            ),
                    )
                    .child(sample(
                        "Streaming: buttons wait for the fence to close",
                        &self.streamed,
                    ))
                    .children(
                        self.blocks
                            .iter()
                            .map(|(caption, block)| sample(caption, block)),
                    ),
            )
    }
}
