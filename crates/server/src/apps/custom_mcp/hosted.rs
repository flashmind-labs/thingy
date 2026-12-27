//! Servers an agent wrote, which Thingy runs inside its own container.
//!
//! The agent writes `server.py` in the workspace, and a deploy copies it to a
//! folder of the server's own under `/data/mcp`, so later edits change nothing
//! until the next deploy. Each server runs as its own Linux user, such as
//! `mcp-gandi`, which reads its code and writes only its home. That user is made
//! again after a redeploy of the container: its id is the owner of the home.

use super::PREFIX;
use crate::{tools::server_shell, vault::SecretName};
use anyhow::{Context, Result, bail};
use std::{
    fmt,
    io::ErrorKind,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, chown},
    path::{Path, PathBuf},
    str::FromStr,
    sync::Mutex,
};
use tokio::process::Command;

/// The file an agent writes and a deploy copies.
pub(crate) const ENTRY: &str = "server.py";
/// What the running file is kept as while a new one is tried.
const PREVIOUS: &str = "server.py.previous";
/// The largest file a deploy takes.
const MAX_ENTRY: u64 = 1024 * 1024;
/// Where deployed servers live, on the data volume.
pub(crate) const ROOT: &str = "/data/mcp";
/// The folder of the workspace agents write servers in.
const SOURCES: &str = "mcp";
/// The first id given to a server's user, above the system's and Rayfish's.
const FIRST_UID: u32 = 48_000;
/// The most servers of one name, each of another Thingy user.
const MAX_SAME_NAME: u32 = 1000;
/// Where the server's own config may be, which holds its keys.
const CONFIGS: [&str; 2] = ["/data/config.toml", "/etc/thingy/config.toml"];

/// Held while an id is picked, so two servers never get the same one.
static CLAIMS: Mutex<()> = Mutex::new(());

/// The Linux user a deployed server runs as, such as `mcp-gandi`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostUser(String);

/// Text that names no server's user.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not the user of a deployed MCP server")]
pub struct HostUserError(String);

impl HostUser {
    /// The user's folder among the deployed servers in `root`.
    fn dir(&self, root: &Path) -> PathBuf {
        root.join(&self.0)
    }

    /// The deployed code, which the user only reads.
    pub(crate) fn entry(&self, root: &Path) -> PathBuf {
        self.dir(root).join(ENTRY)
    }

    /// Where its server runs, the only folder the user writes.
    pub(crate) fn home(&self, root: &Path) -> PathBuf {
        self.dir(root).join("home")
    }
}

impl FromStr for HostUser {
    type Err = HostUserError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        let valid = text.len() <= 32
            && text
                .strip_prefix("mcp-")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(plain));

        valid
            .then(|| Self(text.to_owned()))
            .ok_or_else(|| HostUserError(text.to_owned()))
    }
}

impl AsRef<str> for HostUser {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HostUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A deployed server: who it runs as, and the saved secrets it may use. Only
/// their names are kept; each start looks the values up.
#[derive(Clone, Debug)]
pub struct Hosted {
    pub user: HostUser,
    pub secrets: Vec<SecretName>,
}

/// Where this Thingy server runs the servers agents wrote.
#[derive(Clone, Debug)]
pub(crate) struct Hosting {
    /// Where agents write them, a folder for each.
    sources: PathBuf,
    /// Where deployed ones live, a folder for each.
    root: PathBuf,
    /// The command that runs a file.
    runner: Vec<String>,
    /// Whether each runs as a user of its own, which only root can set.
    own_users: bool,
}

impl Hosting {
    /// The hosting of this server; `None` outside its container.
    pub(crate) fn find() -> Option<Self> {
        server_shell::available().then(|| Self {
            sources: Path::new(server_shell::WORKSPACE).join(SOURCES),
            root: ROOT.into(),
            runner: ["uv", "run", "--script"].map(str::to_owned).into(),
            own_users: true,
        })
    }

    /// Hosting in `dir` that runs files with plain Python, as users of their own only when root runs
    /// the tests, as in a container.
    #[cfg(test)]
    pub(crate) fn for_test(dir: &Path) -> Self {
        Self {
            sources: dir.join("sources"),
            root: dir.join("deployed"),
            runner: vec!["python3".to_owned()],
            own_users: std::fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0),
        }
    }

    /// The file an agent writes for the server `name`, such as `mcp_gandi`.
    pub(crate) fn source(&self, name: &str) -> PathBuf {
        let folder = name.strip_prefix(PREFIX).unwrap_or(name);
        self.sources.join(folder).join(ENTRY)
    }

    /// The code of the server `name`, or why it cannot be deployed, worded for the agent.
    pub(crate) fn read_source(&self, name: &str) -> Result<Vec<u8>> {
        let path = self.source(name);
        let found = match std::fs::metadata(&path) {
            Ok(found) => found,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                bail!(
                    "There is no {}. Write the server there first.",
                    path.display()
                )
            }
            Err(error) => return Err(error).context(format!("reading {}", path.display())),
        };

        if !found.is_file() || found.len() > MAX_ENTRY {
            bail!("{} must be a file of at most 1 MB.", path.display());
        }

