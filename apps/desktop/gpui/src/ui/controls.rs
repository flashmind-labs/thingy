//! The controls: buttons as `.dbtn` draws them (plain on `--elev`, primary
//! on the accent, quiet with no box until hovered, any of them in the error
//! color for an action that removes something), the on/off switch and the
//! spinner.

use super::scale::px;
use super::{
    icons::{Icon, icon},
    scale::{Text, cubic_bezier},
};
use crate::theme::Tokens;
use gpui_kit::{
    Animation, AnimationExt, App, ClickEvent, Div, ElementId, FontWeight, IntoElement,
    ParentElement, RenderOnce, Role, SharedString, Styled, Toggled, Transformation, Window, div,
    percentage, prelude::*,
};
use std::time::Duration;

/// How a button stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonLook {
    /// `.dbtn`: a hairline box on `--elev`.
    #[default]
    Plain,
    /// `.dbtn.pri`: the accent, for the one action a view leads to.
    Primary,
    /// `.dbtn.quiet`: muted text, a box only on hover.
    Quiet,
}

/// `.dbtn` or `.dbtn.small`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonSize {
    #[default]
    Normal,
    Small,
}

/// A key cap, `kbd`: 11/16 in `--fg` on `--elev` with a hairline.
pub fn keycap(keys: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_none()
        .justify_center()
        .items_center()
        .min_w(px(18.))
        .px(px(5.))
        .rounded(px(4.))
        .border_1()
        .border_color(t.border)
        .bg(t.elev)
        .text_color(t.fg)
        .text_size(Text::Caption.size())
        .line_height(Text::Caption.line())
        .font_weight(FontWeight::NORMAL)
        .child(keys.into())
}

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    look: ButtonLook,
    size: ButtonSize,
    /// `.warn`: the error color, for removing or denying.
    danger: bool,
    disabled: bool,
    icon: Option<Icon>,
    keys: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            look: ButtonLook::default(),
            size: ButtonSize::default(),
            danger: false,
            disabled: false,
            icon: None,
            keys: None,
            on_click: None,
        }
    }

    pub fn look(mut self, look: ButtonLook) -> Self {
        self.look = look;
        self
    }

    pub fn primary(self) -> Self {
        self.look(ButtonLook::Primary)
    }

    pub fn quiet(self) -> Self {
        self.look(ButtonLook::Quiet)
    }

    pub fn small(mut self) -> Self {
        self.size = ButtonSize::Small;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The key that presses it, in a cap after the label.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx);
        let (fg, border, border_hi) = (t.fg, t.border, t.border_hi);

        let (color, background, edge, weight) = match self.look {
            ButtonLook::Plain => (t.fg, Some(t.elev), Some(t.border), FontWeight::MEDIUM),
            ButtonLook::Primary => (t.on_accent, Some(t.accent), None, FontWeight::SEMIBOLD),
            ButtonLook::Quiet => (t.muted, None, None, FontWeight::MEDIUM),
        };
        let color = match self.look {
            ButtonLook::Plain | ButtonLook::Quiet if self.danger => t.err,
            _ => color,
        };
        let (height, pad, text, gap) = match self.size {
            ButtonSize::Normal => (28., 11., Text::Control.size(), 6.),
            ButtonSize::Small => (22., 9., Text::Note.size(), 4.),
        };

        let button = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(gap))
            .min_h(px(height))
            .px(px(pad))
            .rounded(t.radius_sm)
            .border_1()
            .border_color(edge.unwrap_or(gpui_kit::transparent_black()))
            .when_some(background, |b, bg| b.bg(bg))
            .text_color(color)
            .text_size(text)
            .font_weight(weight)
            .whitespace_nowrap();
        let button = match self.look {
            _ if self.disabled => button.opacity(0.5),
            ButtonLook::Plain => button.hover(move |s| s.border_color(border_hi)),
            ButtonLook::Primary => button,
            ButtonLook::Quiet if self.danger => button.hover(move |s| s.border_color(border)),
            ButtonLook::Quiet => button.hover(move |s| s.text_color(fg).border_color(border)),
        };
        let keys = self.keys.map(|keys| match self.look {
            // `.dbtn.pri kbd`: the label's color over 18% of it.
            ButtonLook::Primary => keycap(keys, t)
                .bg(t.on_accent.opacity(0.18))
                .border_color(gpui_kit::transparent_black())
                .text_color(t.on_accent),
            ButtonLook::Plain | ButtonLook::Quiet => keycap(keys, t),
        });

        button
            .when_some(self.icon, |b, glyph| b.child(icon(glyph, 14., color)))
            .child(self.label)
            .children(keys)
            .when_some(self.on_click.filter(|_| !self.disabled), |b, f| {
                b.on_click(f)
            })
    }
}

