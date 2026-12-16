//! What draws over a view: menus (`.cc-menu`), tooltips, sheets on a scrim
//! (`.am-scrim`, `.am-sheet`) and the panels that cover a whole view
//! (`.dover`), each fading in as the CSS does.

use super::scale::px;
use super::{
    controls::keycap,
    scale::{Text, cubic_bezier, lift, menu_shadow, pop_shadow},
};
use crate::theme::Tokens;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, AnyView, App, Context, ElementId, FontWeight, Hsla,
    IntoElement, MouseButton, ParentElement, Pixels, Point, Render, RenderOnce, Role, SharedString,
    Styled, Window, anchored, deferred, div, prelude::*, rgb,
};
use std::time::Duration;

/// A line of a menu, as `menu.ts` lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuLine {
    Action {
        label: SharedString,
        /// `.warn`: removes or ends something.
        warn: bool,
        disabled: bool,
    },
    /// A choice that is on or off, ticked when on.
    Toggle {
        label: SharedString,
        checked: bool,
    },
    /// A heading over the lines after it (`.lbl`).
    Heading(SharedString),
    Separator,
}

impl MenuLine {
    pub fn action(label: impl Into<SharedString>) -> Self {
        Self::Action {
            label: label.into(),
            warn: false,
            disabled: false,
        }
    }

    pub fn warn(label: impl Into<SharedString>) -> Self {
        Self::Action {
            label: label.into(),
            warn: true,
            disabled: false,
        }
    }

    pub fn disabled(label: impl Into<SharedString>) -> Self {
        Self::Action {
            label: label.into(),
            warn: false,
            disabled: true,
        }
    }

    pub fn toggle(label: impl Into<SharedString>, checked: bool) -> Self {
        Self::Toggle {
            label: label.into(),
            checked,
        }
    }
}

type OnChoose = Box<dyn Fn(usize, &mut Window, &mut App) + 'static>;

/// A menu, `.cc-menu`: its title in small dim type, then its lines. A
/// choice reports the line's index in `lines`.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    title: Option<SharedString>,
    lines: Vec<MenuLine>,
    on_choose: Option<OnChoose>,
}

impl Menu {
    pub fn new(id: impl Into<ElementId>, lines: Vec<MenuLine>) -> Self {
        Self {
            id: id.into(),
            title: None,
            lines,
            on_choose: None,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn on_choose(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Menu {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let hover = t.fg.opacity(0.07);
        let choose = self.on_choose.map(std::rc::Rc::new);
        let heading = |text: SharedString| {
            div()
                .pt(px(4.))
                .pb(px(3.))
                .px(px(10.))
                .max_w(px(260.))
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(Text::Caption.size())
                .line_height(px(13.))
                .text_color(t.dim)
                .child(text)
        };

        let lines = self.lines.into_iter().enumerate().map(|(at, line)| {
            let item = |label: SharedString, color: Hsla| {
                div()
                    .id(at)
                    .role(Role::MenuItem)
                    .aria_label(label.clone())
                    .flex()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(t.radius_sm)
                    .text_size(Text::Control.size())
                    .line_height(px(15.))
                    .text_color(color)
                    .child(label)
            };
            let pick = |item: gpui_kit::Stateful<gpui_kit::Div>| match &choose {
                Some(f) => {
                    let f = f.clone();
                    item.hover(move |s| s.bg(hover))
                        .on_click(move |_, window, cx| f(at, window, cx))
                }
                None => item.hover(move |s| s.bg(hover)),
            };

            match line {
                MenuLine::Action {
                    label,
                    warn,
                    disabled,
                } => {
                    let item = item(label, if warn { t.err } else { t.fg });
                    match disabled {
                        true => item.opacity(0.5).into_any_element(),
                        false => pick(item).into_any_element(),
                    }
                }
                MenuLine::Toggle { label, checked } => pick(
                    item(label, t.fg)
                        .when(checked, |d| d.child(div().text_color(t.dim).child("✓"))),
                )
                .into_any_element(),
                MenuLine::Heading(text) => heading(text).into_any_element(),
                MenuLine::Separator => div()
                    .h(px(1.))
                    .mx(px(2.))
                    .my(px(4.))
                    .bg(t.border)
                    .into_any_element(),
            }
        });

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .min_w(px(150.))
            .max_w(px(360.))
            .p(px(4.))
            .rounded(t.radius_sm)
            .border_1()
            .border_color(t.border)
            .bg(t.elev)
            .shadow(menu_shadow())
            .when_some(self.title, |d, title| d.child(heading(title)))
            .children(lines)
    }
}

/// `menu` as a right-click menu at `at` in the window, kept 4px inside its
/// edges and drawn above everything (`MenuBox`). A press outside it calls
/// `close`.
pub fn context_menu(
    at: Point<Pixels>,
    menu: Menu,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(4.))
            .child(
                div()
                    // Rows under the menu must not take its clicks.
                    .occlude()
                    .on_mouse_down_out(move |_, window, cx| close(window, cx))
                    .child(menu),
            ),
    )
    .with_priority(2)
}

/// A tooltip's box: 12.5/17 on `--elev` with a hairline and a soft shadow
/// (`.dmap .tip`).
pub fn tip(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);

