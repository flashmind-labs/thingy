//! The local server's files in the app's data folder: its key, the port and
//! password picked for it once, the Postgres data, and the config written
//! for each start.

use super::LocalKeys;
use anyhow::{Context, Result};
use iroh::{EndpointId, SecretKey};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// The folder under the app's data folder.
const FOLDER: &str = "local-server";
/// The model the server starts on. The owner picks others in Settings > Models.
const MODEL: &str = "openrouter:deepseek/deepseek-v4.1-flash-1214";
/// How long a stopping server lets turns finish: quitting the app waits for it.
const DRAIN_SECS: u64 = 5;
/// What the server calls itself.
const NAME: &str = "This Mac";
/// The Postgres role and database the server uses.
pub(super) const DB_USER: &str = "thingy";
const DB_NAME: &str = "postgres";

/// Where everything of the local server is kept.
#[derive(Debug, Clone)]
pub struct LocalFiles {
    dir: PathBuf,
}

/// What is picked once and kept: the UDP port iroh binds, so the app's
/// address for the server stays the same, and the database's password.
#[derive(Serialize, Deserialize)]
struct Picked {
    iroh_port: u16,
    db_password: String,
}

impl LocalFiles {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join(FOLDER),
        }
    }

    pub fn postgres_data(&self) -> PathBuf {
        self.dir.join("postgres")
    }

    pub fn postgres_log(&self) -> PathBuf {
        self.dir.join("postgres.log")
    }

    pub fn server_dir(&self) -> PathBuf {
        self.dir.join("server")
    }

    pub fn config(&self) -> PathBuf {
        self.server_dir().join("config.toml")
    }

    pub fn server_pid(&self) -> PathBuf {
        self.server_dir().join("server.pid")
    }

    pub fn server_logs(&self) -> PathBuf {
        self.server_dir().join("logs")
    }

    fn key_file(&self) -> PathBuf {
        self.server_dir().join("iroh-key")
    }

    fn picked_file(&self) -> PathBuf {
        self.dir.join("picked.json")
    }

    /// The server's endpoint id, making its key on first use in the file
    /// and format the server reads.
    pub fn server_id(&self) -> Result<EndpointId> {
        let path = self.key_file();

        match fs::read_to_string(&path) {
            Ok(text) => Ok(text.trim().parse::<SecretKey>()?.public()),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let key = SecretKey::generate();
                let hex: String = key.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
                write_private(&path, hex.as_bytes())?;
                Ok(key.public())
            }
            Err(e) => Err(anyhow::Error::from(e).context(format!("reading {}", path.display()))),
        }
    }

    /// The address the app dials: the server's endpoint id and where it
    /// answers on this Mac.
    pub fn address(&self) -> Result<String> {
        Ok(address(self.server_id()?, self.picked()?.iroh_port))
    }

    /// The saved port while it is free, else a new one, saved. Returns the
    /// port and the database's password.
    pub(super) fn port_and_password(&self) -> Result<(u16, SecretString)> {
        let mut picked = self.picked()?;

        if UdpSocket::bind((Ipv4Addr::UNSPECIFIED, picked.iroh_port)).is_err() {
            picked.iroh_port = free_udp_port()?;
            write_private(&self.picked_file(), &serde_json::to_vec(&picked)?)?;
        }

        Ok((picked.iroh_port, SecretString::from(picked.db_password)))
    }

    fn picked(&self) -> Result<Picked> {
        let path = self.picked_file();

        if let Ok(bytes) = fs::read(&path)
            && let Ok(picked) = serde_json::from_slice::<Picked>(&bytes)
        {
            return Ok(picked);
        }

        let picked = Picked {
            iroh_port: free_udp_port()?,
            db_password: format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
        };
        write_private(&path, &serde_json::to_vec(&picked)?)?;
        Ok(picked)
    }

    /// Writes the server's config for one start, readable by this user only.
    /// It holds the model key and the database's password, so it is removed
    /// once the server has read it (`remove_config`).
    pub(super) fn write_config(&self, settings: &ConfigSettings<'_>) -> Result<PathBuf> {
        let path = self.config();
        let text = config_text(&self.key_file(), &self.server_logs(), settings)?;
        let _ = fs::remove_file(&path);
        write_private(&path, text.as_bytes())?;
        Ok(path)
    }

    pub(super) fn remove_config(&self) {
        match fs::remove_file(self.config()) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => log::warn!("removing the local server's config: {e}"),
        }
    }
}

/// `iroh:<endpoint id>@127.0.0.1:<port>`.
pub(super) fn address(id: EndpointId, port: u16) -> String {
    format!("iroh:{id}@127.0.0.1:{port}")
}

/// What a start's config holds besides the paths.
pub(super) struct ConfigSettings<'a> {
    pub iroh_port: u16,
    pub db_port: u16,
    pub db_password: &'a SecretString,
    pub keys: &'a LocalKeys,
    /// This app's key: the server's only owner.
    pub owner: EndpointId,
}

#[derive(Serialize)]
struct ServerConfig<'a> {
    secret_key: &'a Path,
    iroh: bool,
    port: u16,
    http_listen: SocketAddr,
    database_url: String,
    model: &'a str,
    provider_key: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    composio_key: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    firecrawl_key: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elevenlabs_key: Option<&'a str>,
    log_dir: &'a Path,
    drain_secs: u64,
    instance: Instance<'a>,
}

#[derive(Serialize)]
struct Instance<'a> {
    owner: String,
    name: &'a str,
}

/// The config as `thingy-server` reads it. Its HTTP listens on a free port
/// on this Mac only: the app reaches it over iroh.
pub(super) fn config_text(
    key_file: &Path,
    log_dir: &Path,
    settings: &ConfigSettings<'_>,
) -> Result<String> {
    let config = ServerConfig {
        secret_key: key_file,
        iroh: true,
        port: settings.iroh_port,
        http_listen: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        database_url: format!(
            "postgres://{DB_USER}:{}@127.0.0.1:{}/{DB_NAME}",
            settings.db_password.expose_secret(),
            settings.db_port
        ),
        model: MODEL,
        provider_key: settings.keys.provider.expose_secret(),
        composio_key: exposed(settings.keys.composio.as_ref()),
        firecrawl_key: exposed(settings.keys.firecrawl.as_ref()),
        elevenlabs_key: exposed(settings.keys.elevenlabs.as_ref()),
        log_dir,
        drain_secs: DRAIN_SECS,
        instance: Instance {
            owner: settings.owner.to_string(),
            name: NAME,
        },
    };
    toml::to_string(&config).context("writing the local server's config")
}

/// An optional key as the config holds it, left out when it is blank.
fn exposed(key: Option<&SecretString>) -> Option<&str> {
    key.map(|key| key.expose_secret().trim())
        .filter(|key| !key.is_empty())
}

/// A UDP port free on every address now.
fn free_udp_port() -> Result<u16> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).context("finding a free port")?;
    Ok(socket.local_addr()?.port())
}

/// Writes `bytes` to a new file only this user may read.
pub(super) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }

    let mut partial = path.as_os_str().to_owned();
    partial.push(".part");
    let _ = fs::remove_file(&partial);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(&partial)
        .and_then(|mut file| file.write_all(bytes))
        .with_context(|| format!("writing {}", path.display()))?;
    fs::rename(&partial, path).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}
