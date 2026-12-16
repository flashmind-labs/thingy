//! The window's shared place: the page showing and its history, what opens
//! over it, and whether this app is signed in, which decides the pages it
//! may show (`center/views.ts`).

use super::{
    pane::Overlay,
    route::{History, Page, Route},
};
use crate::link::Status;
use gpui_kit::Context;
use thingy_desktop_core::state::LinkState;

pub struct Router {
    history: History,
    status: Status,
    overlay: Option<Overlay>,
}

impl Router {
    pub fn new(status: Status) -> Self {
        Self {
            history: History::default(),
            status,
            overlay: None,
        }
    }

    /// The page showing; none before the first.
    pub fn current(&self) -> Option<&Route> {
        self.history.current()
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// Signed in to an account: chats, memories and the rest of the
    /// assistant.
    pub fn subscribed(&self) -> bool {
        self.status.link == LinkState::Linked
    }

    pub fn overlay(&self) -> Option<Overlay> {
        self.overlay
    }

    /// Shows `route`. A page only an account has lands on the home.
    pub fn go(&mut self, route: Route, cx: &mut Context<Self>) {
        let route = match route.hidden(self.subscribed()) {
            true => Route::home(self.status.link),
            false => route,
        };

        self.history.visit(route);
        cx.notify();
    }

    /// The window's home: a new chat once signed in, else the page that
    /// signs in.
    pub fn go_home(&mut self, cx: &mut Context<Self>) {
        self.go(Route::home(self.status.link), cx);
    }

    /// One page back (⌘[) or forward (⌘]); false when there is none.
    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        let moved = self.history.step(forward).is_some();

        if moved {
            cx.notify();
        }

        moved
    }

    /// Opens `overlay` over the page, showing the home first when nothing
    /// shows yet.
    pub fn open(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        if self.current().is_none() {
            self.go_home(cx);
        }

        self.overlay = Some(overlay);
        cx.notify();
    }

    /// Opens `overlay`, or closes it when it is open.
    pub fn toggle(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        match self.overlay == Some(overlay) {
            true => self.close(cx),
            false => self.open(overlay, cx),
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.overlay.take().is_some() {
            cx.notify();
        }
    }

    /// Signing in or out changes what the window may show: signed in from
    /// the page that signs in, the chat is the home now; signed out on a
    /// page that needs the account, the page that signs in.
    pub fn set_status(&mut self, status: Status, cx: &mut Context<Self>) {
        if status == self.status {
            return;
        }

        let was = self.subscribed();
        self.status = status;
        cx.notify();

        if self.subscribed() == was {
            return;
        }

        let home = match self.current() {
            None => false,
            Some(route) if self.subscribed() => matches!(route, Route::Page(Page::Link)),
            Some(route) => route.hidden(false),
        };

        if home {
            self.go_home(cx);
        }
    }
}
