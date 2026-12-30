//! Problem reports: `POST /v1/reports` checks a signed report zip and keeps
//! it in R2 or a local folder.

mod check;
mod limit;
mod route;
mod store;

pub(crate) use route::client_ip;
pub use route::{Reports, routes};
pub use store::{R2, ReportStore};
