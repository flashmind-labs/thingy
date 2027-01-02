//! Opt-in memory backend on a self-hosted [Hindsight](https://github.com/hindsightai/hindsight)
//! server that the operator runs beside thingy-server.

mod client;
mod provider;

pub use provider::{HindsightMemoryProvider, bank_id_for};
