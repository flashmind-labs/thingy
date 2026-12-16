//! The connect screen (`connect/connect.ts`, `connect-view.tsx`): Thingy,
//! the way to create an assistant in the browser, and the field to paste
//! its address, rising into place as `.dconnect-in` does.

use super::calls;
use crate::{
    link::Link,
    theme::{Detail, Tokens},
    ui::{Button, Mood, Robot, Text, cubic_bezier, px},
};
use gpui_kit::{
    Animation, AnimationExt, App, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyDownEvent, ParentElement, Render, Role, SharedString, Styled,
    Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use std::time::Duration;
use thingy_desktop_core::address::{AddressSource, AssistantAddress};

/// `drise .5s`: up 12px from clear.
const RISE: Duration = Duration::from_millis(500);
const RISE_BY: f32 = 12.;

/// What the screen tells the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectEvent {
    /// The app talks to the pasted assistant now; true when it moved to
    /// another server, whose chats are not this one's.
    Connected { moved: bool },
    /// Left without connecting.
    Back,
}

pub struct ConnectScreen {
    focus: FocusHandle,
    address: Entity<InputState>,
    robot: Entity<Robot>,
    /// What went wrong, empty when nothing did.
    error: SharedString,
    busy: bool,
    /// The browser was opened to create the assistant.
    opened: bool,
    /// There is something to go back to: the app has an address it may
    /// change. Not on first run.
    can_go_back: bool,
    /// The field had the focus once, so Create no longer holds it.
    touched: bool,
    _typing: Subscription,
}

impl EventEmitter<ConnectEvent> for ConnectScreen {}

impl ConnectScreen {
    /// The screen, with why a `thingy://assistant` link did not connect
    /// when one failed.
    pub fn new(link_error: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("iroh:…"));
        let typing = cx.subscribe(&address, |screen, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                screen.error = SharedString::default();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => screen.connect(cx),
            InputEvent::Focus => screen.touched = true,
            InputEvent::Blur => {}
        });
        let can_go_back = Link::global(cx)
            .address()
            .is_some_and(|choice| choice.source != AddressSource::Started);
        let focus = cx.focus_handle();
        // Create my assistant has the focus at first (`autoFocus`).
        window.focus(&focus, cx);

        Self {
            focus,
            address,
            robot: cx.new(|cx| Robot::new(Mood::Idle, 64., cx)),
            error: link_error.unwrap_or_default().into(),
            busy: false,
            opened: false,
            can_go_back,
            touched: false,
            _typing: typing,
        }
    }

    /// Why a `thingy://assistant` link did not connect, over a screen that
    /// already shows: what was typed stays.
    pub fn set_link_error(&mut self, why: String, cx: &mut Context<Self>) {
        self.error = why.into();
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        self.error = SharedString::default();

        match calls::create() {
            Ok(()) => self.opened = true,
            Err(e) => self.error = e.into(),
        }

        cx.notify();
    }

    fn typed(&self, cx: &App) -> String {
        self.address.read(cx).value().trim().to_owned()
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);

        if self.busy || typed.is_empty() {
            return;
        }

        let address = match typed.parse::<AssistantAddress>() {
            Ok(address) => address,
            Err(e) => {
                self.error = e.to_string().into();
                cx.notify();
                return;
            }
        };

        self.error = SharedString::default();
        self.set_busy(true, cx);
        let work = calls::connect(Link::global(cx), address);
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |screen, cx| {
                screen.set_busy(false, cx);

                match done {
                    Ok(moved) => cx.emit(ConnectEvent::Connected { moved }),
                    Err(e) => screen.error = e.into(),
                }

                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        self.address
            .update(cx, |address, cx| address.set_disabled(busy, cx));
        cx.notify();
    }

    /// Keys stay in the screen: Esc goes back when there is somewhere to
    /// go, and Enter creates while Create still has the first focus.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" if self.can_go_back => cx.emit(ConnectEvent::Back),
            "enter" if !self.touched && !self.address.focus_handle(cx).is_focused(window) => {
                self.create(cx)
            }
            _ => {}
        }
    }
}

impl Focusable for ConnectScreen {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ConnectScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let failed = !self.error.is_empty();
        let typed = !self.typed(cx).is_empty();
        let field_focused = self.address.focus_handle(cx).is_focused(window);

