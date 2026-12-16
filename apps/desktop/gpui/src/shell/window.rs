//! The main window (`center/window-shell.tsx`): the sidebar, the grip on
//! its edge, the title bar and the pane, and the sheets over them. It owns
//! the window's keys, keeps its frame for the next launch and follows the
//! core's news of signing in and of chats changing.

use super::{
    frame,
    keys::{self, *},
    pane::{self, Overlay},
    route::{Page, Route},
    router::Router,
    sidebar::{SIDE_DEFAULT, SIDE_STEP, Sidebar},
};
use crate::{
    connect::{ConnectEvent, ConnectScreen},
    link::Link,
    prefs::Prefs,
    report::{ReportClosed, ReportSheet},
    theme::{Detail, Tokens},
    ui::{Button, Icon, Sheet, cubic_bezier, icon, px, zoom},
};
use gpui_kit::{
    Animation, AnimationExt, AnyView, ClickEvent, Context, CursorStyle, Entity, FocusHandle,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::*,
};
use std::time::Duration;
use thingy_desktop_core::events::CoreEvent;

/// How long the window rests after a move or resize before its frame is
/// saved.
const SAVE_PAUSE: Duration = Duration::from_millis(400);
/// A new page fades in from half drawn, short, so it reads as there at once.
const PAGE_FADE: Duration = Duration::from_millis(100);

/// The grip being dragged: where the press was, in window pixels, and the
/// sidebar's width then, in CSS pixels.
#[derive(Debug, Clone, Copy)]
struct Drag {
    from: f32,
    start: f32,
}

pub struct Center {
    focus: FocusHandle,
    grip: FocusHandle,
    router: Entity<Router>,
    sidebar: Entity<Sidebar>,
    pane: AnyView,
    /// The route the pane shows, to tell when it changes.
    shown: Option<Route>,
    /// Counts page changes, so each new page fades in.
    pages: usize,
    drag: Option<Drag>,
    /// The grip has the focus from the keyboard, so it shows
    /// (`:focus-visible`).
    grip_keyed: bool,
    frame_save: Option<Task<()>>,
    /// The Report a problem sheet while the router has it open.
    report: Option<(Entity<ReportSheet>, Subscription)>,
    /// The connect screen over the whole window, while it shows.
    connect: Option<(Entity<ConnectScreen>, Subscription)>,
    _subscriptions: Vec<Subscription>,
    _events: Task<()>,
}

impl Center {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let status = Link::global(cx).status();
        let router = cx.new(|_| Router::new(status));
        let sidebar = cx.new(|cx| Sidebar::new(router.clone(), cx));
        let subscriptions = vec![
            cx.observe_in(&router, window, |center, _, window, cx| {
                center.route_changed(window, cx);
            }),
            cx.observe(&sidebar, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, |center, window, cx| {
                center.save_frame_later(window, cx);
            }),
        ];
        let events = Self::follow_core(router.clone(), sidebar.clone(), window, cx);
        router.update(cx, |router, cx| router.go_home(cx));

        let mut center = Self {
            focus,
            grip: cx.focus_handle(),
            pane: pane::open(&Route::NEW_CHAT, window, cx),
            router,
            sidebar,
            shown: None,
            pages: 0,
            drag: None,
            grip_keyed: false,
            frame_save: None,
            report: None,
            connect: None,
            _subscriptions: subscriptions,
            _events: events,
        };

        center.route_changed(window, cx);

        // With no assistant there is nothing to talk to: the connect
        // screen comes first (`needs_address`).
        if Link::global(cx).address().is_none() {
            center.show_connect(None, window, cx);
        }