/// The switch, `.dswitch`: 30 by 18 on `--border`, the accent when on, its
/// knob sliding 12px in .2s on `--ease`.
const SLIDE: Duration = Duration::from_millis(200);
/// How far the knob travels, from 2px in.
const TRAVEL: f32 = 12.;

type OnToggle = Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Switch {
    /// What it turns on, for screen readers; it also names the switch.
    label: SharedString,
    on: bool,
    on_toggle: Option<OnToggle>,
}

/// What a switch remembers between frames: the state it last drew, and how
/// many times it changed, which names the slide so a new one starts.
struct Seen {
    on: bool,
    flips: usize,
}

impl Switch {
    pub fn new(label: impl Into<SharedString>, on: bool) -> Self {
        Self {
            label: label.into(),
            on,
            on_toggle: None,
        }
    }

    pub fn on_toggle(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let on = self.on;
        let seen = window.use_keyed_state(ElementId::Name(self.label.clone()), cx, |_, _| Seen {
            on,
            flips: 0,
        });
        let flips = seen.update(cx, |seen, _| {
            if seen.on != on {
                seen.on = on;
                seen.flips += 1;
            }
            seen.flips
        });

        let at = move |progress: f32| {
            let (from, to) = if on { (0., TRAVEL) } else { (TRAVEL, 0.) };
            px(2. + from + (to - from) * progress)
        };
        let knob = div()
            .absolute()
            .top(px(2.))
            .size(px(14.))
            .rounded_full()
            .bg(t.fg);
        let knob = match flips {
            0 => knob.left(at(1.)).into_any_element(),
            _ => knob
                .with_animation(
                    ("slide", flips),
                    Animation::new(SLIDE).with_easing(cubic_bezier(t.ease)),
                    move |knob, p| knob.left(at(p)),
                )
                .into_any_element(),
        };

        div()
            .id(ElementId::Name(self.label.clone()))
            .role(Role::Switch)
            .aria_label(self.label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .relative()
            .flex_none()
            .w(px(30.))
            .h(px(18.))
            .rounded(t.radius_sm)
            .bg(if on { t.accent } else { t.border })
            .child(knob)
            .when_some(self.on_toggle, |d, f| {
                d.on_click(move |_: &ClickEvent, window, cx| f(&!on, window, cx))
            })
    }
}

/// One turn of `spin` in style.css.
const SPIN: Duration = Duration::from_millis(800);

/// A spinner, `.dspin`: a ring in `--border` whose top quarter, in the
/// accent, turns once every .8s. Every spinner turns on one shared clock, so
/// one drawn again goes on where the last left off, as `Spinner` in
/// `ui/kit.tsx` does.
pub fn spinner(size: f32, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);

    div()
        .relative()
        .flex_none()
        .size(px(size))
        .child(icon(Icon::Ring, size, t.border).absolute())
        .child(icon(Icon::Arc, size, t.accent).absolute().with_animation(
            "spin",
            Animation::new(SPIN).repeat_synced(),
            |arc, turn| arc.with_transformation(Transformation::rotate(percentage(turn))),
        ))
}
