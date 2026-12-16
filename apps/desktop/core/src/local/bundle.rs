//! Where the app carries the local server: `thingy-server` beside its own
//! executable, as Tauri puts a sidecar, and Postgres in its resources.

use std::{env, path::PathBuf};

/// Names another `thingy-server`, such as a development build's.
const SERVER_VARIABLE: &str = "THINGY_LOCAL_SERVER";
/// Names another Postgres folder, one with `bin/pg_ctl`.
const POSTGRES_VARIABLE: &str = "THINGY_LOCAL_POSTGRES";

/// The programs the local server runs.
#[derive(Debug, Clone)]
pub struct Bundle {
    pub server: PathBuf,
    /// The folder with `bin`, `lib` and `share`.
    pub postgres: PathBuf,
}

impl Bundle {
    /// The programs this app carries, or the ones the variables name. None
    /// for a build without them.
    pub fn find() -> Option<Self> {
        let exe = env::current_exe().ok()?;
        let beside = exe.parent()?;
        let server = env::var_os(SERVER_VARIABLE)
            .map(PathBuf::from)
            .unwrap_or_else(|| beside.join("thingy-server"));
        let postgres = env::var_os(POSTGRES_VARIABLE)
            .map(PathBuf::from)
            .unwrap_or_else(|| beside.join("../Resources/postgres"));
        Self::at(server, postgres)
    }

    /// These programs, when they are there.
    pub fn at(server: PathBuf, postgres: PathBuf) -> Option<Self> {
        let bundle = Self { server, postgres };
        let present =
            bundle.server.is_file() && bundle.pg_ctl().is_file() && bundle.tool("initdb").is_file();

        if !present {
            log::info!("this build has no local server");
            return None;
        }

        Some(bundle)
    }

    pub fn pg_ctl(&self) -> PathBuf {
        self.tool("pg_ctl")
    }

    pub fn initdb(&self) -> PathBuf {
        self.tool("initdb")
    }

    fn tool(&self, name: &str) -> PathBuf {
        self.postgres.join("bin").join(name)
    }
}
