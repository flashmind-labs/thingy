//! The connect screen over the whole window: shown while the app has no
//! assistant, from Settings' Change, and after a `thingy://assistant` link
//! that failed. The window holds a `ConnectScreen` while it shows and drops
//! it on `ConnectEvent`.

mod calls;
mod screen;

pub use screen::{ConnectEvent, ConnectScreen};
