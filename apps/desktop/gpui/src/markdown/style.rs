//! A reply's look, from the CSS the Tauri app draws it with: `.dbody` and
//! the `.dcoderen.agent.md` rules a reply in the chat window adds over it
//! (`dist/style.css`), in the simple layout.

use crate::theme::Tokens;
use gpui_kit::{
    App, ClipboardItem, ElementId, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement, StyleRefinement, Styled,
    base::{
        Easing,
        text::{TextViewMotion, TextViewStyle},
    },
    div, px, rems,
};
use std::time::Duration;

/// The reply's text size and line height in the chat window.
pub(super) const BODY: (Pixels, Pixels) = (px(14.), px(20.));
/// The space under a paragraph, list, code block or quote (`margin: 0 0 8px`).
pub(super) const GAP: f32 = 8.;
/// `.dbody code`.
const CODE_SIZE: f32 = 12.5;
/// `.dcoderen.agent.md pre`.
const PRE_LINE: f32 = 18.;

/// How streamed words fade in: each takes 280 ms to reach full color, the
/// words of one piece starting 10 ms apart, as gpui-component's own
/// `stream_fade` does.
pub(super) fn stream_fade() -> TextViewMotion {
    TextViewMotion::default()
        .with_stream_fade(Duration::from_millis(280))
        .with_stream_fade_stagger(Duration::from_millis(10))
        .with_stream_fade_easing(Easing::EaseOut)
}

pub(super) fn reply(tokens: &Tokens) -> TextViewStyle {
    let code_block = StyleRefinement::default()
        .px(px(10.))
        .py(px(8.))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
        .rounded(tokens.radius_sm)
        .font_family(tokens.mono.clone())
        .text_size(px(CODE_SIZE))
        .line_height(px(PRE_LINE));
    // As wide as its columns, not the reply (`display: block` in the CSS).
    let table = StyleRefinement::default()
        .text_size(px(13.))
        .rounded(px(0.))
        .w_auto()
        .bg(gpui_kit::transparent_black());
    let table_head = StyleRefinement::default()
        .bg(tokens.surface)
        .text_color(tokens.muted)
        .font_weight(FontWeight::MEDIUM);
    let table_cell = StyleRefinement::default()
        .px(px(10.))
        .py(px(4.))
        .border_color(tokens.border);
    let fg = tokens.fg;

    TextViewStyle::default()
        .with_foreground(tokens.fg)
        .with_muted_foreground(tokens.muted)
        .with_link(tokens.accent)
        .with_link_hover(tokens.accent)
        .with_selection(tokens.accent.opacity(0.3))
        // Behind a code block's copy button, which sits on the block.
        .with_code_background(tokens.surface)
        .with_border(tokens.border)
        .with_paragraph_gap(rems(GAP / 16.))
        .with_heading(move |level| heading(level, fg))
        .with_code_block(code_block)
        .with_inline_code(HighlightStyle {
            background_color: Some(tokens.elev),
            ..HighlightStyle::default()
        })
        .with_table(table)
        .with_table_head(table_head)
        .with_table_cell(table_cell)
        .with_dark(!tokens.light)
}

/// `h1, h2` 14.5px with 10px above and 4px below; the rest 14px with 8px
/// above and 2px below. The 8px under the block before is already there.
fn heading(level: u8, fg: gpui_kit::Hsla) -> StyleRefinement {
    let (size, above, below) = match level {
        1 | 2 => (14.5, 10., 4.),
        _ => (14., 8., 2.),
    };

    StyleRefinement::default()
        .text_size(px(size))
        .line_height(BODY.1)
        .pt(px(above - GAP))
        .pb(px(below))
        .text_color(fg)
}

/// `.dbody code`: mono 12.5px on `--elev`, a 1px border, 4px corners.
pub(super) fn inline_code(tokens: &Tokens) -> StyleRefinement {
    StyleRefinement::default()
        .font_family(tokens.mono.clone())
        .text_size(px(CODE_SIZE))
        .border_1()
        .border_color(tokens.border)
        .rounded(px(4.))
        .px(px(4.))
}

pub(super) fn list_marker(tokens: &Tokens) -> StyleRefinement {
    StyleRefinement::default().text_color(tokens.fg)
}

/// `.dbody blockquote`: a 2px rule on the left, 10px in, muted.
pub(super) fn blockquote(tokens: &Tokens) -> StyleRefinement {
    StyleRefinement::default()
        .border_l_2()
        .border_color(tokens.border)
        .pl(px(10.))
        .text_color(tokens.muted)
}

/// Inline code drawn as an element of its own, where the view's text is
/// not: a formula that did not typeset.
pub(super) fn code_span(text: &str, tokens: &Tokens) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .font_family(tokens.mono.clone())
        .text_size(px(CODE_SIZE))
        .line_height(BODY.1)
        .bg(tokens.elev)
        .border_1()
        .border_color(tokens.border)
        .rounded(px(4.))
        .px(px(4.))
        .child(SharedString::from(text.to_owned()))
}

/// A code block's copy button (`pre.dcode .dcopy`), shown while the
/// pointer is over the block.
pub(super) fn copy_button(code: SharedString, shown: bool, cx: &App) -> impl IntoElement + use<> {
    let tokens = Tokens::global(cx);
    let (fg, muted) = (tokens.fg, tokens.muted);

    div()
        .id("copy")
        // Its corner: 5px from the top and 6px from the right.
        .mt(px(-3.))
        .mr(px(-2.))
        .px(px(7.))
        .rounded(px(5.))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.elev)
        .font_family(tokens.body.clone())
        .text_size(px(11.))
        .line_height(px(18.))
        .text_color(muted)
        .cursor_pointer()
        .opacity(if shown { 1. } else { 0. })
        .hover(move |style| style.opacity(1.).text_color(fg))
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()))
        })
        .child("Copy")
}

/// A plain code block that is one address, linked (`pre > code > a`).
pub(super) fn linked_code(url: &str, at: usize, cx: &App) -> impl IntoElement + use<> {
    let tokens = Tokens::global(cx);
    let target = url.to_owned();

    div()
        .id(ElementId::named_usize("linked-code", at))
        .w_full()
        .px(px(10.))
        .py(px(8.))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
        .rounded(tokens.radius_sm)
        .font_family(tokens.mono.clone())
        .text_size(px(CODE_SIZE))
        .line_height(px(PRE_LINE))
        .text_color(tokens.accent)
        .underline()
        .cursor_pointer()
        .on_click(move |_, _, cx| cx.open_url(&target))
        .child(url.to_owned())
}
