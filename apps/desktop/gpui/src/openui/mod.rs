//! OpenUI blocks in the assistant's replies, drawn natively: the source of
//! a fenced `openui` block, parsed and evaluated by `thingy-openui`, drawn
//! with Thingy's 25 components in the skin's tokens. A button's message or
//! a form's values go out through the block's `OnMessage`.

mod actions;
mod block;
mod draw;
mod gallery;

pub use block::{OnMessage, OpenUiBlock};
pub use gallery::OpenUiGallery;

#[cfg(test)]
#[path = "../tests/openui.rs"]
mod tests;