        center
    }

    /// Follows the core: signing in or out changes what the window shows,
    /// and the chat rows follow other devices.
    fn follow_core(
        router: Entity<Router>,
        sidebar: Entity<Sidebar>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let Some(mut events) = Link::global(cx).events() else {
            return Task::ready(());
        };

        cx.spawn_in(window, async move |center, cx| {
            loop {
                let event = match events.recv().await {
                    Ok(event) => event,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                };
                // A `thingy://assistant` link that failed shows the
                // connect screen with why.
                if let CoreEvent::AssistantFailed(why) = &event {
                    let why = why.clone();
                    center
                        .update_in(cx, |center, window, cx| {
                            center.show_connect(Some(why), window, cx);
                        })
                        .ok();
                    continue;
                }

                cx.update(|_, cx| match event {
                    CoreEvent::LinkState(_) | CoreEvent::SignedOut(_) => {
                        let status = Link::global(cx).status();
                        router.update(cx, |router, cx| router.set_status(status, cx));
                    }
                    CoreEvent::SessionsChanged(_)
                    | CoreEvent::GroupChanged(_)
                    | CoreEvent::ChatsSynced => {
                        sidebar.update(cx, |sidebar, cx| sidebar.reload_soon(cx));
                    }
                    _ => {}
                })
                .ok();
            }
        })
    }

    /// Shows the connect screen over the window, with why a link failed
    /// when one did; a second call only updates why.
    fn show_connect(&mut self, why: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((screen, _)) = &self.connect {
            if let Some(why) = why {
                screen.update(cx, |screen, cx| screen.set_link_error(why, cx));
            }

            return;
        }

        let screen = cx.new(|cx| ConnectScreen::new(why, window, cx));
        let done = cx.subscribe_in(&screen, window, |center, _, event, window, cx| {
            center.connect = None;
            window.focus(&center.focus, cx);

            if let ConnectEvent::Connected { .. } = event {
                let status = Link::global(cx).status();
                center.router(cx, |router, cx| {
                    router.set_status(status, cx);
                    router.go_home(cx);
                });
            }

            cx.notify();
        });

        self.connect = Some((screen, done));
        cx.notify();
    }

    /// Opens the report sheet when the router opens it and drops it when
    /// it closes, so each opening starts on the form.
    fn sync_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.router.read(cx).overlay() == Some(Overlay::Report);

        match (wanted, self.report.is_some()) {
            (true, false) => {
                let sheet = cx.new(|cx| ReportSheet::new(window, cx));
                let closed =
                    cx.subscribe_in(&sheet, window, |center, _, _: &ReportClosed, window, cx| {
                        window.focus(&center.focus, cx);
                        center.router(cx, |router, cx| router.close(cx));
                    });
                self.report = Some((sheet, closed));
            }
            (false, true) => self.report = None,
            _ => {}
        }
    }

    /// Opens the page the router moved to, fading it in.
    fn route_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_report(window, cx);
        let current = self.router.read(cx).current().cloned();

        if current != self.shown {
            if let Some(route) = &current {
                self.pane = pane::open(route, window, cx);

                if self.shown.is_some() {
                    self.pages += 1;
                }
            }

            self.shown = current;
        }

        cx.notify();
    }

    /// Saves where the window is once it has rested, unless it is
    /// minimized, maximized or full screen.
    fn save_frame_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let normal = !window.is_maximized() && !window.is_fullscreen();
        let Some(frame) = frame::frame(window.window_bounds()).filter(|_| normal) else {
            return;
        };

        self.frame_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SAVE_PAUSE).await;
            cx.update(|cx| {
                if Prefs::global(cx).saved().window != Some(frame) {
                    Prefs::update(cx, |saved| saved.window = Some(frame));
                }
            });
        }));
    }

    fn router<R>(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Router, &mut Context<Router>) -> R,
    ) -> R {
        self.router.update(cx, f)
    }

    /// ⌘M ⌘J ⌘L: a page of the assistant, which does nothing without an
    /// account (`keyHidden`).
    fn account_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.router(cx, |router, cx| {
            if router.subscribed() {
                router.go(Route::Page(page), cx);
            }
        });
    }

    /// Esc closes a sheet, the sidebar's first.
    fn dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        // The connect screen and the report sheet keep their own Esc: one
        // stays while busy, the other on first run.
        if self.connect.is_some() {
            return;
        }

        if let Some((report, _)) = &self.report {
            return report.update(cx, |report, cx| report.cancel(cx));
        }

        if self.sidebar.read(cx).has_sheet() {
            return self
                .sidebar
                .update(cx, |sidebar, cx| sidebar.close_sheet(cx));
        }

        if self.router.read(cx).overlay().is_some() {
            return self.router(cx, |router, cx| router.close(cx));
        }

        cx.propagate();
    }

    /// The grip's arrow keys, 16px a press; the page's own arrow keys are
    /// for its lists, not for this.
    fn grip_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let step = match event.keystroke.key.as_str() {
            "left" => -SIDE_STEP,
            "right" => SIDE_STEP,
            _ => return,
        };

        cx.stop_propagation();
        self.grip_keyed = true;
        self.sidebar.update(cx, |sidebar, cx| {
            let width = sidebar.width() + step;
            sidebar.set_width(width, cx);
        });
    }

    fn grip_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.grip, cx);
        self.grip_keyed = false;
        self.drag = Some(Drag {
            from: f32::from(event.position.x),
            start: self.sidebar.read(cx).width(),
        });
        cx.stop_propagation();
        cx.notify();
    }

    fn grip_click(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.click_count() == 2 {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_width(SIDE_DEFAULT, cx));
        }
    }

    fn drag_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else {
            return;
        };

        if event.pressed_button != Some(MouseButton::Left) {
            return self.drag_end(cx);
        }

        let moved = (f32::from(event.position.x) - drag.from) / zoom();
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.resize(drag.start + moved, cx));
    }

    fn drag_end(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.save_width(cx));
            cx.notify();
        }
    }

    /// The title bar (`.cc-top`): the page's title and line, its buttons,
    /// and the notices' bell.
    fn top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let full = t.detail == Detail::Full;
        let route = self.router.read(cx).current().cloned();
        let sidebar = self.sidebar.read(cx);
        let chat = match &route {
            Some(Route::Chat(Some(id))) => sidebar.chat(id).cloned(),
            _ => None,
        };
        let (title, sub): (SharedString, SharedString) = match (&route, &chat) {
            (None, _) => ("Thingy".into(), "".into()),
            (Some(_), Some(chat)) => (chat.title.clone(), "".into()),
            (Some(route), None) => {
                let (title, sub) = route.title();
                (title.into(), sub.into())
            }
        };
        let notices_open = self.router.read(cx).overlay() == Some(Overlay::Notices);
        let (elev, fg, muted) = (t.elev, t.fg, t.muted);

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .map(|top| match full {
                true => top
                    .min_h(px(38.))
                    .px(px(16.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(t.border),
                false => top.min_h(px(40.)).px(px(24.)).py(px(8.)),
            })
            .child(
                div()
                    .whitespace_nowrap()
                    .text_color(t.fg)
                    .map(|title| match full {
                        true => title
                            .text_size(px(20.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::EXTRA_BOLD),
                        false => title
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD),
                    })
                    .child(title),
            )
            .when(full && !sub.is_empty(), |top| {
                top.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(sub),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_none()
                    .gap(px(6.))
                    .when_some(chat, |tools, chat| {
                        let label = if chat.pinned { "Unpin" } else { "Pin" };
                        tools.child(Button::new("pin", label).on_click(cx.listener(
                            move |center, _, _, cx| {
                                center.sidebar.update(cx, |sidebar, cx| {
                                    sidebar.set_pinned(&chat, !chat.pinned, cx);
                                });
                            },
                        )))
                    }),
            )
            .child(
                div()
                    .id("bell")
                    .role(Role::Button)
                    .aria_label("Notifications")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .when(full, |bell| bell.border_1().border_color(t.border))
                    .when(notices_open, |bell| bell.bg(elev))
                    .hover(move |s| s.bg(elev))
                    .child(icon(Icon::Bell, 15., if notices_open { fg } else { muted }))
                    .on_click(cx.listener(|center, _, _, cx| {
                        center.router(cx, |router, cx| router.toggle(Overlay::Notices, cx));
                    })),
            )
    }

    /// The grip on the sidebar's edge (`.cc-grip`): 6px across its border,
    /// a 2px accent line while hovered, focused or dragged.
    fn grip(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);
        let accent = t.accent;
        let width = self.sidebar.read(cx).width();
        let lit = self.drag.is_some() || (self.grip_keyed && self.grip.is_focused(window));

        div()
            .id("side-grip")
            .role(Role::Splitter)
            .aria_label("Resize the sidebar")
            .group("grip")
            .track_focus(&self.grip)
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(width - 3.))
            .w(px(6.))
            .cursor(CursorStyle::ResizeLeftRight)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(2.))
                    .w(px(2.))
                    .when(lit, |line| line.bg(accent))
                    .group_hover("grip", move |s| s.bg(accent)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::grip_down))
            .on_click(cx.listener(Self::grip_click))
            .on_key_down(cx.listener(Self::grip_key))
    }

    /// What opens over the page: the sidebar's sheet, else the router's.
    /// Their views come with the packages that port them; until then each
    /// is an empty sheet with its title.
    fn overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if let Some(sheet) = self.sidebar.update(cx, |sidebar, cx| sidebar.sheet(cx)) {
            return Some(sheet);
        }

        if let Some((report, _)) = &self.report {
            return Some(report.clone().into_any_element());
        }

        let overlay = self.router.read(cx).overlay()?;
        let router = self.router.clone();

        Some(
            Sheet::new("overlay", overlay.title())
                .on_close(move |_, cx| router.update(cx, |router, cx| router.close(cx)))
                .into_any_element(),
        )
    }
}

