//! The bar: one borderless window that shows and hides in place, and the
//! commands its page and the orb's call. Only the user opens it.

pub(crate) mod app;
pub(crate) mod appearance;
pub(crate) mod live;
pub(crate) mod pasted_image;
pub(crate) mod window;
pub(crate) mod zoom;

pub(crate) use window::toggle;
pub(crate) use window::{
    LABEL, dismiss, hide, is_focused, is_open, put_away, show, show_for_avatar,
};
