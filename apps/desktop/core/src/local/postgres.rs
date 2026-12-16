//! The local server's own Postgres: made with `initdb` on first start, then
//! started and stopped with `pg_ctl`. It listens on a free port on this Mac
//! only, with no Unix socket, and takes the password picked for it.

use super::{
    bundle::Bundle,
    files::{DB_USER, LocalFiles, write_private},
};
use anyhow::{Context, Result};
use secrecy::{ExposeSecret, SecretString};
use std::{
    fs,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::process::Command;

/// How long `pg_ctl` waits for Postgres to start or stop, in seconds.
const WAIT_SECS: &str = "60";

/// A running Postgres.
pub(super) struct Postgres {
    pg_ctl: PathBuf,
    data: PathBuf,
    pub port: u16,
}

impl Postgres {
    /// Starts the database, making it first if there is none. One left
    /// running by an app that did not quit cleanly is stopped first.
    pub async fn start(
        bundle: &Bundle,
        files: &LocalFiles,
        password: &SecretString,
    ) -> Result<Self> {
        let data = files.postgres_data();

        if !data.join("PG_VERSION").is_file() {
            init(bundle, files, &data, password).await?;
        }

        let pg_ctl = bundle.pg_ctl();
        let left = Command::new(&pg_ctl)
            .arg("status")
            .arg("-D")
            .arg(&data)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .context("running pg_ctl")?;

        if left.success() {
            log::info!("stopping the local database left running");
            stop(&pg_ctl, &data).await?;
        }

        let port = free_tcp_port()?;
        let options =
            format!("-p {port} -c listen_addresses=127.0.0.1 -c unix_socket_directories=''");
        run(Command::new(&pg_ctl)
            .args(["start", "-w", "-t", WAIT_SECS, "-D"])
            .arg(&data)
            .arg("-l")
            .arg(files.postgres_log())
            .arg("-o")
            .arg(options))
        .await
        .with_context(|| {
            format!(
                "the database did not start: {}",
                last_lines(&files.postgres_log(), 5)
            )
        })?;

        Ok(Self { pg_ctl, data, port })
    }

    pub async fn stop(&self) -> Result<()> {
        stop(&self.pg_ctl, &self.data).await
    }
}

/// Makes the database, readable by this user only, with the server's role
/// and its password. A half made one from an earlier try is removed first.
async fn init(
    bundle: &Bundle,
    files: &LocalFiles,
    data: &Path,
    password: &SecretString,
) -> Result<()> {
    log::info!("making the local database");

    if data.exists() {
        fs::remove_dir_all(data).with_context(|| format!("removing {}", data.display()))?;
    }

    let password_file = files.postgres_data().with_extension("password");
    write_private(&password_file, password.expose_secret().as_bytes())?;
    let made = run(Command::new(bundle.initdb())
        .arg("-D")
        .arg(data)
        .args([
            "-U",
            DB_USER,
            "-A",
            "scram-sha-256",
            "-E",
            "UTF8",
            "--locale=C",
            "--no-instructions",
        ])
        .arg(format!("--pwfile={}", password_file.display())))
    .await;
    let _ = fs::remove_file(&password_file);
    made.context("making the database")
}

async fn stop(pg_ctl: &Path, data: &Path) -> Result<()> {
    run(Command::new(pg_ctl)
        .args(["stop", "-w", "-t", WAIT_SECS, "-m", "fast", "-D"])
        .arg(data))
    .await
    .context("stopping the database")
}

/// Runs a command to its end; its output is the error when it fails.
async fn run(command: &mut Command) -> Result<()> {
    let output = command
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .context("running a Postgres program")?;

    if output.status.success() {
        return Ok(());
    }

    let said = String::from_utf8_lossy(&output.stderr);
    anyhow::bail!("{} ({})", said.trim(), output.status)
}

/// A TCP port free on this Mac now.
fn free_tcp_port() -> Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("finding a free port")?;
    Ok(listener.local_addr()?.port())
}

/// The end of a log, for an error.
pub(super) fn last_lines(path: &Path, count: usize) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}