impl Render for Center {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // gpui-component's widgets size in rems; they zoom with the rest.
        window.set_rem_size(px(16.));
        let t = Tokens::global(cx).clone();
        let folded = self.sidebar.read(cx).folded();
        let pane = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(self.pane.clone())
            .with_animation(
                ("page", self.pages),
                Animation::new(PAGE_FADE).with_easing(cubic_bezier(t.ease)),
                |pane, p| pane.opacity(0.5 + 0.5 * p),
            );

        div()
            .id("center")
            // While the connect screen shows, the window's keys stay off,
            // as the web screen keeps them from the window behind it.
            .when(self.connect.is_none(), |root| {
                root.key_context(keys::CONTEXT)
            })
            .track_focus(&self.focus)
            .relative()
            .flex()
            .size_full()
            .bg(t.ink)
            .text_color(t.fg)
            .font_family(t.body.clone())
            .when(self.drag.is_some(), |root| {
                root.cursor(CursorStyle::ResizeLeftRight)
            })
            .on_action(cx.listener(|center, _: &Back, _, cx| {
                center.router(cx, |router, cx| router.step(false, cx));
            }))
            .on_action(cx.listener(|center, _: &Forward, _, cx| {
                center.router(cx, |router, cx| router.step(true, cx));
            }))
            .on_action(cx.listener(|_, _: &CloseWindow, _, cx| cx.hide()))
            .on_action(cx.listener(|center, _: &OpenPalette, _, cx| {
                center.router(cx, |router, cx| router.open(Overlay::Palette, cx));
            }))
            .on_action(cx.listener(|center, _: &OpenSettings, _, cx| {
                center.router(cx, |router, cx| router.open(Overlay::Settings, cx));
            }))
            .on_action(cx.listener(|center, _: &ToggleShortcuts, _, cx| {
                center.router(cx, |router, cx| router.toggle(Overlay::Shortcuts, cx));
            }))
            .on_action(cx.listener(|center, _: &ToggleNotices, _, cx| {
                center.router(cx, |router, cx| router.toggle(Overlay::Notices, cx));
            }))
            .on_action(cx.listener(|center, _: &ReportProblem, _, cx| {
                center.router(cx, |router, cx| router.open(Overlay::Report, cx));
            }))
            .on_action(cx.listener(|center, _: &ShowMemories, _, cx| {
                center.account_page(Page::Memories, cx);
            }))
            .on_action(cx.listener(|center, _: &ShowRoutines, _, cx| {
                center.account_page(Page::Routines, cx);
            }))
            .on_action(cx.listener(|center, _: &ShowSkills, _, cx| {
                center.account_page(Page::Skills, cx);
            }))
            .on_action(cx.listener(|center, _: &ToggleSidebar, _, cx| {
                center
                    .sidebar
                    .update(cx, |sidebar, cx| sidebar.toggle_fold(cx));
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &ZoomWindow, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(Self::dismiss))
            .on_mouse_move(cx.listener(Self::drag_move))
            .capture_any_mouse_up(cx.listener(|center, _: &MouseUpEvent, _, cx| {
                center.drag_end(cx);
            }))
            .child(self.sidebar.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(t.ink)
                    .child(self.top(cx))
                    .child(pane),
            )
            .when(!folded, |root| root.child(self.grip(window, cx)))
            .children(self.overlay(cx))
            .children(self.connect.as_ref().map(|(screen, _)| screen.clone()))
    }
}
