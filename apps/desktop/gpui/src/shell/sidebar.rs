//! The sidebar (`center/sidebar*.tsx`): Thingy's face and the fold button,
//! Search and New chat, the pinned chats, the newest of the rest and
//! Thingy's own pages, with whether this app is signed in at the foot. It
//! keeps its width (dragged on the grip the window draws), folds to its
//! icons, and holds the chat rows' menu and the sheets it opens.

use super::{
    pane::Overlay,
    route::{Page, Route},
    router::Router,
};
use crate::{
    link::{Link, Unavailable},
    prefs::Prefs,
    theme::{Detail, Tokens},
    ui::{
        Button, Icon, Menu, MenuLine, RowLook, SideRow, TextField, context_menu, face, icon, note,
        px, section_label, sheet_text, skeleton, spinner,
    },
};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
};
use std::{collections::HashSet, time::Duration};
use thingy_desktop_core::state::{LinkState, SideWidth};

/// How many unpinned chats the sidebar lists (`SIDE_CHATS`).
const SIDE_CHATS: usize = 5;
/// The most chats the list keeps (`rows`).
const MAX_CHATS: usize = 50;
/// The width the grip's double-click goes back to (`SIDE_DEFAULT`).
pub const SIDE_DEFAULT: f32 = 224.;
/// How far an arrow key moves the grip (`SIDE_STEP`).
pub const SIDE_STEP: f32 = 16.;
/// The sidebar's width when folded (`.cwin.side-collapsed`).
const FOLDED_WIDTH: f32 = 80.;
/// The title bar's height, which the traffic lights sit in (`.cc-head`).
const HEAD_HEIGHT: f32 = 38.;
/// The rows follow other devices at most once a second (`AMBIENT_MS`).
const AMBIENT: Duration = Duration::from_secs(1);

/// A chat as the sidebar lists it (`ChatRow`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRow {
    pub id: String,
    pub title: SharedString,
    pub pinned: bool,
    updated_at: i64,
}

/// The chat list as the sidebar knows it.
enum Chats {
    /// Not asked for: this app is not signed in.
    Hidden,
    Loading,
    Ready(Vec<ChatRow>),
    Unavailable(Unavailable),
}

/// A sheet a chat's menu opened.
enum ChatSheet {
    Rename {
        chat: ChatRow,
        field: Entity<InputState>,
        error: Option<SharedString>,
        _enter: Subscription,
    },
    Delete {
        chat: ChatRow,
        error: Option<SharedString>,
    },
}

/// Thingy's own pages, in their order (`registerSidebarGroup("views")`).
const VIEWS: [(&str, Icon, Option<Page>); 5] = [
    ("Memories", Icon::Mem, Some(Page::Memories)),
    ("Routines", Icon::Loop, Some(Page::Routines)),
    ("Skills", Icon::Doc, Some(Page::Skills)),
    ("Apps", Icon::Plus, Some(Page::Apps)),
    ("Settings", Icon::Gear, None),
];

pub struct Sidebar {
    router: Entity<Router>,
    chats: Chats,
    /// The chats the server says have a reply coming, from any device.
    running: HashSet<String>,
    /// In CSS pixels, before the zoom.
    width: f32,
    folded: bool,
    menu: Option<(Point<Pixels>, ChatRow)>,
    sheet: Option<ChatSheet>,
    load: Option<Task<()>>,
    /// A reload asked for while one runs, which then runs once more.
    again: bool,
    ambient: Option<Task<()>>,
    _router: Subscription,
}

