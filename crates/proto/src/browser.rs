//! The browser the assistant uses on the server, shown live (`WatchBrowser`).

use crate::{Duplex, WatchBrowser};

/// The most text one `BrowserInput::Text` types.
pub const MAX_BROWSER_TEXT: usize = 10_000;

ffi_structs! {
    /// A picture of the page. `width` and `height` are the page's own
    /// pixels, which `BrowserInput` points are in; the picture may be smaller.
    #[derive(Eq)]
    pub struct BrowserFrame {
        pub seq: u64,
        #[serde(with = "serde_bytes")]
        pub jpeg: Vec<u8>,
        pub width: u32,
        pub height: u32,
    }
}

ffi_enum! {
    /// What `WatchBrowser` says. `Page` is the address it is on. `Control` is
    /// whether the user has the browser; the assistant waits while they do.
    /// `Closed` says no page is open; one that opens later follows on the same
    /// request. `Unavailable` alone says the server has no browser. `Stuck`
    /// is a page that was closed as it stopped responding, in place of `Closed`
    /// for an app that asked for it. `Dialog` is what the page asks in a box
    /// that blocks it until `AnswerDialog`, `None` once it is gone; it comes only
    /// while the user has the browser, to an app that asked for it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum BrowserEvent {
        0 Frame { frame: BrowserFrame }
        1 Page { url: String }
        2 Control { user: bool }
        3 Closed {}
        4 Unavailable {}
        5 Stuck {}
        6 Dialog { message: Option<String> }
    }
}

ffi_enum! {
    /// What the user does with a chat's page as a whole, whoever has it.
    /// `Reopen` opens the address a page had that is closed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum BrowserPageAct {
        0 Reload {}
        1 Reopen {}
        2 Close {}
    }
}

ffi_enum! {
    /// Where the page's focus is: in no field, in one for text, or in one for
    /// a password, which a keyboard must not learn from.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum BrowserField {
        0 None {}
        1 Text {}
        2 Password {}
    }
}

ffi_enum! {
    /// What the user does in the browser. Only `Drawn`, `Size` and `TakeOver`
    /// count before they have it. `Drawn` says a frame is on screen, and the
    /// next comes only then. `modifiers` adds up Alt 1, Control 2, Meta 4 and
    /// Shift 8. `HandBack` gives the browser back to the assistant, and so
    /// does ending the request. `AnswerDialog` presses OK in the page's box, or
    /// Cancel.
    #[derive(Debug, Clone, PartialEq)]
    pub enum BrowserInput {
        0 Drawn { seq: u64 }
        1 Size { width: u32, height: u32 }
        2 TakeOver {}
        3 HandBack {}
        4 PointerMove { x: f64, y: f64 }
        5 PointerDown { x: f64, y: f64, right: bool, clicks: u32 }
        6 PointerUp { x: f64, y: f64, right: bool, clicks: u32 }
        7 Wheel { x: f64, y: f64, dx: f64, dy: f64 }
        8 KeyDown { key: String, code: String, modifiers: u32 }
        9 KeyUp { key: String, code: String, modifiers: u32 }
        10 Text { text: String }
        11 AnswerDialog { accept: bool }
    }
}

impl Duplex for WatchBrowser {
    type Up = BrowserInput;
}
