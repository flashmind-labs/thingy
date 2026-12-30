//! A value read from elsewhere and kept for a while.

use crate::lock;
use futures::FutureExt;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::OnceCell;

/// Keeps the last value read. Those who ask while it is read again share that read, also when
/// it fails, and no lock is held meanwhile.
pub(crate) struct Cached<T>(Mutex<State<T>>);

struct State<T> {
    kept: Option<Kept<T>>,
    /// The read under way, gone after [`Cached::clear`] and [`Cached::set`], so what it gives
    /// is not kept after them.
    reading: Option<Arc<OnceCell<Option<T>>>>,
}

struct Kept<T> {
    at: Instant,
    value: T,
}

impl<T> Default for Cached<T> {
    fn default() -> Self {
        Self(Mutex::new(State {
            kept: None,
            reading: None,
        }))
    }
}

impl<T: Clone> Cached<T> {
    /// The value kept if it is younger than `lasts`, else what `read` gives. When that is `None`,
    /// the old value stays and is returned.
    pub(crate) async fn get(
        &self,
        lasts: Duration,
        read: impl Future<Output = Option<T>> + Send,
    ) -> Option<T> {
        // Boxed, as some are too large to pass around on the stack.
        let read = read.boxed();
        let reading = {
            let mut state = lock(&self.0);

            if let Some(kept) = &state.kept
                && kept.at.elapsed() < lasts
            {
                return Some(kept.value.clone());
            }

            state.reading.get_or_insert_default().clone()
        };
        let value = reading.get_or_init(|| read).await.clone();
        let mut state = lock(&self.0);

        // The first of those who shared it keeps it.
        if state
            .reading
            .as_ref()
            .is_some_and(|now| Arc::ptr_eq(now, &reading))
        {
            state.reading = None;

            if let Some(value) = value.clone() {
                state.kept = Some(Kept {
                    at: Instant::now(),
                    value,
                });
            }
        }

        value.or_else(|| state.kept.as_ref().map(|kept| kept.value.clone()))
    }

    /// The last value read, however old.
    pub(crate) fn last(&self) -> Option<T> {
        lock(&self.0).kept.as_ref().map(|kept| kept.value.clone())
    }

    pub(crate) fn clear(&self) {
        self.replace(None);
    }

    /// Keeps `value` as if it was just read.
    pub(crate) fn set(&self, value: T) {
        self.replace(Some(Kept {
            at: Instant::now(),
            value,
        }));
    }

    fn replace(&self, kept: Option<Kept<T>>) {
        *lock(&self.0) = State {
            kept,
            reading: None,
        };
    }
}
