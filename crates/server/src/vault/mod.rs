//! Secrets the user saves for commands: the assistant uses them by name and
//! never reads their values. A command that asks for a secret gets a
//! placeholder in its environment and Thingy's proxy as its HTTPS proxy; the
//! proxy swaps the placeholder for the value on the way to a host the secret
//! is allowed for, and back on the way out (see [`proxy`]).

mod names;
pub mod proxy;

pub use names::{HostPattern, NameError, Placeholder, SecretName};
pub use proxy::{Lease, Proxy};
