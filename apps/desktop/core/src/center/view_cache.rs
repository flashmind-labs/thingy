//! What the app last listed, in one file, so a new launch has it at once.
//! Only what the server lists goes in, never a key.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Raised whenever the file's own layout changes.
const FORMAT: u32 = 1;
/// How long a changed view waits for the file, so a burst of changes, such
/// as a streaming session's, writes it once.
const WRITE_AFTER: Duration = Duration::from_secs(2);

/// One list kept for the next launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    /// The lists Cmd+K searches, which this side reads and ranks from.
    Palette,
    /// Saved counts for the memory agent, without the activity log.
    MemoryProgress,
}

#[derive(Serialize, Deserialize)]
struct CacheFile {
    format: u32,
    /// The app version that wrote it.
    app: String,
    /// By view name. One this version does not know, as an older app kept, is dropped.
    views: BTreeMap<String, Value>,
}

pub struct ViewCache {
    path: PathBuf,
    app: String,
    views: Mutex<BTreeMap<View, Value>>,
    /// Changes not yet written. A writer runs while it is above zero.
    unsaved: AtomicUsize,
    /// Held while the file is written, so an older write never lands last.
    saving: Mutex<()>,
}

impl ViewCache {
    /// Reads the file at `path`, which this app, version `app`, writes. A
    /// missing, unreadable or outdated one starts empty.
    pub fn load(path: PathBuf, app: &str) -> Self {
        let views = match read(&path) {
            Ok(views) => views,
            Err(e) => {
                log::info!("starting without the saved views: {e:#}");
                BTreeMap::new()
            }
        };
        Self {
            path,
            app: app.to_owned(),
            views: Mutex::new(views),
            unsaved: AtomicUsize::new(0),
            saving: Mutex::new(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<View, Value>> {
        self.views.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, view: View) -> Option<Value> {
        self.lock().get(&view).cloned()
    }

    /// Takes `value` as the latest `view`. True when the caller must run
    /// `write_unsaved` on a blocking thread; false when nothing changed, or
    /// when a writer runs already and will write this too.
    pub fn put(&self, view: View, value: Value) -> bool {
        {
            let mut views = self.lock();

            if views.get(&view) == Some(&value) {
                return false;
            }

            views.insert(view, value);
        }
        self.unsaved.fetch_add(1, Ordering::AcqRel) == 0
    }

    /// Writes the file until every change is in it. It blocks, so it runs
    /// off the async workers, and only one runs at a time.
    pub fn write_unsaved(&self) {
        loop {
            let seen = self.unsaved.load(Ordering::Acquire);

            if let Err(e) = self.save() {
                log::warn!("saving the views: {e:#}");
            }
            // A change made while writing keeps the count up: write again.
            if self.unsaved.fetch_sub(seen, Ordering::AcqRel) == seen {
                return;
            }
        }
    }

    /// Writes the changes a writer still waits to write, when the app quits.
    pub fn flush(&self) {
        if self.unsaved.load(Ordering::Acquire) == 0 {
            return;
        }

        if let Err(e) = self.save() {
            log::warn!("saving the views: {e:#}");
        }
    }

    /// Writes what is held now, through a partial file so a reader never
    /// sees half of it.
    fn save(&self) -> anyhow::Result<()> {
        let _saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = {
            let views = self.lock();
            serde_json::to_vec(&CacheFileRef {
                format: FORMAT,
                app: &self.app,
                views: &views,
            })?
        };

        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
        }

        let mut partial = self.path.as_os_str().to_owned();
        partial.push(".part");
        fs::write(&partial, &bytes).with_context(|| format!("writing {}", self.path.display()))?;
        fs::rename(&partial, &self.path)
            .with_context(|| format!("replacing {}", self.path.display()))?;
        metrics::counter!("thingy_persist_writes_total", "file" => "view_cache").increment(1);
        Ok(())
    }

    /// Forgets every view, when this computer starts over.
    pub fn clear(&self) {
        self.lock().clear();

        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => log::warn!("removing {}: {e}", self.path.display()),
        }
    }
}

/// `CacheFile` borrowed, so saving does not copy the views.
#[derive(Serialize)]
struct CacheFileRef<'a> {
    format: u32,
    app: &'a str,
    views: &'a BTreeMap<View, Value>,
}

fn read(path: &Path) -> anyhow::Result<BTreeMap<View, Value>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let file: CacheFile =
        serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", path.display()))?;
    if file.format != FORMAT {
        bail!(
            "{} is from format {} of app {}",
            path.display(),
            file.format,
            file.app
        );
    }

    Ok(file
        .views
        .into_iter()
        .filter_map(|(name, value)| {
            Some((serde_json::from_value(Value::String(name)).ok()?, value))
        })
        .collect())
}

/// Keeps `value` as the latest `view` for the next launch. The
/// file is written `WRITE_AFTER` later on a blocking thread, one write at a
/// time, and on quitting. It runs on the Tokio runtime.
pub fn cache_view<T: Serialize>(cache: &Arc<ViewCache>, view: View, value: &T) {
    let value = match serde_json::to_value(value) {
        Ok(value) => value,
        Err(e) => {
            log::warn!("keeping the {view:?} view: {e}");
            return;
        }
    };

    if cache.put(view, value) {
        tokio::spawn(write_later(cache.clone()));
    }
}

/// Writes `cache` once `WRITE_AFTER` has passed, with every change made meanwhile.
async fn write_later(cache: Arc<ViewCache>) {
    tokio::time::sleep(WRITE_AFTER).await;

    if let Err(e) = tokio::task::spawn_blocking(move || cache.write_unsaved()).await {
        log::warn!("saving the views stopped: {e}");
    }
}

#[cfg(test)]
#[path = "../tests/center_view_cache.rs"]
mod tests;
