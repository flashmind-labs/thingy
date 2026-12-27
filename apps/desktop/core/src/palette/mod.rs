//! The command center's Cmd+K search. The app keeps an index of the chats,
//! memories and routines (`index`), built from lists read in the background and saved
//! for the next launch (`lists`); the window ranks it in memory on each
//! keystroke, with no call to this side.

pub mod index;
pub mod lists;

pub use index::{Entry, find_text};
pub use lists::{PaletteCache, follow};
