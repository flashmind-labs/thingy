//! Watching the screen in live mode: while live mode is on, the app tells
//! its server what the screen shows each time it changes, on a stream of
//! its own (`thingy_proto::desktop::Push`). Accessibility notifications and
//! a look at the pixels a few times a second say when to look again;
//! looks are coalesced to at most one per `PUSH_GAP`, and only a screen
//! that differs from the last one sent goes out. A screen whose pixels
//! changed carries a picture of them (`Frame`), taken with its elements.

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
use thingy_proto::desktop::{Held, Noticed, Push, ScreenUpdate, write_frame};
use tokio::sync::watch;

/// The shortest time between two looks, so at most four a second.
pub(crate) const PUSH_GAP: Duration = Duration::from_millis(250);
/// How often the pixels are looked at.
pub(crate) const FRAME_EVERY: Duration = Duration::from_millis(250);
/// Elements a pushed screen lists, as the planner reads them.
const MAX_ELEMENTS: u32 = 150;
/// The longer side of a pushed picture, in pixels.
pub(crate) const FRAME_SIDE: u32 = 1280;
/// The grid the pixels are sampled on, and how much a sample must move to
/// count as a change. A coarser grid misses a word typed.
pub(crate) const GRID: (usize, usize) = (256, 160);
const PIXEL_STEP: u8 = 6;
/// The pause before pushing again after a stream failed.
const RETRY_PAUSE: Duration = Duration::from_secs(2);

/// Pushes the screen on `connection` whenever `live` is on, until the
/// connection closes, with what `held` says holds the next action. Never
/// returns otherwise.
pub(crate) async fn push(
    connection: &Connection,
    mut live: watch::Receiver<bool>,
    held: watch::Receiver<Option<Held>>,
) {
    loop {
        if live.wait_for(|on| *on).await.is_err() {
            return std::future::pending().await;
        }

        match push_while_live(connection, &mut live, held.clone()).await {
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
    held: watch::Receiver<Option<Held>>,
) -> anyhow::Result<u64> {
    let mut send = connection.open_uni().await?;
    let stop = Arc::new(AtomicBool::new(false));
    let _stop = StopOnDrop(stop.clone());
    let (newest, mut updates) = watch::channel::<Option<ScreenUpdate>>(None);
    tokio::task::spawn_blocking(move || {
        hands::watch(MAX_ELEMENTS, &stop, &|| *held.borrow(), &mut |update| {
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

/// Tells a changed frame from the last one that counted: samples of a
/// luma grid moving by more than `PIXEL_STEP`, over more than a blinking
/// caret covers. The baseline only moves on a change, so small changes add
/// up.
#[derive(Debug)]
pub(crate) struct FrameGate {
    /// Samples a row of the grid.
    width: usize,
    base: Option<Vec<u8>>,
}

/// A change narrower than this many samples and smaller than `BIG_CHANGE`
/// is a caret blinking or a character typed, which accessibility reports.
const NARROW: usize = 3;
const BIG_CHANGE: usize = 12;

impl FrameGate {
    pub(crate) fn new(width: usize) -> Self {
        Self { width, base: None }
    }

    /// Whether `grid` differs from the baseline; the first grid counts as
    /// no change.
    pub(crate) fn changed(&mut self, grid: Vec<u8>) -> bool {
        let changed = match &self.base {
            None => {
                self.base = Some(grid);
                return false;
            }
            Some(base) if base.len() != grid.len() => true,
            Some(base) => {
                let moved = base
                    .iter()
                    .zip(&grid)
                    .enumerate()
                    .filter(|(_, (a, b))| a.abs_diff(**b) > PIXEL_STEP)
                    .map(|(at, _)| at % self.width.max(1));
                let (mut count, mut left, mut right) = (0, usize::MAX, 0);

                for column in moved {
                    count += 1;
                    left = left.min(column);
                    right = right.max(column);
                }

                count >= BIG_CHANGE || (count > 0 && right - left + 1 >= NARROW)
            }
        };

        if changed {
            self.base = Some(grid);
        }

        changed
    }
}

/// A BGRA image, `width` by `height` with `row` bytes a row, as a luma grid
/// of `grid` samples: each the mean luma of the pixels in its cell.
pub(crate) fn sample(
    bgra: &[u8],
    width: usize,
    height: usize,
    row: usize,
    grid: (usize, usize),
) -> Vec<u8> {
    let (columns, rows) = grid;
    let mut sums = vec![(0u32, 0u32); columns * rows];

    if width == 0 || height == 0 || columns == 0 || rows == 0 {
        return vec![0; columns * rows];
    }

    for y in 0..height {
        let cell_row = y * rows / height;

        for x in 0..width {
            let at = y * row + x * 4;
            let luma = match bgra.get(at..at + 4) {
                Some(&[b, g, r, _]) => {
                    (u32::from(b) * 29 + u32::from(g) * 150 + u32::from(r) * 77) >> 8
                }
                _ => 0,
            };
            let cell = &mut sums[cell_row * columns + x * columns / width];
            cell.0 += luma;
            cell.1 += 1;
        }
    }

    sums.into_iter()
        .map(|(sum, count)| u8::try_from(sum / count.max(1)).unwrap_or(u8::MAX))
        .collect()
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
        || last.held != update.held
}

#[cfg(test)]
#[path = "../tests/desktop_watch.rs"]
mod tests;