impl Sidebar {
    pub fn new(router: Entity<Router>, cx: &mut Context<Self>) -> Self {
        let width = Prefs::global(cx)
            .saved()
            .appearance
            .side_width
            .unwrap_or_default()
            .pixels();
        let mut subscribed = router.read(cx).subscribed();
        let watch = cx.observe(&router, move |sidebar, router, cx| {
            let now = router.read(cx).subscribed();

            if now != subscribed {
                subscribed = now;
                sidebar.reload(cx);
            }

            cx.notify();
        });
        let mut sidebar = Self {
            router,
            chats: Chats::Hidden,
            running: HashSet::new(),
            width: f32::from(width),
            folded: false,
            menu: None,
            sheet: None,
            load: None,
            again: false,
            ambient: None,
            _router: watch,
        };

        sidebar.reload(cx);
        sidebar
    }

    /// The width it takes in the window, in CSS pixels.
    pub fn shown_width(&self) -> f32 {
        match self.folded {
            true => FOLDED_WIDTH,
            false => self.width,
        }
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn folded(&self) -> bool {
        self.folded
    }

    /// The chat `id`, if the list has it.
    pub fn chat(&self, id: &str) -> Option<&ChatRow> {
        match &self.chats {
            Chats::Ready(chats) => chats.iter().find(|chat| chat.id == id),
            _ => None,
        }
    }

    pub fn toggle_fold(&mut self, cx: &mut Context<Self>) {
        self.folded = !self.folded;
        cx.notify();
    }

    /// Takes `width`, brought into range, while the grip moves.
    pub fn resize(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = clamp_width(width);

        if width != self.width {
            self.width = width;
            cx.notify();
        }
    }

    /// Takes `width` and keeps it for the next launch.
    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.resize(width, cx);
        self.save_width(cx);
    }

    pub fn save_width(&self, cx: &mut Context<Self>) {
        let width = SideWidth::new(self.width as u16);

        if Prefs::global(cx).saved().appearance.side_width != Some(width) {
            Prefs::update(cx, |saved| saved.appearance.side_width = Some(width));
        }
    }

