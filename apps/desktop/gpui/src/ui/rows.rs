//! The sidebar's pieces: section labels, rows, key caps and the
//! placeholder bars a list shows while it loads.

use super::icons::{Icon, icon};
use super::scale::px;
use crate::theme::{Detail, LabelCase, Tokens};
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, Styled, Window, div, prelude::*, relative,
};

/// A section's title in the skin's label style (`.cc-grp h3`, `.dsec`):
/// `--label-size`, weight 600, `--label-case`, in `--dim`.
pub fn section_label(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);
    let text: SharedString = text.into();
    let text = match t.label_case {
        LabelCase::Upper => text.to_uppercase().into(),
        LabelCase::AsWritten => text,
    };

    // The simple layout sets 16px; the full one leaves CSS's `normal`.
    let line = match t.detail {
        Detail::Simple => px(16.),
        Detail::Full => t.label_size * 1.2,
    };

    div()
        .text_size(t.label_size)
        .line_height(line)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.dim)
        .child(text)
}

/// How a sidebar row stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowLook {
    /// A chat or a view (`.cc-si`).
    Plain,
    /// Search, drawn as a field (`.cc-si.cc-search`).
    Field,
    /// New chat, a filled chip (`.cc-nav .cc-si:not(.cc-search)`).
    Chip,
}

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A sidebar row, as the simple layout draws `.cc-si`: 14/20 text in
/// `--muted`, `4px 8px`, `--radius-sm`; `--fg` on hover and `--elev` behind
/// the current one.
#[derive(IntoElement)]
pub struct SideRow {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    look: RowLook,
    current: bool,
    shortcut: Option<SharedString>,
    folded: bool,
    on_click: Option<OnClick>,
}

impl SideRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            look: RowLook::Plain,
            current: false,
            shortcut: None,
            folded: false,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn look(mut self, look: RowLook) -> Self {
        self.look = look;
        self
    }

    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// The key that opens it, shown only in the full layout.
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }

    /// In a folded sidebar: the icon alone, centered
    /// (`.side-collapsed .cc-si`).
    pub fn folded(mut self, folded: bool) -> Self {
        self.folded = folded;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for SideRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx);

        if t.detail == Detail::Full {
            return self.render_full(cx).into_any_element();
        }

        let (fg, hover) = (t.fg, t.hover);
        // `.cc-si svg` stays `--muted`; the chip's follows its text.
        let glyph_color = match self.look {
            RowLook::Chip => t.fg,
            RowLook::Plain | RowLook::Field => t.muted,
        };
        let shortcut = self.shortcut.filter(|_| t.detail == Detail::Full);
        let row = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .min_h(px(28.))
            .px(px(8.))
            .py(px(4.))
            .rounded(t.radius_sm)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(t.muted)
            .cursor_pointer()
            .whitespace_nowrap();
        let row = match self.look {
            RowLook::Plain if self.current => row.bg(t.elev).text_color(t.fg),
            RowLook::Plain => row.hover(move |s| s.text_color(fg)),
            RowLook::Field => row
                .min_h(px(32.))
                .px(px(12.))
                .border_1()
                .border_color(t.elev)
                .hover(move |s| s.text_color(fg)),
            RowLook::Chip => row
                .min_h(px(36.))
                .px(px(12.))
                .py(px(8.))
                .bg(t.elev)
                .text_color(t.fg)
                .font_weight(FontWeight::MEDIUM)
                .hover(move |s| s.bg(hover)),
        };

        let folded = self.folded;

        row.active(|s| s.opacity(0.9))
            .when(folded, |row| row.justify_center())
            .when_some(self.icon, |row, glyph| {
                row.child(icon(glyph, 16., glyph_color))
            })
            .when(!folded, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(self.label),
                )
                .when_some(shortcut, |row, keys| row.child(kbd(keys, cx)))
            })
            .when_some(self.on_click, |row, f| row.on_click(f))
            .into_any_element()
    }
}

impl SideRow {
    /// The row as the full layout draws `.cc-si`: 13px text at 86% of
    /// `--fg`, `5px 8px`, `--hover` behind it on hover and the accent at
    /// 26% behind the current one. Search and New chat look like any row.
    fn render_full(self, cx: &App) -> impl IntoElement + use<> {
        let t = Tokens::global(cx);
        let hover = t.hover;
        let folded = self.folded;

        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .px(px(8.))
            .py(px(5.))
            .rounded(t.radius_sm)
            .text_size(px(13.))
            .line_height(px(15.))
            .text_color(t.fg.opacity(0.86))
            .whitespace_nowrap()
            .map(|row| match self.current {
                true => row.bg(t.accent.opacity(0.26)).text_color(t.fg),
                false => row.hover(move |s| s.bg(hover)),
            })
            .when(folded, |row| row.justify_center().p(px(8.)).min_h(px(32.)))
            .when_some(self.icon, |row, glyph| row.child(icon(glyph, 14., t.muted)))
            .when(!folded, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(self.label),
                )
                .when_some(self.shortcut, |row, keys| row.child(kbd(keys, cx)))
            })
            .when_some(self.on_click, |row, f| row.on_click(f))
    }
}

/// A key cap (`.cc-si kbd`): 10.5px, `0 4px`, a hairline on `--elev`.
pub fn kbd(keys: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);

    div()
        .flex_none()
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(t.border)
        .bg(t.elev)
        .text_size(px(10.5))
        .line_height(px(13.))
        .text_color(t.muted)
        .child(keys.into())
}

/// A placeholder bar `width` of its row wide, for rows still loading
/// (`.cc-skel`).
pub fn skeleton(width: f32, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);

    div()
        .h(px(10.))
        .mx(px(10.))
        .my(px(8.))
        .w(relative(width))
        .rounded(px(5.))
        .bg(t.elev)
}

/// A line of quiet text, for an empty or failed list (`.cc-si.none`).
pub fn note(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);

    div()
        .px(px(8.))
        .py(px(4.))
        .text_size(px(12.))
        .text_color(t.dim)
        .child(text.into())
}
