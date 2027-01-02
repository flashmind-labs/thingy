//! Commands on this computer that outlived their request, for
//! `Request::AwaitCommand`: each under a number until it ends.

use std::{
    collections::HashMap,
    io,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use thingy_proto::desktop::Reply;
use thingy_terminal::Lifeline;
use tokio::{sync::watch, time::timeout};

/// How long a command's pipe may stay open after it ended before something
/// it started counts as still running.
const END_GRACE: Duration = Duration::from_millis(200);
/// The most commands watched at once.
const MAX_KEPT: usize = 64;

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Kept {
    next: u32,
    /// Each command still running; its channel closes when it ends.
    running: HashMap<u32, watch::Receiver<()>>,
}

/// The number to wait for `lifeline` by, when something still holds it.
pub(super) async fn keep(lifeline: io::Result<Lifeline>) -> Option<u32> {
    let mut lifeline = lifeline
        .inspect_err(|e| log::warn!("a command cannot be watched: {e}"))
        .ok()?;

    if timeout(END_GRACE, lifeline.released()).await.is_ok() {
        return None;
    }

    let mut kept = lock();

    if kept.running.len() >= MAX_KEPT {
        log::warn!("too many commands still run: one is not watched");
        return None;
    }

    kept.next = kept.next.wrapping_add(1);
    let number = kept.next;
    let (running, ended) = watch::channel(());
    kept.running.insert(number, ended);

    tokio::spawn(async move {
        lifeline.released().await;
        lock().running.remove(&number);
        drop(running);
    });

    Some(number)
}

/// Answers once everything behind `watch` has ended.
pub(super) async fn wait(watch: u32) -> Reply {
    let ended = lock().running.get(&watch).cloned();

    if let Some(mut ended) = ended {
        // Nothing is sent: this returns when the sender is gone.
        while ended.changed().await.is_ok() {}
    }

    Reply::Done {
        detail: "The command ended.".to_owned(),
    }
}

fn lock() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}
