//! The app's log, under `~/Library/Logs/Thingy`, the place macOS keeps logs
//! and Console shows them, so a user can send it. Thingy's own lines from
//! debug up, iroh and the networking crates under it only when something
//! goes wrong. `RUST_LOG` overrides it. `window` reads it back for a
//! problem report.

use chrono::{DateTime, SecondsFormat};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tracing_appender::{
    non_blocking::WorkerGuard,
    rolling::{InitError, RollingFileAppender, Rotation},
};
use tracing_subscriber::EnvFilter;

const LOG_FILTER: &str = "info,thingy_desktop=debug,iroh=warn,noq=warn,n0=warn,\
                          netwatch=warn,netdev=warn";
/// The log files are `thingy.<date>.log`.
const PREFIX: &str = "thingy";
const SUFFIX: &str = "log";
/// The current daily log and the two previous daily logs.
const FILES_KEPT: usize = 3;
/// A page's error is cut to this many characters.
const WEBVIEW_CHARS: usize = 4000;

pub(crate) fn dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Thingy/Logs"))
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join("Library/Logs/Thingy"))
    }
}

/// Starts logging to the file, written on a thread of its own. The guard
/// flushes it when dropped. Without a file the app runs as before, silent.
pub fn start() -> Option<WorkerGuard> {
    let dir = dir()?;
    let file = match appender(&dir) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("no log file in {}: {e}", dir.display());
            return None;
        }
    };
    let (writer, guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(LOG_FILTER));
    // Also takes the `log` crate's lines, which Thingy writes.
    if let Err(e) = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .try_init()
    {
        eprintln!("no log: {e}");
    }
    // A command that panics never answers its window: the log says so.
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic: {info}");
        default(info);
    }));
    Some(guard)
}

/// Logs a page's error or diagnostic. Existing callers send errors.
#[tauri::command]
pub fn log_webview(window: tauri::Window, message: String, info: Option<bool>) {
    let message: String = message.chars().take(WEBVIEW_CHARS).collect();
    if info.unwrap_or(false) {
        log::info!(target: "webview", "{}: {message}", window.label());
    } else {
        log::error!(target: "webview", "{}: {message}", window.label());
    }
}

fn appender(dir: &Path) -> Result<RollingFileAppender, InitError> {
    RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(PREFIX)
        .filename_suffix(SUFFIX)
        .max_log_files(FILES_KEPT)
        .build(dir)
}

/// The log's lines written at or after `since` (Unix seconds), the newest
/// whole ones that fit in `max` bytes. It blocks.
pub(crate) fn window(since: i64, max: usize) -> io::Result<String> {
    let dir = dir().ok_or_else(|| io::Error::other("no home folder"))?;
    window_in(&dir, since, max)
}

fn window_in(dir: &Path, since: i64, max: usize) -> io::Result<String> {
    // A time chrono cannot name asks for the whole log.
    let since = DateTime::from_timestamp(since, 0)
        .map(|at| at.to_rfc3339_opts(SecondsFormat::Secs, true))
        .unwrap_or_default();
    let mut files: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(SUFFIX))
        })
        .collect();
    // Dated names sort oldest first.
    files.sort();
    let mut kept = String::new();
    let mut keeping = false;

    for file in files {
        // A file that went with the daily rotation meanwhile is skipped.
        let Ok(bytes) = fs::read(&file) else {
            continue;
        };

        for line in String::from_utf8_lossy(&bytes).lines() {
            // A line with no time of its own continues the one before.
            if let Some(at) = written_at(line) {
                keeping = at >= &since[..since.len().min(at.len())];
            }

            if keeping {
                kept.push_str(line);
                kept.push('\n');
            }
        }
    }

    Ok(newest_lines(kept, max))
}

/// The time a log line starts with, to the second: `2000-01-02T03:04:05`.
fn written_at(line: &str) -> Option<&str> {
    const SECONDS: usize = 19;
    let at = line.get(..SECONDS)?;
    let bytes = at.as_bytes();
    (bytes[4] == b'-' && bytes[10] == b'T' && bytes[13] == b':').then_some(at)
}

/// The newest whole lines of `log` that fit in `max` bytes.
fn newest_lines(log: String, max: usize) -> String {
    if log.len() <= max {
        return log;
    }

    let from = log.ceil_char_boundary(log.len() - max);

    // A line starts right after a newline; one longer than `max` is dropped.
    match log[from..].find('\n') {
        Some(newline) => log[from + newline + 1..].to_owned(),
        None => String::new(),
    }
}

#[cfg(test)]
#[path = "../tests/platform_logfile.rs"]
mod tests;