    div()
        .max_w(px(300.))
        .px(px(9.))
        .py(px(5.))
        .rounded(t.radius_sm)
        .border_1()
        .border_color(t.border)
        .bg(t.elev)
        .shadow(lift(6., 18., 0.45))
        .text_size(Text::Control.size())
        .line_height(px(17.))
        .text_color(t.fg)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(text.into())
}

/// A tooltip as a view, for `.tooltip(tooltip("Pin"))` on a stateful element.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text: SharedString = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The pointer sits on the tooltip's corner; this clears it.
        div().pl(px(10.)).pt(px(16.)).child(tip(self.0.clone(), cx))
    }
}

/// How long the scrim behind a sheet takes to fade in (`.am-scrim`).
const SCRIM_FADE: Duration = Duration::from_millis(150);
/// How long a panel over a whole view takes to fade in (`.dover`).
const OVER_FADE: Duration = Duration::from_millis(160);

fn fade_in<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    element: E,
    length: Duration,
    ease: [f32; 4],
) -> impl IntoElement {
    element.with_animation(
        id,
        Animation::new(length).with_easing(cubic_bezier(ease)),
        |element, p| element.opacity(p),
    )
}

type OnClose = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// A sheet over the window, `.am-sheet` on `.am-scrim`: 560px wide, 90px
/// from the top, on the shade at 45%. A press on the scrim calls `close`.
/// Esc is the owner's to handle, since it owns the focus.
#[derive(IntoElement)]
pub struct Sheet {
    id: ElementId,
    title: SharedString,
    body: Vec<AnyElement>,
    foot: Vec<AnyElement>,
    close: Option<OnClose>,
}

impl Sheet {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            body: Vec::new(),
            foot: Vec::new(),
            close: None,
        }
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body.push(child.into_any_element());
        self
    }

    /// A button in the row at the bottom, right-aligned in order
    /// (`.gp-foot`).
    pub fn button(mut self, button: impl IntoElement) -> Self {
        self.foot.push(button.into_any_element());
        self
    }

    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.close = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Sheet {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx).clone();

        let sheet = div()
            .id("sheet")
            .w(px(560.))
            .px(px(20.))
            .py(px(18.))
            .rounded(t.radius)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .shadow(pop_shadow())
            .text_color(t.fg)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .mb(px(12.))
                    .child(
                        div()
                            .text_size(Text::Title.size())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title),
                    )
                    .child(keycap("esc", &t).opacity(0.7)),
            )
            .children(self.body)
            .when(!self.foot.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .justify_end()
                        .mt(px(14.))
                        .children(self.foot),
                )
            });

        let scrim = div()
            .id(self.id)
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(90.))
            .pb(px(24.))
            .bg(Into::<Hsla>::into(rgb(0x000000)).opacity(0.45))
            .when_some(self.close, |d, close| {
                d.on_mouse_down(MouseButton::Left, move |_, window, cx| close(window, cx))
            })
            .child(sheet);

        deferred(fade_in("fade", scrim, SCRIM_FADE, t.ease)).with_priority(1)
    }
}

/// A line of a sheet's text (`.am-msg`), in the error color when `bad`.
pub fn sheet_text(text: impl Into<SharedString>, bad: bool, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);

    div()
        .mb(px(12.))
        .text_size(Text::Small.size())
        .when(bad, |d| d.text_color(t.err))
        .child(text.into())
}

/// A panel over the whole view, `.dover`: `--deep`, a title row with a
/// hairline under it, fading in over .16s.
#[derive(IntoElement)]
pub struct Over {
    id: ElementId,
    title: SharedString,
    note: Option<SharedString>,
    body: Vec<AnyElement>,
}

impl Over {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            note: None,
            body: Vec::new(),
        }
    }

    /// Small text after the title (`.vt small`).
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body.push(child.into_any_element());
        self
    }
}

impl RenderOnce for Over {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx).clone();

        let over = div()
            .id(self.id)
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(t.deep)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .text_size(Text::Body.size())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title),
                    )
                    .when_some(self.note, |d, note| {
                        d.child(
                            div()
                                .text_size(Text::Note.size())
                                .text_color(t.muted)
                                .child(note),
                        )
                    }),
            )
            .children(self.body);

        fade_in("fade", over, OVER_FADE, t.ease)
    }
}