    /// Reads the chats again once the last read is in. Never two at once:
    /// one asked for during a read runs once more after it.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.router.read(cx).subscribed() {
            self.chats = Chats::Hidden;
            self.load = None;
            cx.notify();
            return;
        }

        if self.load.is_some() {
            self.again = true;
            return;
        }

        if matches!(self.chats, Chats::Hidden) {
            self.chats = Chats::Loading;
        }

        let link = Link::global(cx);
        let chats = link.chats();
        let running = link.active_runs();

        self.load = Some(cx.spawn(async move |this, cx| {
            let chats = match chats.await {
                Ok(sessions) => Chats::Ready(rows(sessions)),
                Err(why) => Chats::Unavailable(why),
            };
            let running = running.await;
            let _ = this.update(cx, |sidebar, cx| {
                sidebar.chats = chats;
                sidebar.running = running.into_iter().collect();
                sidebar.load = None;
                cx.notify();

                if std::mem::take(&mut sidebar.again) {
                    sidebar.reload(cx);
                }
            });
        }));
    }

    /// A reload for a change on another device, at most once a second.
    pub fn reload_soon(&mut self, cx: &mut Context<Self>) {
        if self.ambient.is_some() {
            return;
        }

        self.ambient = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AMBIENT).await;
            let _ = this.update(cx, |sidebar, cx| {
                sidebar.ambient = None;
                sidebar.reload(cx);
            });
        }));
    }

    fn go(&self, route: Route, cx: &mut Context<Self>) {
        self.router.update(cx, |router, cx| router.go(route, cx));
    }

    /// Pins chat `chat` to the top, or unpins it.
    pub fn set_pinned(&mut self, chat: &ChatRow, pinned: bool, cx: &mut Context<Self>) {
        let pin = Link::global(cx).pin(chat.id.clone(), pinned);

        cx.spawn(async move |this, cx| {
            if let Err(e) = pin.await {
                log::warn!("pinning a chat: {e}");
            }

            let _ = this.update(cx, |sidebar, cx| sidebar.reload(cx));
        })
        .detach();
    }

    fn open_menu(&mut self, at: Point<Pixels>, chat: ChatRow, cx: &mut Context<Self>) {
        self.menu = Some((at, chat));
        cx.notify();
    }

    /// Runs line `index` of the chat menu (`chatMenu`).
    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, chat)) = self.menu.take() else {
            return;
        };

        match index {
            0 => self.set_pinned(&chat, !chat.pinned, cx),
            2 => self.rename(chat, window, cx),
            3 => {
                self.sheet = Some(ChatSheet::Delete { chat, error: None });
            }
            _ => {}
        }

        cx.notify();
    }

    fn rename(&mut self, chat: ChatRow, window: &mut Window, cx: &mut Context<Self>) {
        let title = chat.title.clone();
        let field = cx.new(|cx| InputState::new(window, cx).default_value(title));
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        let enter = cx.subscribe_in(&field, window, |sidebar, _, event, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                sidebar.save_rename(cx);
            }
        });

        self.sheet = Some(ChatSheet::Rename {
            chat,
            field,
            error: None,
            _enter: enter,
        });
    }

    fn save_rename(&mut self, cx: &mut Context<Self>) {
        let Some(ChatSheet::Rename { chat, field, .. }) = &self.sheet else {
            return;
        };
        let title = field.read(cx).value().trim().to_owned();

        if title.is_empty() || title == chat.title.as_ref() {
            return self.close_sheet(cx);
        }

        let rename = Link::global(cx).rename(chat.id.clone(), title);
        cx.spawn(async move |this, cx| {
            let done = rename.await;
            let _ = this.update(cx, |sidebar, cx| match done {
                Ok(()) => {
                    sidebar.close_sheet(cx);
                    sidebar.reload(cx);
                }
                Err(why) => sidebar.sheet_failed(why, cx),
            });
        })
        .detach();
    }

    /// Deletes the chat the sheet asks about. The open chat sends the pane
    /// to the chat list.
    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(ChatSheet::Delete { chat, .. }) = &self.sheet else {
            return;
        };
        let id = chat.id.clone();
        let delete = Link::global(cx).delete(id.clone());

        cx.spawn(async move |this, cx| {
            let done = delete.await;
            let _ = this.update(cx, |sidebar, cx| match done {
                Ok(()) => {
                    sidebar.close_sheet(cx);
                    sidebar.reload(cx);
                    let open = sidebar.router.read(cx).current() == Some(&Route::Chat(Some(id)));

                    if open {
                        sidebar.go(Route::Page(Page::Chats), cx);
                    }
                }
                Err(why) => sidebar.sheet_failed(why, cx),
            });
        })
        .detach();
    }

    fn sheet_failed(&mut self, why: Unavailable, cx: &mut Context<Self>) {
        match &mut self.sheet {
            Some(ChatSheet::Rename { error, .. } | ChatSheet::Delete { error, .. }) => {
                *error = Some(why.to_string().into());
            }
            None => {}
        }

        cx.notify();
    }

    /// Whether a sheet is open, for Esc.
    pub fn has_sheet(&self) -> bool {
        self.sheet.is_some()
    }

    pub fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.sheet = None;
        cx.notify();
    }

    /// The open sheet, which the window draws over everything.
    pub fn sheet(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let closer = |cx: &mut Context<Self>| {
            let entity = cx.entity();
            move |_: &mut Window, cx: &mut App| entity.update(cx, |s, cx| s.close_sheet(cx))
        };
        let cancel = cx.listener(|sidebar, _, _, cx| sidebar.close_sheet(cx));

        let sheet = match self.sheet.as_ref()? {
            ChatSheet::Rename { field, error, .. } => {
                crate::ui::Sheet::new("rename", "Rename chat")
                    .child(div().mb(px(14.)).child(TextField::new(field.clone())))
                    .when_some(error.clone(), |sheet, error| {
                        sheet.child(sheet_text(error, true, cx))
                    })
                    .button(Button::new("cancel", "Cancel").quiet().on_click(cancel))
                    .button(
                        Button::new("save", "Save")
                            .primary()
                            .on_click(cx.listener(|sidebar, _, _, cx| sidebar.save_rename(cx))),
                    )
            }
            ChatSheet::Delete { chat, error } => {
                crate::ui::Sheet::new("delete", format!("Delete {}?", chat.title))
                    .child(sheet_text("Its messages are deleted for good.", false, cx))
                    .when_some(error.clone(), |sheet, error| {
                        sheet.child(sheet_text(error, true, cx))
                    })
                    .button(Button::new("cancel", "Cancel").quiet().on_click(cancel))
                    .button(
                        Button::new("delete", "Delete")
                            .danger()
                            .on_click(cx.listener(|sidebar, _, _, cx| sidebar.delete(cx))),
                    )
            }
        };

        Some(sheet.on_close(closer(cx)).into_any_element())
    }

    /// Thingy's face and name, and the button that folds the sidebar
    /// (`.cc-brand`).
    fn brand(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);
        let full = t.detail == Detail::Full;
        let (muted, fg, elev) = (t.muted, t.fg, t.elev);
        let label = match self.folded {
            true => "Expand sidebar",
            false => "Collapse sidebar",
        };
        let name = div()
            .text_color(t.fg)
            .map(|name| match full {
                true => name.text_size(px(18.)).font_weight(FontWeight::EXTRA_BOLD),
                false => name
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD),
            })
            .child("Thingy");

        div()
            .flex()
            .items_center()
            .flex_none()
            // Folded, it is centered; the simple layout keeps its padding.
            .map(|brand| match (self.folded, full) {
                (true, true) => brand.justify_center().mb(px(12.)),
                (false, true) => brand.justify_between().px(px(6.)).mb(px(12.)),
                (true, false) => brand.justify_center().px(px(8.)).pt(px(4.)).pb(px(12.)),
                (false, false) => brand.justify_between().px(px(8.)).pt(px(4.)).pb(px(12.)),
            })
            .when(!self.folded, |brand| {
                brand.child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(px(if full { 9. } else { 8. }))
                        .child(face(if full { 28. } else { 24. }))
                        .child(name),
                )
            })
            .child(
                div()
                    .id("side-toggle")
                    .role(Role::Button)
                    .aria_label(label)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(32.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(muted)
                    .hover(move |s| s.bg(elev).text_color(fg))
                    .child(icon(Icon::Sidebar, 16., muted))
                    .on_click(cx.listener(|sidebar, _, _, cx| sidebar.toggle_fold(cx))),
            )
    }

    /// Search, and New chat (Sign in when this app is not signed in).
    fn links(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);
        let router = self.router.read(cx);
        let linked = router.status().link == LinkState::Linked;
        let on_new = linked && router.current() == Some(&Route::NEW_CHAT);
        let shortcut = if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl+K"
        };

        div()
            .flex()
            .flex_col()
            .gap(px(if t.detail == Detail::Full { 1. } else { 8. }))
            .child(
                SideRow::new("search", "Search")
                    .icon(Icon::Find)
                    .look(RowLook::Field)
                    .shortcut(shortcut)
                    .folded(self.folded)
                    .on_click(cx.listener(|sidebar, _, _, cx| {
                        sidebar
                            .router
                            .update(cx, |router, cx| router.open(Overlay::Palette, cx));
                    })),
            )
            .child(
                SideRow::new("new-chat", if linked { "New chat" } else { "Sign in" })
                    .icon(Icon::Chat)
                    .look(RowLook::Chip)
                    .current(on_new)
                    .folded(self.folded)
                    .on_click(cx.listener(|sidebar, _, _, cx| {
                        sidebar.router.update(cx, |router, cx| router.go_home(cx));
                    })),
            )
    }

    /// Pinned, then Chats: the newest of the rest, or the bars that stand
    /// in for them while they load.
    fn chat_groups(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match &self.chats {
            Chats::Hidden => Vec::new(),
            Chats::Loading => vec![
                self.group(
                    "chats",
                    "Chats",
                    [0.70, 0.55, 0.62].map(|width| skeleton(width, cx).into_any_element()),
                    false,
                    cx,
                )
                .into_any_element(),
            ],
            Chats::Unavailable(why) => vec![
                self.group(
                    "chats",
                    "Chats",
                    [note(why.to_string(), cx).into_any_element()],
                    true,
                    cx,
                )
                .into_any_element(),
            ],
            Chats::Ready(chats) => {
                let pinned: Vec<_> = chats
                    .iter()
                    .filter(|chat| chat.pinned)
                    .map(|chat| self.chat_row(chat, true, cx))
                    .collect();
                let mut newest: Vec<_> = chats
                    .iter()
                    .filter(|chat| !chat.pinned)
                    .take(SIDE_CHATS)
                    .map(|chat| self.chat_row(chat, false, cx))
                    .collect();

                if chats.is_empty() && !self.folded {
                    newest.push(note("No chats yet", cx).into_any_element());
                }

                let mut groups = Vec::new();

                if !pinned.is_empty() {
                    groups.push(
                        self.group("pinned", "Pinned", pinned, false, cx)
                            .into_any_element(),
                    );
                }

                if !newest.is_empty() {
                    groups.push(
                        self.group("chats", "Chats", newest, true, cx)
                            .into_any_element(),
                    );
                }

                groups
            }
        }
    }

    /// A chat's row (`SidebarChatRow`): its icon and title, and the pin
    /// that shows on hover, or a spinner while a reply comes. A right-click
    /// opens its menu.
    fn chat_row(&self, chat: &ChatRow, in_pinned: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = Tokens::global(cx);
        let full = t.detail == Detail::Full;
        let current = self.router.read(cx).current() == Some(&Route::Chat(Some(chat.id.clone())));
        let running = self.running.contains(&chat.id);
        let group = SharedString::from(format!("chat-{}", chat.id));
        let (fg, hover, hot, muted) = (t.fg, t.hover, t.hot, t.muted);
        let pin_label = if chat.pinned { "Unpin" } else { "Pin to top" };
        let folded = self.folded;
        let (open, menu, pin) = (chat.clone(), chat.clone(), chat.clone());

        let row = div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .w_full()
            .rounded(t.radius_sm)
            .whitespace_nowrap()
            .cursor_pointer()
            .when(folded && full, |row| row.p(px(8.)).min_h(px(32.)))
            .map(|row| match (full, current) {
                (true, true) => row.bg(t.accent.opacity(0.26)).text_color(fg),
                (true, false) => row.text_color(fg.opacity(0.86)).hover(move |s| s.bg(hover)),
                (false, true) => row.bg(t.elev).text_color(fg),
                (false, false) => row.text_color(muted).hover(move |s| s.text_color(fg)),
            })
            .on_click(cx.listener(move |sidebar, _, _, cx| {
                sidebar.go(Route::Chat(Some(open.id.clone())), cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |sidebar, event: &MouseDownEvent, _, cx| {
                    sidebar.open_menu(event.position, menu.clone(), cx);
                }),
            );
        let title = div()
            .id(SharedString::from(format!("open-{}", chat.id)))
            .role(Role::Button)
            .aria_label(chat.title.clone())
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .map(|open| match full {
                true => open
                    .py(px(5.))
                    .text_size(px(13.))
                    .line_height(px(15.))
                    .group_hover(group.clone(), |s| s.pr(px(30.))),
                false => open
                    .min_h(px(28.))
                    .py(px(4.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .group_hover(group.clone(), |s| s.pr(px(32.))),
            })
            .when(folded, |open| open.justify_center())
            // `.side-collapsed .cc-si .open` drops the full layout's padding
            // for the row's own.
            .when(folded && full, |open| open.p(px(0.)))
            .child(icon(Icon::Chat, if full { 14. } else { 16. }, muted))
            .when(!folded, |open| {
                open.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(chat.title.clone()),
                )
            });
        let trailing = match running {
            true => div()
                .id("answering")
                .flex_none()
                .ml(px(8.))
                .mr(px(10.))
                .aria_label("Answering")
                .child(spinner(10., cx))
                .into_any_element(),
            false => div()
                .id(SharedString::from(format!("pin-{}", chat.id)))
                .role(Role::Button)
                .aria_label(pin_label)
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .flex()
                .items_center()
                .px(px(8.))
                .opacity(0.)
                .group_hover(group, |s| s.opacity(1.))
                .child(icon(Icon::Pin, 12., if in_pinned { hot } else { muted }))
                .on_click(cx.listener(move |sidebar, _, _, cx| {
                    cx.stop_propagation();
                    sidebar.set_pinned(&pin, !pin.pinned, cx);
                }))
                .into_any_element(),
        };

        row.child(title).child(trailing).into_any_element()
    }

    /// Thingy's pages: all of them with an account, else Settings
    /// (`thingyViews`).
    fn views(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let router = self.router.read(cx);
        let subscribed = router.subscribed();
        let current = router.current().cloned();
        let settings_key = if cfg!(target_os = "macos") {
            "⌘,"
        } else {
            "Ctrl+,"
        };
        let rows: Vec<AnyElement> = VIEWS
            .iter()
            .filter(|(_, _, page)| subscribed || page.is_none())
            .map(|&(label, glyph, page)| {
                let row = SideRow::new(label, label)
                    .icon(glyph)
                    .folded(self.folded)
                    .current(page.is_some_and(|page| current == Some(Route::Page(page))));
                let row = match page {
                    Some(page) => row.on_click(cx.listener(move |sidebar, _, _, cx| {
                        sidebar.go(Route::Page(page), cx);
                    })),
                    None => {
                        row.shortcut(settings_key)
                            .on_click(cx.listener(|sidebar, _, _, cx| {
                                sidebar
                                    .router
                                    .update(cx, |router, cx| router.open(Overlay::Settings, cx));
                            }))
                    }
                };

                row.into_any_element()
            })
            .collect();

        self.group("views", "Thingy", rows, false, cx)
    }

    /// A titled group of rows (`.cc-grp`). Chats' title opens the chat list
    /// and its + starts a new chat. A folded sidebar leaves out the titles.
    fn group(
        &self,
        id: &'static str,
        title: &'static str,
        rows: impl IntoIterator<Item = AnyElement>,
        chats: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = Tokens::global(cx);
        let full = t.detail == Detail::Full;
        let (muted, fg) = (t.muted, t.fg);
        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(8.))
            .mb(px(if full { 3. } else { 4. }))
            .map(|heading| match chats {
                true => heading
                    .child(
                        div()
                            .id("chats-title")
                            .role(Role::Button)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(fg))
                            .child(section_label(title, cx))
                            .on_click(cx.listener(|sidebar, _, _, cx| {
                                sidebar.go(Route::Page(Page::Chats), cx);
                            })),
                    )
                    .child(
                        div()
                            .id("chats-new")
                            .role(Role::Button)
                            .aria_label("New chat")
                            .px(px(2.))
                            .cursor_pointer()
                            .child(icon(Icon::Plus, 14., muted))
                            .on_click(cx.listener(|sidebar, _, _, cx| {
                                cx.stop_propagation();
                                sidebar.go(Route::NEW_CHAT, cx);
                            })),
                    ),
                false => heading.child(section_label(title, cx)),
            });

        div()
            .id(id)
            .flex()
            .flex_col()
            .gap(px(if full { 1. } else { 2. }))
            .when(!self.folded, |group| group.child(heading))
            .children(rows)
    }

    /// Whether this app is signed in, and the button that leads to signing
    /// in when it is not (`.cc-foot`).
    fn foot(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);
        let status = self.router.read(cx).status();
        let (dot, text, sign_in) = match status {
            _ if status.signed_out => (t.dim, "Signed out", true),
            _ => match status.link {
                LinkState::Linked => (t.accent, "Signed in", false),
                LinkState::Revoked => (t.err, "Removed", false),
                LinkState::Unlinked => (t.dim, "Not signed in", true),
            },
        };
        let signed_out = status.signed_out;

        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .mt_auto()
            .p(px(8.))
            .text_size(px(if t.detail == Detail::Full { 11.5 } else { 12. }))
            .line_height(px(16.))
            .text_color(t.muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(div().size(px(7.)).rounded_full().bg(dot))
                    .child(text),
            )
            .when(sign_in, |foot| {
                foot.child(
                    div().ml_auto().child(
                        Button::new("foot-sign-in", "Sign in")
                            .quiet()
                            .small()
                            .on_click(cx.listener(move |sidebar, _, _, cx| {
                                sidebar.router.update(cx, |router, cx| match signed_out {
                                    true => router.open(Overlay::Settings, cx),
                                    false => router.go_home(cx),
                                });
                            })),
                    ),
                )
            })
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);
        let full = t.detail == Detail::Full;
        let menu = self.menu.as_ref().map(|(at, chat)| {
            let pin = if chat.pinned { "Unpin" } else { "Pin to top" };
            let lines = vec![
                MenuLine::action(pin),
                MenuLine::disabled("Open in window"),
                MenuLine::action("Rename…"),
                MenuLine::warn("Delete…"),
            ];
            let chose = cx.entity();
            let close = cx.entity();

            context_menu(
                *at,
                Menu::new("chat-menu", lines)
                    .title(chat.title.clone())
                    .on_choose(move |index, window, cx| {
                        chose.update(cx, |sidebar, cx| sidebar.choose(index, window, cx));
                    }),
                move |_, cx| {
                    close.update(cx, |sidebar, cx| {
                        sidebar.menu = None;
                        cx.notify();
                    });
                },
            )
        });

        div()
            .id("side")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(self.shown_width()))
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .map(|side| match full {
                true => side
                    .pt(px(10.))
                    .px(px(8.))
                    .bg(t.ink)
                    .border_r_1()
                    .border_color(t.border),
                false => side
                    .pt(px(16.))
                    .px(px(12.))
                    .bg(t.deep)
                    .border_r_1()
                    .border_color(t.surface),
            })
            .child(div().h(px(HEAD_HEIGHT)).flex_none())
            .child(self.brand(cx))
            .child(
                div()
                    .id("side-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(if full { 12. } else { 16. }))
                    .pb(px(10.))
                    .overflow_y_scroll()
                    .child(self.links(cx))
                    .children(self.chat_groups(cx))
                    .child(self.views(cx))
                    .when(!self.folded, |list| list.child(self.foot(cx))),
            )
            .children(menu)
    }
}

/// `width` as a width the sidebar may take (`clampWidth`).
pub fn clamp_width(width: f32) -> f32 {
    match width.is_finite() {
        true => {
            f32::from(SideWidth::new(width.round().clamp(0., f32::from(u16::MAX)) as u16).pixels())
        }
        false => SIDE_DEFAULT,
    }
}

/// The sidebar's chats from the server's sessions: pinned first, then the
/// latest, at most 50, an untitled one as New chat (`rows`).
pub fn rows(sessions: Vec<thingy_proto::Session>) -> Vec<ChatRow> {
    let mut rows: Vec<ChatRow> = sessions
        .into_iter()
        .map(|session| ChatRow {
            title: match session.title.trim().is_empty() {
                true => "New chat".into(),
                false => session.title.into(),
            },
            id: session.id,
            pinned: session.pinned,
            updated_at: session.updated_at,
        })
        .collect();

    rows.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then(b.updated_at.cmp(&a.updated_at))
    });
    rows.truncate(MAX_CHATS);
    rows
}
