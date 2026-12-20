//! Thingy's proxy for commands that use secrets: one HTTP proxy on the
//! server's loopback for every command.
//!
//! A command on the user's Mac reaches it through a tunnel the desktop app
//! opens on its link for each connection (`crate::app::desktop::MacTunnel`):
//! the Mac gets the placeholders and the CA, never a value.
//!
//! A command run with secrets gets each as a [`Placeholder`] in its
//! environment, `HTTPS_PROXY` pointing here and a CA bundle that trusts the
//! proxy's own CA. For `CONNECT` to a host a live secret is allowed for, the
//! proxy answers TLS itself with a certificate its CA issues, reads the
//! request, swaps each placeholder (in headers, a `Basic` authorization, the
//! path and query, and the body) for the value, and sends it on over TLS
//! with the usual certificate checks. Values in the response go back to
//! their placeholders. A request that carries a placeholder to a host its
//! secret is not allowed for, or over plain HTTP, is refused.
//!
//! While any placeholder is live the proxy reads every tunnel, so it sees a
//! placeholder going anywhere; with none live it tunnels unread. A tunnel
//! it reads must carry HTTP/1.1: websockets and other protocols over
//! `CONNECT` fail while a command uses secrets. A placeholder lives as long as its [`Lease`], the command's run: anything
//! the command leaves running gets refused values afterwards. Bodies are
//! read whole up to [`MAX_BODY`]; a larger one passes as it is, unswapped.

mod ca;
mod serve;
mod state;
mod swap;

use state::{Entry, Inner, MAX_BODY, provider};
pub use state::{Grant, Lease, Proxy, ProxyConfig, SYSTEM_BUNDLE};

#[cfg(test)]
#[path = "../../tests/vault_proxy.rs"]
pub(crate) mod tests;
