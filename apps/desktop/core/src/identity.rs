//! This computer's key, in a file only the user can read.

use anyhow::{Context, Result};
use iroh::SecretKey;
use secrecy::{ExposeSecret, SecretBox};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use thingy_proto::link::MAX_NAME;

/// The key's 32 bytes, which never print.
pub type Identity = SecretBox<[u8; 32]>;

/// Reads the key, None before the first launch made one.
pub fn load(path: &Path) -> Result<Option<Identity>> {
    match fs::read(path) {
        Ok(bytes) => from_bytes(path, bytes).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(anyhow::Error::from(e).context(format!("reading {}", path.display()))),
    }
}

/// Reads the key, making one on first launch.
pub fn load_or_create(path: &Path) -> Result<Identity> {
    if let Ok(bytes) = fs::read(path) {
        return from_bytes(path, bytes);
    }

    let key = SecretKey::generate().to_bytes();

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("writing {}", path.display()))?;
    file.write_all(&key)?;
    Ok(SecretBox::new(Box::new(key)))
}

fn from_bytes(path: &Path, bytes: Vec<u8>) -> Result<Identity> {
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("{} is not a 32 byte key", path.display()))?;
    Ok(SecretBox::new(Box::new(bytes)))
}

pub fn secret_key(identity: &Identity) -> SecretKey {
    SecretKey::from_bytes(identity.expose_secret())
}

/// The folder the app with this identifier keeps its files in, made on first
/// use: where Tauri puts it (Application Support on a Mac), so every shell
/// of the app reads the same key and state.
pub fn data_dir(identifier: &str) -> Result<PathBuf> {
    let dir = dirs::data_dir()
        .context("this system has no data folder")?
        .join(identifier);
    fs::create_dir_all(&dir).with_context(|| format!("making {}", dir.display()))?;
    Ok(dir)
}

/// The name the phone shows for this Mac.
pub fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    let mut name = Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Mac".into());
    #[cfg(target_os = "android")]
    let mut name = String::from("Android");
    #[cfg(target_os = "ios")]
    let mut name = String::from("iPhone");
    #[cfg(not(any(target_os = "macos", target_os = "android", target_os = "ios")))]
    let mut name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Computer".into());
    name.truncate(name.floor_char_boundary(MAX_NAME));
    name
}

/// Deletes this computer's key and state in `dir`, so the next launch makes
/// new ones.
pub fn forget(dir: &Path) -> Result<()> {
    // The mesh was made with the old key, which is no member of a new one.
    // `mesh` is from before the compact format; it holds credentials in plain text.
    for mesh in ["mesh2", "mesh"] {
        match fs::remove_dir_all(dir.join("node").join(mesh)) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    for file in [
        "identity.key",
        "state.json",
        "search.sqlite",
        "search.sqlite-wal",
        "search.sqlite-shm",
    ] {
        match fs::remove_file(dir.join(file)) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
