//! The server's one secrets proxy (see `crate::vault::proxy`).

use super::App;
use crate::{
    tools::server_shell,
    vault::{
        Proxy,
        proxy::{ProxyConfig, SYSTEM_BUNDLE},
    },
};
use std::path::PathBuf;
use tokio::sync::OnceCell;

/// Where the proxy writes its CA and the bundle commands trust, on the data
/// volume. Servers agents wrote read it too, and never the workspace.
const PROXY_DIR: &str = "/data/proxy";

/// The secrets proxy, started the first time it is needed.
#[derive(Default)]
pub(crate) struct VaultProxy(OnceCell<Option<Proxy>>);

#[cfg(test)]
impl From<Proxy> for VaultProxy {
    fn from(proxy: Proxy) -> Self {
        Self(OnceCell::new_with(Some(Some(proxy))))
    }
}

impl VaultProxy {
    /// The proxy; `None` where it could not start. Its files go on the data
    /// volume where the server runs commands; elsewhere only Macs use it,
    /// through their tunnels, and the files go in a temporary folder.
    pub(crate) async fn get(&self) -> Option<&Proxy> {
        self.0
            .get_or_init(|| async {
                let dir = match server_shell::available() {
                    true => PathBuf::from(PROXY_DIR),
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
}

impl App {
    /// The secrets proxy; `None` where it could not start.
    pub(crate) async fn vault_proxy(&self) -> Option<&Proxy> {
        self.vault.get().await
    }

    /// Uses `proxy` as the secrets proxy, for tests.
    #[cfg(test)]
    pub(crate) fn set_vault_proxy(&self, proxy: Proxy) {
        if self.vault.0.set(Some(proxy)).is_err() {
            log::warn!("secrets proxy: already set");
        }
    }
}
