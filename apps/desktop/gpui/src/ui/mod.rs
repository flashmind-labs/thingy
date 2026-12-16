//! The base pieces every view draws with, in the skin's tokens. Each follows
//! the CSS it replaces, named beside it.

mod controls;
mod field;
mod icons;
mod overlay;
mod robot;
mod rows;
mod scale;

pub use controls::{Button, Switch, keycap, spinner};
pub use field::{FieldNote, TextField};
pub use icons::{Icon, icon};
pub use overlay::{Menu, MenuLine, Over, Sheet, context_menu, sheet_text, tip, tooltip};
pub use robot::{Mood, Robot, face};
pub use rows::{RowLook, SideRow, kbd, note, section_label, skeleton};
pub use scale::{
    SPACE, Text, card_shadow, cubic_bezier, halo, menu_shadow, pop_shadow, px, set_zoom, zoom,
};

#[cfg(test)]
#[path = "../tests/ui.rs"]
mod tests;
