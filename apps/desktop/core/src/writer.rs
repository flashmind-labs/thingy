//! Saves state to disk off the threads that change it. The state's owner changes it in memory
//! and asks for a write; one thread, the only one that touches the files, writes it as it is
//! by then. Reading the state never waits for the disk.

use std::{
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
    time::{Duration, Instant},
};

enum Ask {
    Soon,
    /// At once, then say so.
    Now(SyncSender<()>),
}

/// The thread that writes one state, until dropped.
pub struct Writer {
    /// One place: an ask that waits there covers every change made before its turn.
    asks: SyncSender<Ask>,
}

impl Writer {
    /// Runs `write`, which saves the state as it is then, `after` a change, so that a burst of
    /// them is written once.
    pub fn start(after: Duration, mut write: impl FnMut() + Send + 'static) -> Self {
        let (asks, asked) = sync_channel(1);
        thread::spawn(move || {
            while let Ok(ask) = asked.recv() {
                let waiting = match ask {
                    Ask::Soon => settle(&asked, after),
                    Ask::Now(written) => Some(written),
                };
                write();

                if let Some(written) = waiting {
                    let _ = written.send(());
                }
            }
        });
        Self { asks }
    }

    /// Asks for a write without waiting. Call it after the change.
    pub fn soon(&self) {
        // Full means an ask waits already.
        let _ = self.asks.try_send(Ask::Soon);
    }

    /// Returns once every change made so far is written.
    pub fn flush(&self) {
        let (written, done) = sync_channel(1);

        if self.asks.send(Ask::Now(written)).is_ok() {
            let _ = done.recv();
        }
    }
}

/// Lets changes gather for `after`; who asked for a write at once cuts it short.
fn settle(asked: &Receiver<Ask>, after: Duration) -> Option<SyncSender<()>> {
    let until = Instant::now() + after;

    loop {
        match asked.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Ask::Now(written)) => return Some(written),
            Ok(Ask::Soon) if Instant::now() < until => {}
            Ok(Ask::Soon) | Err(_) => return None,
        }
    }
}
