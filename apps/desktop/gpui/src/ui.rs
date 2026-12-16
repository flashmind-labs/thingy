//! The base pieces every view draws with, in the skin's tokens: icons,
//! Thingy's face, section labels, sidebar rows, chips, key caps and the
//! placeholder bars a list shows while it loads. Each follows the CSS it
//! replaces, named beside it.

use crate::{
    assets::ICONS,
    theme::{LabelCase, Tokens},
};
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, Hsla, Image, ImageFormat, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, Svg, Window, div, img, prelude::*, px, relative, svg,
};
use std::sync::{Arc, LazyLock};
use strum::{EnumIter, IntoStaticStr};

/// The app's icons, from `src/ui/icons.tsx` (`IC` and `ICONS`), on its
/// 24 unit grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Icon {
    Chat,
    Find,
    Plus,
    Pin,
    Mem,
    Loop,
    Doc,
    Gear,
    Sidebar,
}

impl Icon {
    pub fn svg(self) -> &'static str {
        match self {
            Self::Chat => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M4 5h16v11H9l-5 4z"/></svg>"##
            }
            Self::Find => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" xmlns="http://www.w3.org/2000/svg"><circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/></svg>"##
            }
            Self::Plus => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" xmlns="http://www.w3.org/2000/svg"><path d="M12 5v14M5 12h14"/></svg>"##
            }
            Self::Pin => {
                r##"<svg width="12" height="12" viewBox="0 0 24 24" fill="#000" xmlns="http://www.w3.org/2000/svg"><path d="M15 3l6 6-3 1-4 4 1 5-2 2-4-4-5 5-1-1 5-5-4-4 2-2 5 1 4-4z"/></svg>"##
            }
            Self::Mem => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M6 3h12v18l-6-4-6 4z"/></svg>"##
            }
            Self::Loop => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" xmlns="http://www.w3.org/2000/svg"><path d="M17 2l4 4-4 4"/><path d="M3 11V9a3 3 0 013-3h15M7 22l-4-4 4-4"/><path d="M21 13v2a3 3 0 01-3 3H3"/></svg>"##
            }
            Self::Doc => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M6 2.5h8l4.5 4.5v14.5H6z"/><path d="M14 2.5V7h4.5"/></svg>"##
            }
            Self::Gear => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" xmlns="http://www.w3.org/2000/svg"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 00.3 1.8l.1.1a2 2 0 11-2.8 2.8l-.1-.1a1.7 1.7 0 00-1.8-.3 1.7 1.7 0 00-1 1.5V21a2 2 0 11-4 0v-.1a1.7 1.7 0 00-1.1-1.5 1.7 1.7 0 00-1.8.3l-.1.1a2 2 0 11-2.8-2.8l.1-.1a1.7 1.7 0 00.3-1.8 1.7 1.7 0 00-1.5-1H3a2 2 0 110-4h.1a1.7 1.7 0 001.5-1.1 1.7 1.7 0 00-.3-1.8l-.1-.1a2 2 0 112.8-2.8l.1.1a1.7 1.7 0 001.8.3H9a1.7 1.7 0 001-1.5V3a2 2 0 114 0v.1a1.7 1.7 0 001 1.5 1.7 1.7 0 001.8-.3l.1-.1a2 2 0 112.8 2.8l-.1.1a1.7 1.7 0 00-.3 1.8V9a1.7 1.7 0 001.5 1H21a2 2 0 110 4h-.1a1.7 1.7 0 00-1.5 1z"/></svg>"##
            }
            Self::Sidebar => {
                r##"<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.5" xmlns="http://www.w3.org/2000/svg"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/></svg>"##
            }
        }
    }

    pub fn path(self) -> SharedString {
        format!("{ICONS}{}.svg", Into::<&str>::into(self)).into()
    }
}

/// An icon `size` pixels square in `color`. GPUI paints an SVG in its own
/// text color only, never one inherited from its parent.
pub fn icon(icon: Icon, size: f32, color: Hsla) -> Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// Thingy's face at rest, the coral pager of `src/ui/avatar.tsx`.
const FACE: &str = r##"<svg width="64" height="64" viewBox="0 0 64 64" xmlns="http://www.w3.org/2000/svg">
<rect x="31" y="6" width="3" height="10" rx="1.5" fill="#cf6152" transform="rotate(14 32 16)"/>
<circle cx="35" cy="6" r="4" fill="#ee7d6d"/>
<rect x="25" y="13" width="14" height="6" rx="3" fill="#cf6152"/>
<rect x="4" y="29" width="7" height="15" rx="3" fill="#cf6152"/>
<rect x="53" y="29" width="7" height="15" rx="3" fill="#cf6152"/>
<rect x="8" y="16" width="48" height="42" rx="14" fill="#ee7d6d"/>
<rect x="8" y="16" width="48" height="10" rx="5" fill="#f6a092" opacity=".35"/>
<rect x="15" y="22" width="34" height="28" rx="7" fill="#4fbf8f"/>
<rect x="17" y="24" width="30" height="5" rx="2.5" fill="#fff" opacity=".12"/>
<g fill="#173a2d"><rect x="22" y="29" width="4" height="6"/><rect x="38" y="29" width="4" height="6"/>
<rect x="26" y="39" width="2" height="2"/><rect x="28" y="41" width="8" height="2"/><rect x="36" y="39" width="2" height="2"/></g>
</svg>"##;

static FACE_IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        FACE.as_bytes().to_vec(),
    ))
});

/// Thingy's face, `size` pixels square (`.davatar`).
pub fn face(size: f32) -> impl IntoElement {
    img(FACE_IMAGE.clone()).size(px(size)).flex_none()
}

/// A section's title in the skin's label style (`.cc-grp h3`, `.dsec`):
/// `--label-size`, weight 600, `--label-case`, in `--dim`.
pub fn section_label(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = Tokens::global(cx);
    let text: SharedString = text.into();
    let text = match t.label_case {
        LabelCase::Upper => text.to_uppercase().into(),
        LabelCase::AsWritten => text,
    };

    div()
        .text_size(t.label_size)
        .line_height(px(16.))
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

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for SideRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx);
        let (fg, hover) = (t.fg, t.hover);
        // `.cc-si svg` stays `--muted`; the chip's follows its text.
        let glyph_color = match self.look {
            RowLook::Chip => t.fg,
            RowLook::Plain | RowLook::Field => t.muted,
        };
        let shortcut = self
            .shortcut
            .filter(|_| t.detail == crate::theme::Detail::Full);
        let row = div()
            .id(self.id)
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

        row.active(|s| s.opacity(0.9))
            .when_some(self.icon, |row, glyph| {
                row.child(icon(glyph, 16., glyph_color))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(self.label),
            )
            .when_some(shortcut, |row, keys| row.child(kbd(keys, cx)))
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
