//! Live mode's planner: the model writes one command a line and each runs
//! on the user's Mac as soon as it is whole, while the model keeps writing.

pub(crate) mod decide;
pub(crate) mod fast;
mod guard;
mod instant;
pub(crate) mod lines;
mod route;
mod run;
pub(crate) mod screen;
mod table;

pub(crate) use guard::closes_tab;
pub(crate) use run::{Ask, Brain, Driver, End, Hands, Show, Shown, Started, Step, element, plan};
