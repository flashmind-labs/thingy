//! Live mode's planner: the model writes one command a line and each runs
//! on the user's Mac as soon as it is whole, while the model keeps writing.

pub(crate) mod lines;
mod run;

pub(crate) use run::{Ask, Brain, Driver, End, Hands, Show, Shown, Started, Step, plan};
