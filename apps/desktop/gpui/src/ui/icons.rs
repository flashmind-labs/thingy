//! The app's icons, drawn from embedded SVGs in the color each caller names.

use super::scale::px;
use crate::assets::ICONS;
use gpui_kit::{Hsla, SharedString, Styled, Svg, svg};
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
    /// The notices' bell (`BELL` in `notices-view.tsx`).
    Bell,
    /// Copies a link (`.dprod-copy`).
    Copy,
    /// The spinner's track (`.dspin`'s border), on the same grid.
    Ring,
    /// The spinner's turning quarter (`.dspin`'s `border-top`).
    Arc,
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
            Self::Bell => {
                r##"<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4"/></svg>"##
            }
            Self::Copy => {
                r##"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" xmlns="http://www.w3.org/2000/svg"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 00-1-1H5a1 1 0 00-1 1v10a1 1 0 001 1h3"/></svg>"##
            }
            Self::Ring => {
                r##"<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="4" xmlns="http://www.w3.org/2000/svg"><circle cx="12" cy="12" r="10"/></svg>"##
            }
            Self::Arc => {
                r##"<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="4" xmlns="http://www.w3.org/2000/svg"><path d="M4.93 4.93A10 10 0 0 1 19.07 4.93"/></svg>"##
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
