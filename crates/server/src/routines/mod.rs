//! What wakes the agent without a message: scheduled jobs (`cron`), places, account events and the
//! evening digest. `wake` runs the agent in a new chat for any of them.

pub(crate) mod callback;
pub mod cron;
pub mod digest;
pub mod events;
pub(crate) mod history;
pub mod listeners;
pub mod places;
pub(crate) mod source_check;
pub(crate) mod waits;
pub mod wake;