        std::fs::read(&path).with_context(|| format!("reading {}", path.display()))
    }

    /// Makes the folder and picks the user for a new server `name`.
    pub(crate) fn claim(&self, name: &str) -> Result<HostUser> {
        let _claim = CLAIMS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let base = name.strip_prefix(PREFIX).unwrap_or(name);
        std::fs::create_dir_all(&self.root).context("making the servers' folder")?;
        // The users pass through it and cannot list it.
        std::fs::set_permissions(&self.root, PermissionsExt::from_mode(0o711))?;
        let id = self.next_id()?;

        for n in 1..=MAX_SAME_NAME {
            let user: HostUser = match n {
                1 => format!("mcp-{base}").parse()?,
                n => format!("mcp-{base}-{n}").parse()?,
            };
            let dir = self.dir(&user);

            match std::fs::DirBuilder::new().mode(0o750).create(&dir) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error).context("making the server's folder"),
            }

            let home = self.home(&user);
            std::fs::DirBuilder::new().mode(0o700).create(&home)?;

            if self.own_users {
                chown(&dir, Some(0), Some(id))?;
                chown(&home, Some(id), Some(id))?;
            }

            return Ok(user);
        }

        bail!("Too many servers are called {base}. Pick another name.")
    }

    /// Makes `code` what `user`'s server runs, keeping the file it replaces.
    pub(crate) fn install(&self, user: &HostUser, code: &[u8]) -> Result<()> {
        let dir = self.dir(user);
        let entry = user.entry(&self.root);
        let staged = dir.join("server.py.next");
        std::fs::write(&staged, code).context("saving the server's code")?;
        std::fs::set_permissions(&staged, PermissionsExt::from_mode(0o640))?;

        if self.own_users {
            let owner = std::fs::metadata(self.home(user))?;
            chown(&staged, Some(0), Some(owner.gid()))?;
        }

        if entry.exists() {
            std::fs::rename(&entry, dir.join(PREVIOUS)).context("keeping the previous code")?;
        }

        std::fs::rename(&staged, &entry).context("putting the new code in place")
    }

    /// Puts back the file the last [`Self::install`] replaced.
    pub(crate) fn restore(&self, user: &HostUser) -> Result<()> {
        let dir = self.dir(user);
        std::fs::rename(dir.join(PREVIOUS), user.entry(&self.root)).context("putting back the code")
    }

    /// Deletes `user` and its server's code and home. The source stays in the workspace.
    pub(crate) async fn remove(&self, user: &HostUser) {
        if self.own_users {
            run("userdel", &["--force", user.as_ref()]).await;
        }

        if let Err(error) = tokio::fs::remove_dir_all(self.dir(user)).await
            && error.kind() != ErrorKind::NotFound
        {
            log::warn!("mcp: unable to delete the folder of {user}: {error}");
        }
    }

    /// The command that starts `user`'s server, as that user and with nothing of
    /// Thingy's environment.
    pub(crate) async fn command(&self, user: &HostUser) -> Result<Command> {
        let home = self.home(user);
        let owner = tokio::fs::metadata(&home)
            .await
            .context("Its folder is gone. Deploy it again")?;
        let (program, args) = self.runner.split_first().context("No command runs it")?;
        let mut command = Command::new(program);
        command
            .args(args)
            .arg(user.entry(&self.root))
            .current_dir(&home)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &home)
            .env("USER", user.as_ref())
            .env("LOGNAME", user.as_ref())
            .env("LANG", "C.UTF-8")
            .env("NO_COLOR", "1")
            .env("PYTHONUNBUFFERED", "1")
            .env("UV_CACHE_DIR", home.join(".uv/cache"))
            .env("UV_PYTHON_INSTALL_DIR", home.join(".uv/python"));

        if self.own_users {
            // Never root, even if the folder's owner was changed.
            if owner.uid() < FIRST_UID || owner.gid() < FIRST_UID {
                bail!("Its folder has the wrong owner. Remove the server and deploy it again.");
            }

            ensure_user(user, owner.uid(), owner.gid(), &home).await;
            command.uid(owner.uid()).gid(owner.gid());
        }

        Ok(command)
    }

    /// The server's config file, when every user of the container can read it.
    pub(crate) fn exposed_config(&self) -> Option<&'static str> {
        CONFIGS.into_iter().filter(|_| self.own_users).find(|path| {
            std::fs::metadata(path).is_ok_and(|found| found.permissions().mode() & 0o004 != 0)
        })
    }

    fn dir(&self, user: &HostUser) -> PathBuf {
        user.dir(&self.root)
    }

    fn home(&self, user: &HostUser) -> PathBuf {
        user.home(&self.root)
    }

    /// One more than the highest id a deployed server has.
    fn next_id(&self) -> Result<u32> {
        let mut next = FIRST_UID;

        for entry in std::fs::read_dir(&self.root)? {
            if let Ok(home) = std::fs::metadata(entry?.path().join("home")) {
                next = next.max(home.uid().saturating_add(1));
            }
        }

        Ok(next)
    }
}

/// Names `uid` in the container, whose list of users a redeploy resets. The id
/// is what keeps servers apart, so one without a name still starts.
async fn ensure_user(user: &HostUser, uid: u32, gid: u32, home: &Path) {
    let name = user.as_ref();

    if run("getent", &["passwd", name]).await {
        return;
    }

    let (uid, gid) = (uid.to_string(), gid.to_string());
    let home = home.to_string_lossy();
    let named = run("groupadd", &["--gid", &gid, name]).await
        && run(
            "useradd",
            &[
                "--uid",
                &uid,
                "--gid",
                &gid,
                "--no-create-home",
                "--home-dir",
                &home,
                "--shell",
                "/usr/sbin/nologin",
                name,
            ],
        )
        .await;

    if !named {
        log::warn!("mcp: unable to name the user {name}; it runs as id {uid}");
    }
}

/// Whether `program` ran with `args` and succeeded.
async fn run(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .output()
        .await
        .is_ok_and(|output| output.status.success())
}
