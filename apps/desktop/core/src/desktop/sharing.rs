//! Sharing the screen in live mode: while it is on, the app looks at the
//! screen twice a second and keeps the newest few pictures that differ, in
//! memory only. A question takes them along (`thingy_proto::ChatLive`);
//! and it looks once more as one is asked, so the last picture is the screen
//! then. Nothing goes out before. Needs Screen Recording and nothing else.

use super::watch::{FrameGate, GRID};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use thingy_proto::{LiveFrame, MAX_LIVE_FRAMES};
use tokio::{sync::watch, time::timeout};

/// How often the screen is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// The longer side of a picture, in pixels.
#[cfg(target_os = "macos")]
const SIDE: u32 = 1536;
/// How long a question waits for its picture.
const PICTURE_WAIT: Duration = Duration::from_secs(3);

/// Why the screen cannot be shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ShareError {
    #[error("Allow Screen Recording for Thingy in System Settings, Privacy & Security.")]
    NotAllowed,
    #[error("Live mode cannot see the screen on this system yet.")]
    Unsupported,
}

/// A picture kept, and since when it showed.
#[derive(Debug)]
struct Kept {
    jpeg: Vec<u8>,
    since: Instant,
}

/// The newest pictures that differ.
#[derive(Debug)]
struct Recent {
    gate: FrameGate,
    kept: VecDeque<Kept>,
    /// When the screen was last looked at for a question.
    looked: Option<Instant>,
}

impl Default for Recent {
    fn default() -> Self {
        Self {
            gate: FrameGate::new(GRID.0),
            kept: VecDeque::new(),
            looked: None,
        }
    }
}

impl Recent {
    /// Whether the screen, sampled as `grid`, differs from the last picture.
    fn changed(&mut self, grid: Vec<u8>) -> bool {
        self.gate.changed(grid) || self.kept.is_empty()
    }

    fn keep(&mut self, jpeg: Vec<u8>, now: Instant) {
        if self.kept.len() == MAX_LIVE_FRAMES {
            self.kept.pop_front();
        }

        self.kept.push_back(Kept { jpeg, since: now });
    }

    /// The screen is still as the last picture kept but for something small:
    /// `jpeg` shows that too.
    fn touch_up(&mut self, jpeg: Vec<u8>) {
        if let Some(last) = self.kept.back_mut() {
            last.jpeg = jpeg;
        }
    }

    /// Whether the screen was looked at for a question asked at `asked`.
    fn looked_since(&self, asked: Instant) -> bool {
        self.looked.is_some_and(|looked| looked >= asked)
    }

    /// The picture of the last change was not made: the next look counts as
    /// one, so an old picture does not pass for the screen now.
    fn missed(&mut self) {
        self.gate = FrameGate::new(GRID.0);
        self.kept.clear();
    }

    /// The pictures for a question asked at `now`, oldest first. The last
    /// one still shows; each other one did until the next took its place.
    fn frames(&self, now: Instant) -> Vec<LiveFrame> {
        let ends = self.kept.iter().skip(1).map(|next| Some(next.since));
        self.kept
            .iter()
            .zip(ends.chain([None]))
            .map(|(kept, end)| LiveFrame {
                jpeg: kept.jpeg.clone(),
                age_ms: end.map_or(0, |end| {
                    u32::try_from(now.saturating_duration_since(end).as_millis())
                        .unwrap_or(u32::MAX)
                }),
            })
            .collect()
    }
}

/// The pictures of a screen being shared.
#[derive(Debug, Clone)]
pub struct Pictures {
    recent: watch::Receiver<Recent>,
    /// Asks for a look now.
    look: mpsc::Sender<()>,
}

impl Pictures {
    /// The newest pictures, the last one taken now. Empty when the screen
    /// could not be read.
    pub async fn now(&self) -> Vec<LiveFrame> {
        let asked = Instant::now();
        let mut recent = self.recent.clone();

        if self.look.send(()).is_err() {
            return Vec::new();
        }

        match timeout(
            PICTURE_WAIT,
            recent.wait_for(|recent| recent.looked_since(asked)),
        )
        .await
        {
            Ok(Ok(recent)) => recent.frames(Instant::now()),
            Ok(Err(_)) | Err(_) => Vec::new(),
        }
    }
}

/// The screen being shared, until this is dropped.
#[derive(Debug)]
pub struct Sharing {
    pictures: Pictures,
    stop: Arc<AtomicBool>,
}

impl Sharing {
    /// Starts looking at the screen, asking macOS for leave the first time.
    pub fn start() -> Result<Self, ShareError> {
        #[cfg(target_os = "macos")]
        {
            if !super::mac::may_record_screen() {
                return Err(ShareError::NotAllowed);
            }

            let (tell, recent) = watch::channel(Recent::default());
            let (look, asked) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            std::thread::Builder::new()
                .name("live-screen".into())
                .spawn(move || watch_screen(&tell, &asked, &stopped))
                .map_err(|e| {
                    log::warn!("starting to look at the screen: {e}");
                    ShareError::Unsupported
                })?;
            Ok(Self {
                pictures: Pictures { recent, look },
                stop,
            })
        }
        #[cfg(not(target_os = "macos"))]
        Err(ShareError::Unsupported)
    }

    pub fn pictures(&self) -> Pictures {
        self.pictures.clone()
    }
}

impl Drop for Sharing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Looks at the screen until `stop`, keeping what changed, and at once for
/// each question in `asked`. Blocks.
#[cfg(target_os = "macos")]
fn watch_screen(tell: &watch::Sender<Recent>, asked: &mpsc::Receiver<()>, stop: &AtomicBool) {
    let mut told = false;
    let mut for_question = false;
    log::info!("live mode looks at the screen");

    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();

        if let Err(reason) = look_once(tell, started, for_question) {
            tell.send_modify(Recent::missed);

            if !told {
                told = true;
                log::warn!("live mode could not read the screen: {reason}");
            }
        }

        if for_question {
            tell.send_modify(|recent| recent.looked = Some(started));
        }

        let wait = LOOK_EVERY.saturating_sub(started.elapsed());
        for_question = asked.recv_timeout(wait).is_ok();
    }

    log::info!("live mode no longer looks at the screen");
}

/// Keeps a picture of the screen when it changed, or, `for_question`, one of
/// what it shows now either way.
#[cfg(target_os = "macos")]
fn look_once(tell: &watch::Sender<Recent>, now: Instant, for_question: bool) -> Result<(), String> {
    let shot = super::mac::frame_shot(SIDE)?;
    let grid = shot.grid(GRID)?;
    let mut changed = false;
    tell.send_if_modified(|recent| {
        changed = recent.changed(grid);
        false
    });

    if changed || for_question {
        let jpeg = shot.private_jpeg()?;
        tell.send_modify(|recent| match changed {
            true => recent.keep(jpeg, now),
            false => recent.touch_up(jpeg),
        });
    }

    Ok(())
}

#[cfg(test)]
#[path = "../tests/desktop_sharing.rs"]
mod tests;
