//! A skill that is a whole GitHub folder, scripts and all. Its files are
//! fetched at one commit and staged on the server before the approval card,
//! so the allowed call keeps exactly what the card listed. Each installed
//! folder is named by its skill's id, never by anything the files say.

use crate::tools::fetch;
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};
use tokio::fs;
use url::Url;
use uuid::Uuid;

/// Where installed skill folders live: in the shell's workspace, which survives a redeploy.
pub(crate) const ROOT: &str = "/data/workspace/skills";
/// What a skill folder must hold.
pub(crate) const SKILL_FILE: &str = "SKILL.md";
/// Folders waiting for the user's answer.
const STAGING: &str = ".staging";
/// The most a whole folder may weigh.
const MAX_FOLDER: u64 = fetch::MAX_DOWNLOAD;

/// A folder of a GitHub repository at a branch, tag or commit.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct GithubFolder {
    owner: String,
    repo: String,
    at: String,
    path: Vec<String>,
}

/// One file of a folder, by its path inside it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FolderFile {
    pub(crate) path: String,
    pub(crate) size: u64,
    pub(crate) executable: bool,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
    commit: CommitDetail,
}

#[derive(Deserialize)]
struct CommitDetail {
    tree: TreeRef,
}

#[derive(Deserialize)]
struct TreeRef {
    sha: String,
}

#[derive(Deserialize)]
pub(crate) struct Tree {
    tree: Vec<Entry>,
    truncated: bool,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    mode: String,
    sha: String,
    size: Option<u64>,
}

impl GithubFolder {
    /// The folder a link points at: a repository, a folder, or a SKILL.md in one.
    pub(crate) fn from_link(link: &str) -> Option<Self> {
        let url = Url::parse(link).ok()?;

        if url.scheme() != "https"
            || !matches!(url.host_str(), Some("github.com" | "www.github.com"))
        {
            return None;
        }

        let parts: Vec<&str> = url.path_segments()?.filter(|p| !p.is_empty()).collect();
        let (owner, repo, at, path) = match parts.as_slice() {
            [owner, repo] => (owner, repo, "HEAD", &[][..]),
            [owner, repo, "tree", at, path @ ..] => (owner, repo, *at, path),
            [owner, repo, "blob", at, path @ .., SKILL_FILE] => (owner, repo, *at, path),
            _ => return None,
        };

        Some(Self {
            owner: (*owner).to_owned(),
            repo: repo.strip_suffix(".git").unwrap_or(repo).to_owned(),
            at: at.to_owned(),
            path: path.iter().map(|part| (*part).to_owned()).collect(),
        })
    }

    /// Fetches every file into `into`, returning the commit and what was written.
    pub(crate) async fn download(&self, into: &Path) -> Result<(String, Vec<FolderFile>)> {
        let repo = format!("https://api.github.com/repos/{}/{}", self.owner, self.repo);
        let commit: Commit = json(&format!("{repo}/commits/{}", self.at)).await?;
        let mut tree = commit.commit.tree.sha;

        for part in &self.path {
            let listed: Tree = json(&format!("{repo}/git/trees/{tree}")).await?;
            tree = listed.folder(part)?;
        }

        let listed: Tree = json(&format!("{repo}/git/trees/{tree}?recursive=1")).await?;
        let files = listed.files()?;

        for file in &files {
            let mut url = Url::parse("https://raw.githubusercontent.com/")?;
            url.path_segments_mut()
                .ok()
                .context("not a base URL")?
                .pop_if_empty()
                .extend([&self.owner, &self.repo, &commit.sha])
                .extend(&self.path)
                .extend(file.path.split('/'));
            let fetched = fetch::fetch_up_to(url.as_str(), file.size).await?;
            write(into, file, &fetched.data).await?;
        }

        Ok((commit.sha, files))
    }
}

impl Tree {
    /// The tree of the folder `name` listed here.
    fn folder(&self, name: &str) -> Result<String> {
        self.tree
            .iter()
            .find(|entry| entry.path == name && entry.mode == "040000")
            .map(|entry| entry.sha.clone())
            .context("the repository has no such folder")
    }

    /// The files of a recursive listing, checked to be safe to write and to hold a skill.
    pub(crate) fn files(self) -> Result<Vec<FolderFile>> {
        ensure!(!self.truncated, "the folder has too many files to list");
        let mut files = Vec::new();
        let mut total = 0u64;

        for entry in self.tree {
            let executable = match entry.mode.as_str() {
                "040000" => continue,
                "100644" => false,
                "100755" => true,
                _ => bail!("the folder holds a link or a submodule"),
            };
            let plain = Path::new(&entry.path)
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
            ensure!(plain, "the folder holds a path that leaves it");
            let size = entry.size.context("a file has no size")?;
            total = total.saturating_add(size);
            files.push(FolderFile {
                path: entry.path,
                size,
                executable,
            });
        }

        ensure!(
            total <= MAX_FOLDER,
            "the folder is larger than {} MiB",
            MAX_FOLDER >> 20
        );
        ensure!(
            files.iter().any(|file| file.path == SKILL_FILE),
            "the folder has no {SKILL_FILE}"
        );

        Ok(files)
    }
}

async fn json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T> {
    let fetched = fetch::fetch_up_to(url, fetch::MAX_DOWNLOAD)
        .await
        .context("GitHub did not list the folder")?;
    serde_json::from_slice(&fetched.data).context("GitHub's answer was not understood")
}

/// Writes one file of a folder, keeping its executable bit.
pub(crate) async fn write(into: &Path, file: &FolderFile, data: &[u8]) -> Result<()> {
    let path = into.join(&file.path);
    fs::create_dir_all(path.parent().context("a file has no folder")?).await?;
    fs::write(&path, data).await?;

    #[cfg(unix)]
    if file.executable {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).await?;
    }

    Ok(())
}

/// Where the folder of the call `key` waits under `root`.
pub(crate) fn staging(root: &Path, key: &[&str]) -> PathBuf {
    let mut hash = Sha256::new();

    for part in key {
        hash.update(part.as_bytes());
        hash.update([0]);
    }

    let name: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    root.join(STAGING).join(name)
}

/// The folder of the skill `id`.
pub(crate) fn installed(root: &Path, id: Uuid) -> PathBuf {
    root.join(id.to_string())
}

/// The steps of an installed folder: its SKILL.md after the frontmatter.
pub(crate) async fn steps(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join(SKILL_FILE)).await.ok()?;
    let text = text.replace("\r\n", "\n");
    let (_, steps) = text.split_once("\n---\n")?;
    Some(steps.trim().to_owned())
}

/// Removes the folder of the skill `id`, if it has one.
pub(crate) async fn remove(root: &Path, id: Uuid) {
    match fs::remove_dir_all(installed(root, id)).await {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => log::warn!("unable to remove the folder of skill {id}: {error}"),
    }
}

#[cfg(test)]
#[path = "../../tests/tools_skill_folder.rs"]
mod tests;
