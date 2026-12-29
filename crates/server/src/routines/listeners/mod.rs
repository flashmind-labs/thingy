//! Connections the server keeps open to outside event streams, one for each of the user's
//! listeners that is on. They need no model and no MCP session: a routine starts only once an
//! event passes the listener's rules.
//!
//! An [`adapter`] opens a source and hands over its messages: [`http`], [`websocket`] and
//! [`mqtt`] speak a protocol, and [`tractive`] is a service on top of one. [`session`] keeps one
//! listener's connection open and passes what [`rules`] pick to the events pipeline, which stores
//! it once and starts the listener's routine. [`hub`] runs the sessions the saved settings ask for,
//! and [`preview`] shows what a source says before there is a listener for it.
//!
//! Secrets go only to hosts they are allowed for, over TLS, at public addresses ([`network`]).
//! The secrets proxy is not used, since it reads a response whole before it passes it on. Logs
//! name a listener by id, and never hold a message, an address or a secret.

mod adapter;
pub(crate) mod check;
mod http;
mod hub;
mod mqtt;
mod network;
pub(crate) mod preview;
mod rules;
mod session;
mod source;
pub(crate) mod tools;
mod tractive;
mod websocket;

pub use hub::{Hub, Settings, start};
pub(crate) use rules::starts_for;
pub use rules::{Condition, Field, OnChange, Op, Rules, Seen};
pub use session::Status;
pub use source::{
    Auth, Format, HttpSource, Method, MqttSource, Signal, Source, Template, TractiveSource,
    WebSocketSource,
};
