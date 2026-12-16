//! What the pane shows for each route, and the sheets that open over it.
//! Each page is its own view; the packages that port a page replace its
//! placeholder in `open` and draw its sheet in `Overlay`'s arm.

use super::route::{Page, Route};
use crate::{theme::Tokens, ui::px};
use gpui_kit::{
    AnyView, App, AppContext, Context, InteractiveElement, IntoElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};

/// The view the pane shows for `route`.
pub fn open(route: &Route, _: &mut Window, cx: &mut App) -> AnyView {
    let name = match route {
        Route::Chat(_) => "chat",
        Route::Group(_) => "group",
        Route::Page(Page::Chats) => "chats",
        Route::Page(Page::Memories) => "memories",
        Route::Page(Page::Routines) => "routines",
        Route::Page(Page::Skills) => "skills",
        Route::Page(Page::Apps) => "apps",
        Route::Page(Page::Link) => "link",
        Route::Page(Page::Invite) => "invite",
        Route::Page(Page::Revoked) => "revoked",
    };

    cx.new(|_| Placeholder { name: name.into() }).into()
}

/// What opens over the page, which stays as it is under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    /// ⌘K
    Palette,
    /// ⌘,
    Settings,
    /// ⌘/
    Shortcuts,
    /// ⌘B
    Notices,
    /// Help > Report a Problem…
    Report,
}

impl Overlay {
    pub fn title(self) -> &'static str {
        match self {
            Self::Palette => "Search",
            Self::Settings => "Settings",
            Self::Shortcuts => "Keyboard shortcuts",
            Self::Notices => "Notices",
            Self::Report => "Report a problem",
        }
    }
}

/// A page that is not drawn here yet: empty, as the pane is while a page
/// loads. Its name is for the accessibility tree and the driver.
pub struct Placeholder {
    name: SharedString,
}

impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx);

        div()
            .id(self.name.clone())
            .aria_label(self.name.clone())
            .flex_1()
            .size_full()
            .min_h(px(0.))
            .bg(t.ink)
    }
}
