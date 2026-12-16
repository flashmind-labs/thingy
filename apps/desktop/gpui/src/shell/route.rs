//! Where the window is: the pages it opens in its pane, as `PaneTarget` in
//! `bar/pane.ts` names them, and the history Back and Forward step through
//! (`center/window-router.ts`).

use thingy_desktop_core::state::LinkState;

/// A page the window opens by name (`PanePage`). Settings is not one: it
/// opens over whatever shows, which stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Chats,
    Memories,
    Routines,
    Skills,
    Apps,
    /// The page that signs this app in.
    Link,
    /// The page that invites a phone, which the tray opens.
    #[expect(dead_code, reason = "the tray's handoff (U14) opens it")]
    Invite,
    /// The phone removed this computer.
    Revoked,
}

impl Page {
    /// Whether only an account opens it (`ASSISTANT_PAGES`).
    fn needs_account(self) -> bool {
        match self {
            Self::Chats | Self::Memories | Self::Routines | Self::Skills | Self::Apps => true,
            Self::Link | Self::Invite | Self::Revoked => false,
        }
    }
}

/// What the pane shows (`PaneTarget`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Page(Page),
    /// A chat by its session id; none is a new chat.
    Chat(Option<String>),
    /// A group chat; groups are off (`GROUPS_ENABLED`).
    #[expect(dead_code, reason = "group chats (U16) open it")]
    Group(String),
}

impl Route {
    pub const NEW_CHAT: Self = Self::Chat(None);

    /// The window's home: a new chat once signed in, else the page that
    /// signs in (`assistantHome`).
    pub fn home(link: LinkState) -> Self {
        match link {
            LinkState::Linked => Self::NEW_CHAT,
            LinkState::Revoked => Self::Page(Page::Revoked),
            LinkState::Unlinked => Self::Page(Page::Link),
        }
    }

    /// Whether it opens something only an account has (`pageHidden`): the
    /// window shows its home instead.
    pub fn hidden(&self, subscribed: bool) -> bool {
        match self {
            _ if subscribed => false,
            Self::Page(page) => page.needs_account(),
            Self::Chat(_) | Self::Group(_) => true,
        }
    }

    /// The page's title and the line beside it, for a page that is not a
    /// chat or group, which take their own names (`PANE_TITLES`).
    pub fn title(&self) -> (&'static str, &'static str) {
        match self {
            Self::Page(Page::Chats) => (
                "Chats",
                "Every chat, from the bar, this window and your phone",
            ),
            Self::Page(Page::Memories) => ("Memories", "What Thingy knows about you"),
            Self::Page(Page::Routines) => ("Routines", "What Thingy does on its own"),
            Self::Page(Page::Skills) => ("Skills", "What Thingy knows how to do"),
            Self::Page(Page::Apps) => ("Apps", "What Thingy can use for you"),
            Self::Page(Page::Link | Page::Invite | Page::Revoked) => ("Thingy", ""),
            Self::Chat(_) => ("New chat", ""),
            Self::Group(_) => ("Group", ""),
        }
    }
}

/// The most pages Back remembers.
const MAX_PAGES: usize = 100;

/// The pages visited, and which one shows. Back and Forward move through
/// them; a visit drops the pages ahead.
#[derive(Debug, Default)]
pub struct History {
    pages: Vec<Route>,
    at: usize,
}

impl History {
    /// The page showing, none before the first.
    pub fn current(&self) -> Option<&Route> {
        self.pages.get(self.at)
    }

    /// Shows `route` as a new visit. The page showing again is no visit.
    pub fn visit(&mut self, route: Route) {
        if self.current() == Some(&route) {
            return;
        }

        if self.pages.is_empty() {
            self.pages.push(route);
            return;
        }

        self.pages.truncate(self.at + 1);
        self.pages.push(route);
        self.at += 1;

        if self.pages.len() > MAX_PAGES + 1 {
            self.pages.remove(0);
            self.at -= 1;
        }
    }

    /// Steps one page back or forward, and returns it; none at either end.
    pub fn step(&mut self, forward: bool) -> Option<&Route> {
        let next = match forward {
            true if self.at + 1 < self.pages.len() => self.at + 1,
            false if self.at > 0 => self.at - 1,
            _ => return None,
        };
        self.at = next;

        self.current()
    }
}
