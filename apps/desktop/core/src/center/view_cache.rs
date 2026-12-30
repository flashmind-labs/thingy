//! What the app last listed, in one file, so a new launch has it at once.
//! Only what the server lists goes in, never a key.

use crate::{state::write, writer::Writer};
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::watch;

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

type Views = BTreeMap<View, Value>;

pub struct ViewCache {
    /// Shared with a write under way rather than cloned for it.
    views: watch::Sender<Arc<Views>>,
    writer: Writer,
}

impl ViewCache {
    /// Reads the file at `path`, which this app, version `app`, writes. A
    /// missing, unreadable or outdated one starts empty.
    pub fn load(path: PathBuf, app: &str) -> Self {
        let views = match read(&path) {
            Ok(views) => views,
            Err(e) => {
                log::info!("starting without the saved views: {e:#}");
                Views::new()
            }
        };
        let views = watch::Sender::new(Arc::new(views));
        let mut newest = views.subscribe();
        let app = app.to_owned();
        let writer = Writer::start(WRITE_AFTER, move || {
            // On quitting there may be nothing new.
            if !newest.has_changed().unwrap_or(true) {
                return;
            }

            let views = newest.borrow_and_update().clone();

            if let Err(e) = save(&path, &app, &views) {
                log::warn!("saving the views: {e:#}");
            }
        });
        Self { views, writer }
    }

    pub fn get(&self, view: View) -> Option<Value> {
        self.views.borrow().get(&view).cloned()
    }

    /// Takes `value` as the latest `view`.
    fn put(&self, view: View, value: Value) {
        let changed = self.views.send_if_modified(|views| {
            if views.get(&view) == Some(&value) {
                return false;
            }

            Arc::make_mut(views).insert(view, value);
            true
        });

        if changed {
            self.writer.soon();
        }
    }

    /// Writes the changes that still wait, when the app quits.
    pub fn flush(&self) {
        self.writer.flush();
    }

    /// Forgets every view, when this computer starts over. The file is gone
    /// when this returns.
    pub fn clear(&self) {
        self.views.send_replace(Arc::default());
        self.writer.flush();
    }
}

/// Writes `views` to `path` through a partial file, so a reader never sees half
/// of it. With none there is no file.
fn save(path: &Path, app: &str, views: &Views) -> anyhow::Result<()> {
    if views.is_empty() {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                Err(e).with_context(|| format!("removing {}", path.display()))
            }
            _ => Ok(()),
        };
    }

    let bytes = serde_json::to_vec(&CacheFileRef {
        format: FORMAT,
        app,
        views,
    })?;

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }

    write(path, &bytes).with_context(|| format!("writing {}", path.display()))?;
    metrics::counter!("thingy_persist_writes_total", "file" => "view_cache").increment(1);
    Ok(())
}

/// `CacheFile` borrowed, so saving does not copy the views.
#[derive(Serialize)]
struct CacheFileRef<'a> {
    format: u32,
    app: &'a str,
    views: &'a Views,
}

fn read(path: &Path) -> anyhow::Result<Views> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Views::new()),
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

/// Keeps `value` as the latest `view` for the next launch. The file is written
/// `WRITE_AFTER` later, and on quitting.
pub fn cache_view<T: Serialize>(cache: &ViewCache, view: View, value: &T) {
    match serde_json::to_value(value) {
        Ok(value) => cache.put(view, value),
        Err(e) => log::warn!("keeping the {view:?} view: {e}"),
    }
}

#[cfg(test)]
#[path = "../tests/center_view_cache.rs"]
mod tests;