        // `.dconnect-create`: the accent, the whole width, 40px.
        let create = div()
            .id("createAssistant")
            .role(Role::Button)
            .aria_label("Create my assistant")
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .min_h(px(40.))
            .mt(px(8.))
            .rounded(t.radius_sm)
            .bg(t.accent)
            .text_color(t.on_accent)
            .text_size(Text::Body.size())
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|s| s.opacity(0.93))
            .on_click(cx.listener(|screen, _, _, cx| screen.create(cx)))
            .child("Create my assistant");

        // `.dconnect-paste`: the field and Connect side by side.
        let field = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .text_size(Text::Note.size())
            .text_color(t.muted)
            .child("Paste your assistant's address")
            .child(
                div()
                    .px(px(10.))
                    .rounded(t.radius_sm)
                    .border_1()
                    // `.dfield.err input` comes after `:focus` in the CSS.
                    .border_color(match () {
                        _ if failed => t.err,
                        _ if field_focused => t.accent,
                        _ => t.border,
                    })
                    .bg(t.surface)
                    .text_color(t.fg)
                    .child(
                        Input::new(&self.address)
                            .appearance(false)
                            .aria_label("Paste your assistant's address")
                            .h(px(34.))
                            .px_0()
                            .py_0()
                            .font_family(t.mono.clone())
                            .text_size(Text::Note.size()),
                    ),
            );
        // `.dconnect-paste .dbtn`: a plain button, 36px to meet the field.
        let can_connect = !self.busy && typed;
        let label = if self.busy {
            "Connecting…"
        } else {
            "Connect"
        };
        let border_hi = t.border_hi;
        let connect = div()
            .id("connectAssistant")
            .role(Role::Button)
            .aria_label(label)
            .flex()
            .flex_none()
            .items_center()
            .min_h(px(36.))
            .px(px(12.))
            .rounded(t.radius_sm)
            .border_1()
            .border_color(t.border)
            .bg(t.elev)
            .text_color(t.fg)
            .text_size(Text::Body.size())
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .when(!can_connect, |d| d.opacity(0.5))
            .when(can_connect, |d| {
                d.hover(move |s| s.border_color(border_hi))
                    .on_click(cx.listener(|screen, _, _, cx| screen.connect(cx)))
            })
            .child(label);
        let paste = div()
            .flex()
            .items_end()
            .gap(px(8.))
            .w_full()
            .mt(px(12.))
            .text_left()
            .child(field)
            .child(connect);

        let inner = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .w_full()
            .max_w(px(400.))
            .relative()
            .child(div().mb(px(8.)).child(self.robot.clone()))
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Set up your assistant"),
            )
            .child(muted(
                "Create your assistant in the browser. It takes a minute, and you only do it once.",
                &t,
            ))
            .child(create)
            .when(self.opened, |d| {
                d.child(
                    muted(
                        "Your browser is open. When your assistant is ready it shows its address: paste it below.",
                        &t,
                    )
                    .text_color(t.fg),
                )
            })
            .child(paste)
            .child(
                div()
                    .id("connectErr")
                    .role(Role::Alert)
                    .min_h(px(18.))
                    .text_size(Text::Body.size())
                    .line_height(px(20.))
                    .text_color(t.err)
                    .child(self.error.clone()),
            )
            .when(self.can_go_back, |d| {
                d.child(
                    Button::new("connectBack", "Back")
                        .quiet()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectEvent::Back))),
                )
            });

        // `--glide` is set only in the simple layout; in Full the rise has
        // no easing to run on, so the web draws it in place.
        let inner = match t.detail {
            Detail::Simple => inner
                .with_animation(
                    "rise",
                    Animation::new(RISE).with_easing(cubic_bezier(t.glide)),
                    |d, p| d.opacity(p).top(px(RISE_BY * (1. - p))),
                )
                .into_any_element(),
            Detail::Full => inner.into_any_element(),
        };

        div()
            .id("connect")
            .role(Role::Dialog)
            .aria_label("Set up your assistant")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .overflow_y_scroll()
            .px(px(24.))
            .py(px(32.))
            .bg(t.ink)
            .text_color(t.fg)
            .font_family(t.body.clone())
            .text_center()
            .child(inner)
    }
}

/// `.dconnect p`: 14/20 in `--muted`.
fn muted(text: &'static str, t: &Tokens) -> gpui_kit::Div {
    div()
        .text_size(Text::Body.size())
        .line_height(px(20.))
        .text_color(t.muted)
        .child(text)
}
