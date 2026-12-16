//! The main window, as `src/center` lays it out in the simple layout: a
//! sidebar at its saved width (Thingy's face and name, Search, New chat, Pinned, the
//! newest chats and Thingy's own views) beside the pane. The pane is empty
//! until the chat is ported.

use crate::{
    link::{Link, Unavailable},
    theme::Tokens,
    ui::{Icon, RowLook, SideRow, face, icon, note, section_label, skeleton},
};
use gpui_kit::{
    Context, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
    prelude::*, px,
};
use thingy_proto::Session;

/// The title bar's height, which the traffic lights sit in (`.cc-head`).
const HEAD_HEIGHT: f32 = 38.;
/// How many unpinned chats the sidebar lists (`SIDE_CHATS`).
const SIDE_CHATS: usize = 5;

/// The chat list as the sidebar knows it.
enum Chats {
    Loading,
    Ready(Vec<Session>),
    Unavailable(Unavailable),
}

/// The views under Thingy, in their order (`registerSidebarGroup("views")`).
const VIEWS: [(&str, Icon); 5] = [
    ("Memories", Icon::Mem),
    ("Routines", Icon::Loop),
    ("Skills", Icon::Doc),
    ("Apps", Icon::Plus),
    ("Settings", Icon::Gear),
];

pub struct Center {
    chats: Chats,
    /// The open chat's id, for the sidebar's highlight.
    open: Option<String>,
    /// The sidebar's width (`--side-w`), as the Tauri app saved it.
    side_width: f32,
}

impl Center {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let link = Link::global(cx);
        let chats = link.chats();
        let side_width = link
            .saved()
            .appearance
            .side_width
            .unwrap_or_default()
            .pixels();

        cx.spawn(async move |this, cx| {
            let chats = match chats.await {
                Ok(chats) => Chats::Ready(chats),
                Err(why) => Chats::Unavailable(why),
            };
            this.update(cx, |center, cx| {
                center.chats = chats;
                cx.notify();
            })
        })
        .detach();

        Self {
            chats: Chats::Loading,
            open: None,
            side_width: f32::from(side_width),
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);

        div()
            .flex()
            .flex_col()
            .w(px(self.side_width))
            .flex_none()
            .h_full()
            .min_h_0()
            .bg(t.deep)
            .border_r_1()
            .border_color(t.surface)
            .pt(px(16.))
            .child(div().h(px(HEAD_HEIGHT)).flex_none())
            .child(self.brand(cx))
            .child(
                div()
                    .id("side-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(16.))
                    .px(px(12.))
                    .pb(px(10.))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                SideRow::new("search", "Search")
                                    .icon(Icon::Find)
                                    .look(RowLook::Field)
                                    .shortcut("⌘K"),
                            )
                            .child(
                                SideRow::new("new-chat", "New chat")
                                    .icon(Icon::Chat)
                                    .look(RowLook::Chip)
                                    .on_click(cx.listener(|center, _, _, cx| {
                                        center.open = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .children(self.chat_groups(cx))
                    .child(self.group(
                        "Thingy",
                        VIEWS.map(|(label, glyph)| {
                            SideRow::new(label, label).icon(glyph).into_any_element()
                        }),
                        cx,
                    )),
            )
    }

    /// Thingy's face and name, and the button that folds the sidebar
    /// (`.cc-brand`).
    fn brand(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);

        div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(20.))
            .pt(px(4.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(face(24.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child("Thingy"),
                    ),
            )
            .child(
                div()
                    .id("side-toggle")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(32.))
                    .rounded(px(4.))
                    .hover(|s| s.bg(t.elev))
                    .child(icon(Icon::Sidebar, 16., t.muted)),
            )
    }

    /// Pinned, then Chats: the newest of the rest, or the bars that stand
    /// in for them while they load.
    fn chat_groups(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        match &self.chats {
            Chats::Loading => vec![
                self.group(
                    "Chats",
                    [0.70, 0.55, 0.62].map(|width| skeleton(width, cx).into_any_element()),
                    cx,
                )
                .into_any_element(),
            ],
            Chats::Unavailable(why) => vec![
                self.group("Chats", [note(why.to_string(), cx).into_any_element()], cx)
                    .into_any_element(),
            ],
            Chats::Ready(chats) => {
                let pinned: Vec<_> = chats
                    .iter()
                    .filter(|chat| chat.pinned)
                    .map(|chat| self.chat_row(chat, cx))
                    .collect();
                let newest: Vec<_> = chats
                    .iter()
                    .filter(|chat| !chat.pinned)
                    .take(SIDE_CHATS)
                    .map(|chat| self.chat_row(chat, cx))
                    .collect();
                let newest = if newest.is_empty() && pinned.is_empty() {
                    vec![note("No chats yet", cx).into_any_element()]
                } else {
                    newest
                };
                let mut groups = Vec::new();

                if !pinned.is_empty() {
                    groups.push(self.group("Pinned", pinned, cx).into_any_element());
                }

                if !newest.is_empty() {
                    groups.push(self.group("Chats", newest, cx).into_any_element());
                }

                groups
            }
        }
    }

    fn chat_row(&self, chat: &Session, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let id = chat.id.clone();
        let title: SharedString = if chat.title.trim().is_empty() {
            "New chat".into()
        } else {
            chat.title.clone().into()
        };

        SideRow::new(SharedString::from(format!("chat-{id}")), title)
            .current(self.open.as_deref() == Some(id.as_str()))
            .on_click(cx.listener(move |center, _, _, cx| {
                center.open = Some(id.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    /// A titled group of rows (`.cc-grp`), 2px apart.
    fn group(
        &self,
        title: &str,
        rows: impl IntoIterator<Item = gpui_kit::AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .px(px(8.))
                    .mb(px(4.))
                    .child(section_label(title.to_owned(), cx)),
            )
            .children(rows)
    }

    /// The pane: its title bar (`.cc-top`) over what it shows.
    fn pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);
        let title = match (&self.chats, &self.open) {
            (Chats::Ready(chats), Some(open)) => chats
                .iter()
                .find(|chat| &chat.id == open)
                .map(|chat| chat.title.clone())
                .unwrap_or_default(),
            _ => "New chat".to_owned(),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(t.ink)
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(40.))
                    .px(px(24.))
                    .py(px(8.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.fg)
                    .child(title),
            )
            .child(div().flex_1())
    }
}

impl Render for Center {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);

        div()
            .flex()
            .size_full()
            .bg(t.ink)
            .text_color(t.fg)
            .font_family(t.body.clone())
            .child(self.sidebar(cx))
            .child(self.pane(cx))
    }
}
