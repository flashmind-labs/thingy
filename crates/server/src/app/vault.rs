//! The server's one secrets proxy (see `crate::vault::proxy`).

use super::App;
use crate::{
    tools::server_shell,
    vault::{
        Proxy,
        proxy::{ProxyConfig, SYSTEM_BUNDLE},
    },
};
use std::path::Path;

/// Where the proxy writes its CA and the bundle commands trust, in the workspace.
const PROXY_DIR: &str = ".thingy/proxy";

impl App {
    /// The secrets proxy, started the first time it is needed; `None` where
    /// it could not start. Its files go in the workspace where the server
    /// runs commands; elsewhere only Macs use it, through their tunnels, and
    /// the files go in a temporary folder.
    pub(crate) async fn vault_proxy(&self) -> Option<&Proxy> {
        self.vault
            .get_or_init(|| async {
                let dir = match server_shell::available() {
                    true => Path::new(server_shell::WORKSPACE).join(PROXY_DIR),
                    false => std::env::temp_dir().join("thingy-proxy"),
                };
                let config = ProxyConfig {
                    dir,
                    system_bundle: Some(SYSTEM_BUNDLE.into()),
                    extra_roots: Vec::new(),
                    pins: Vec::new(),
                };

                match Proxy::start(config).await {
                    Ok(proxy) => Some(proxy),
                    Err(error) => {
                        log::warn!("secrets proxy: unable to start: {error:#}");
                        None
                    }
                }
            })
            .await
            .as_ref()
    }

    /// Uses `proxy` as the secrets proxy, for tests.
    #[cfg(test)]
    pub(crate) fn set_vault_proxy(&self, proxy: Proxy) {
        if self.vault.set(Some(proxy)).is_err() {
            log::warn!("secrets proxy: already set");
        }
    }
}
