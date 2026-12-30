//! Notices the server pushes: routing each one, macOS notifications, the
//! questions background work asks, and the assistant's alerts.
//! Entry point: `serve`.

pub(crate) mod alerts;
pub(crate) mod notify;
pub(crate) mod replies;
mod route;
pub(crate) mod work;

pub(crate) use route::serve;
