//! The folder each dashboard keeps its files in: `index.html` and what the
//! page loads, or `dashboard.oui`. The agent edits the files in place.
//!
//! A folder's path always comes from the dashboard's id, never from a caller,
//! and a file is served only when it really is inside its folder.

use crate::protocol::{DashboardFormat, FilePart};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use std::{
    io::{ErrorKind, SeekFrom},
    path::{Component, Path, PathBuf},
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt},
};
use uuid::Uuid;

/// The file a dashboard of `format` is drawn from.
pub(crate) fn entry(format: DashboardFormat) -> &'static str {
    match format {
        DashboardFormat::Html => "index.html",
        DashboardFormat::Openui | DashboardFormat::Unknown => "dashboard.oui",
    }
}

/// The folder that holds every dashboard's own.
#[derive(Debug)]
pub(crate) struct DashboardFolders {
    root: PathBuf,
}

impl DashboardFolders {
    /// Keeps dashboards in `root`, which it makes.
    pub(super) async fn open(root: &Path) -> Result<Self> {
        let root = std::path::absolute(root)?;
        fs::create_dir_all(&root)
            .await
            .with_context(|| format!("making {}", root.display()))?;

        Ok(Self { root })
    }

    /// The folder of dashboard `id`; none for an id the server did not make.
    pub(super) fn folder(&self, id: &str) -> Option<PathBuf> {
        let id = Uuid::parse_str(id).ok()?;
        Some(self.root.join(id.to_string()))
    }

    /// Replaces file `name` in the folder of `id`, whole or not at all, dated `at`.
    pub(super) async fn write(
        &self,
        id: &str,
        name: &str,
        contents: &str,
        at: DateTime<Utc>,
    ) -> Result<()> {
        let folder = self.folder(id).context("the dashboard has no folder")?;
        fs::create_dir_all(&folder).await?;
        let draft = folder.join(format!(".{name}.{}", Uuid::new_v4()));
        let written = async {
            fs::write(&draft, contents).await?;
            fs::rename(&draft, folder.join(name)).await
        }
        .await;

        if let Err(error) = written {
            let _ = fs::remove_file(&draft).await;
            return Err(error).with_context(|| format!("writing {name} in {}", folder.display()));
        }

        self.date(id, name, at).await
    }

    /// Dates file `name` of `id` as last changed `at`.
    pub(super) async fn date(&self, id: &str, name: &str, at: DateTime<Utc>) -> Result<()> {
        let folder = self.folder(id).context("the dashboard has no folder")?;
        let file = fs::OpenOptions::new()
            .write(true)
            .open(folder.join(name))
            .await?;
        file.into_std().await.set_modified(at.into())?;
        Ok(())
    }

    /// The text of file `name` of `id`, if it is there and at most `max` bytes.
    pub(super) async fn read(&self, id: &str, name: &str, max: usize) -> Result<Option<String>> {
        let Some(path) = self.inside(id, name).await? else {
            return Ok(None);
        };
        let mut text = String::new();
        let read = fs::File::open(&path)
            .await?
            .take(max as u64 + 1)
            .read_to_string(&mut text)
            .await
            .with_context(|| format!("reading {name}"))?;

        if read > max {
            anyhow::bail!("{name} is over {max} bytes");
        }

        Ok(Some(text))
    }

    /// Up to `len` bytes of the file at `path` in the folder of `id`, from `offset` on.
    pub(super) async fn part(
        &self,
        id: &str,
        path: &str,
        offset: u64,
        len: u64,
    ) -> Result<Option<FilePart>> {
        let Some(path) = self.inside(id, path).await? else {
            return Ok(None);
        };
        let mut file = fs::File::open(&path).await?;
        let size = file.metadata().await?.len();
        file.seek(SeekFrom::Start(offset)).await?;
        let mut data = Vec::new();
        file.take(len).read_to_end(&mut data).await?;

        Ok(Some(FilePart { data, size }))
    }

    /// When a file at the top of the folder of `id` last changed.
    pub(super) async fn changed(&self, id: &str) -> Option<DateTime<Utc>> {
        let mut entries = fs::read_dir(self.folder(id)?).await.ok()?;
        let mut latest = None;

        while let Ok(Some(entry)) = entries.next_entry().await {
            // Drafts and other hidden files are not part of the dashboard.
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }

            let modified = entry.metadata().await.and_then(|found| found.modified());
            latest = latest.max(modified.ok().map(DateTime::<Utc>::from));
        }

        latest
    }

    /// Deletes the folder of `id` with everything in it.
    pub(super) async fn remove(&self, id: &str) -> Result<()> {
        let Some(folder) = self.folder(id) else {
            return Ok(());
        };

        match fs::remove_dir_all(&folder).await {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(error).with_context(|| format!("deleting {}", folder.display()))
            }
            _ => Ok(()),
        }
    }

    /// The real path of the file at `path` in the folder of `id`; none when it is absent, is
    /// no file, or is somewhere else, as through `..` or a link that leaves the folder.
    async fn inside(&self, id: &str, path: &str) -> Result<Option<PathBuf>> {
        let Some(folder) = self.folder(id) else {
            return Ok(None);
        };
        let path = Path::new(path);
        let plain = path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));

        if !plain {
            return Ok(None);
        }

        let real = |path: PathBuf| async move {
            match fs::canonicalize(&path).await {
                Ok(real) => Ok(Some(real)),
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidInput
                    ) =>
                {
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        };
        // The folder itself must be the one under the root, not a link elsewhere.
        let Some(root) = real(self.root.clone()).await? else {
            return Ok(None);
        };
        let own = root.join(folder.file_name().unwrap_or_default());
        let Some(found) = real(folder.join(path)).await? else {
            return Ok(None);
        };
        let served = found.starts_with(&own) && fs::metadata(&found).await?.is_file();

        Ok(served.then_some(found))
    }
}

#[cfg(test)]
#[path = "../tests/store_dashboard_folders.rs"]
mod tests;
