//! Watching the screen in live mode: while live mode is on, the app tells
//! its server what the screen shows each time it changes, on a stream of
//! its own (`thingy_proto::desktop::Push`). Accessibility notifications and
//! a cheap look at the pixels a few times a second say when to look again;
//! looks are coalesced to at most one per `PUSH_GAP`, and only a screen
//! that differs from the last one sent goes out.

use super::hands;
use iroh::endpoint::Connection;
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use thingy_proto::desktop::{Noticed, Push, ScreenUpdate, write_frame};
use tokio::sync::watch;

/// The shortest time between two looks, so at most four a second.
pub(crate) const PUSH_GAP: Duration = Duration::from_millis(250);
/// How often the pixels are looked at.
pub(crate) const FRAME_EVERY: Duration = Duration::from_millis(250);
/// Elements a pushed screen lists, as the planner reads them.
const MAX_ELEMENTS: u32 = 150;
/// The side of the grid the pixels are sampled on, and how much a sample
/// must move to count as a change.
pub(crate) const GRID: (usize, usize) = (256, 160);
const PIXEL_STEP: u8 = 6;
/// The pause before pushing again after a stream failed.
const RETRY_PAUSE: Duration = Duration::from_secs(2);

/// Pushes the screen on `connection` whenever `live` is on, until the
/// connection closes. Never returns otherwise.
pub(crate) async fn push(connection: &Connection, mut live: watch::Receiver<bool>) {
    loop {
        if live.wait_for(|on| *on).await.is_err() {
            return std::future::pending().await;
        }

        match push_while_live(connection, &mut live).await {
            Ok(updates) => {
                log::info!("live screen stream ended after {updates} updates");

                // The watcher stopped while live mode is still on: not at once again.
                if *live.borrow() {
                    tokio::time::sleep(RETRY_PAUSE).await;
                }
            }
            Err(e) => {
                log::info!("the live screen stream failed: {e}");
                tokio::time::sleep(RETRY_PAUSE).await;
            }
        }
    }
}

/// One stream: the watcher runs off the async workers and leaves its
/// newest screen in a slot, and the newest one goes out as soon as the
/// stream takes it. Ends when live mode does.
async fn push_while_live(
    connection: &Connection,
    live: &mut watch::Receiver<bool>,
) -> anyhow::Result<u64> {
    let mut send = connection.open_uni().await?;
    let stop = Arc::new(AtomicBool::new(false));
    let _stop = StopOnDrop(stop.clone());
    let (newest, mut updates) = watch::channel::<Option<ScreenUpdate>>(None);
    tokio::task::spawn_blocking(move || {
        hands::watch(MAX_ELEMENTS, &stop, &mut |update| {
            newest.send(Some(update)).is_ok()
        });
    });
    let mut sent = 0;
    let writing = async {
        while updates.changed().await.is_ok() {
            let update = updates.borrow_and_update().clone();

            if let Some(update) = update {
                write_frame(&mut send, &Push::Screen(update)).await?;
                sent += 1;
            }
        }

        anyhow::Ok(())
    };
    let ended = tokio::select! {
        written = writing => written,
        _ = live.wait_for(|on| !*on) => Ok(()),
    };
    ended?;

    if let Err(e) = send.finish() {
        log::debug!("finishing the live screen stream: {e}");
    }

    Ok(sent)
}

/// Stops the watcher when the stream's task ends, however it ends.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Coalesces what was noticed into looks at most `gap` apart.
#[derive(Debug)]
pub(crate) struct Throttle {
    gap: Duration,
    last: Option<Instant>,
    pending: BTreeSet<Noticed>,
}

impl Throttle {
    pub(crate) fn new(gap: Duration) -> Self {
        Self {
            gap,
            last: None,
            pending: BTreeSet::new(),
        }
    }

    pub(crate) fn note(&mut self, noticed: Noticed) {
        self.pending.insert(noticed);
    }

    /// Everything noticed since the last look, when one is due at `now`.
    pub(crate) fn due(&mut self, now: Instant) -> Option<Vec<Noticed>> {
        if self.pending.is_empty() || self.until(now) > Duration::ZERO {
            return None;
        }

        self.last = Some(now);
        Some(std::mem::take(&mut self.pending).into_iter().collect())
    }

    /// How long until a look may come, from `now`.
    pub(crate) fn until(&self, now: Instant) -> Duration {
        self.last.map_or(Duration::ZERO, |last| {
            (last + self.gap).saturating_duration_since(now)
        })
    }

    /// Whether something waits for a look.
    pub(crate) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// Tells a changed frame from the last one that counted: any sample of a
/// luma grid moving by more than `PIXEL_STEP`. The baseline only moves on
/// a change, so small changes add up.
#[derive(Debug, Default)]
pub(crate) struct FrameGate {
    base: Option<Vec<u8>>,
}

impl FrameGate {
    /// Whether `grid` differs from the baseline; the first grid counts as
    /// no change.
    pub(crate) fn changed(&mut self, grid: Vec<u8>) -> bool {
        let changed = match &self.base {
            None => {
                self.base = Some(grid);
                return false;
            }
            Some(base) if base.len() != grid.len() => true,
            Some(base) => base
                .iter()
                .zip(&grid)
                .any(|(a, b)| a.abs_diff(*b) > PIXEL_STEP),
        };

        if changed {
            self.base = Some(grid);
        }

        changed
    }
}

/// The luma of each pixel of a BGRA image, `width` by `height` with
/// `row` bytes a row.
pub(crate) fn luma(bgra: &[u8], width: usize, height: usize, row: usize) -> Vec<u8> {
    let mut grid = Vec::with_capacity(width * height);

    for y in 0..height {
        for x in 0..width {
            let at = y * row + x * 4;
            let luma = match bgra.get(at..at + 4) {
                Some(&[b, g, r, _]) => {
                    (u32::from(b) * 29 + u32::from(g) * 150 + u32::from(r) * 77) >> 8
                }
                _ => 0,
            };
            grid.push(u8::try_from(luma).unwrap_or(u8::MAX));
        }
    }

    grid
}

/// What an accessibility notification says changed.
pub(crate) fn noticed(notification: &str) -> Option<Noticed> {
    Some(match notification {
        "AXFocusedWindowChanged" | "AXMainWindowChanged" | "AXWindowCreated" => Noticed::Window,
        "AXFocusedUIElementChanged" => Noticed::Focus,
        "AXTitleChanged" => Noticed::Title,
        "AXValueChanged" => Noticed::Value,
        "AXLayoutChanged" => Noticed::Layout,
        "AXLoadComplete" => Noticed::Loaded,
        _ => return None,
    })
}

/// The notifications watched on the app in front.
pub(crate) const NOTIFICATIONS: &[&str] = &[
    "AXFocusedWindowChanged",
    "AXMainWindowChanged",
    "AXWindowCreated",
    "AXFocusedUIElementChanged",
    "AXTitleChanged",
    "AXValueChanged",
    "AXLayoutChanged",
    "AXLoadComplete",
];

/// Whether `update` shows something other than `last`, leaving out its
/// count, its table and what was noticed.
pub(crate) fn differs(last: Option<&ScreenUpdate>, update: &ScreenUpdate) -> bool {
    let Some(last) = last else {
        return true;
    };

    last.tree.app != update.tree.app
        || last.tree.window != update.tree.window
        || last.tree.text != update.tree.text
        || last.focused != update.focused
        || last.url != update.url
        || last.loading != update.loading
}

#[cfg(test)]
#[path = "../tests/desktop_watch.rs"]
mod tests;
