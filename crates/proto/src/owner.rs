//! State that takes slow work to use, without a lock held while that work runs.

use futures::{FutureExt, future::BoxFuture};
use std::{
    panic::{AssertUnwindSafe, resume_unwind},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};
use tokio::sync::{OnceCell, mpsc, oneshot};

/// Jobs that wait for the ones before them. Who adds one more waits too.
const QUEUE: usize = 16;

type Job<S> = Box<dyn for<'a> FnOnce(&'a mut S) -> BoxFuture<'a, ()> + Send>;

/// State of one task, which runs the jobs others send it one at a time, in order. The task
/// starts with the first job and ends, dropping the state, when this is dropped.
///
/// A job runs in that task, so it sees no task-local of who sent it, and it must not wait for
/// another job of the same owner.
pub struct Owner<S> {
    jobs: OnceLock<mpsc::Sender<Job<S>>>,
}

impl<S> Owner<S> {
    pub const fn new() -> Self {
        Self {
            jobs: OnceLock::new(),
        }
    }
}

impl<S> Default for Owner<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Default + Send + 'static> Owner<S> {
    /// What `job` gives, once the jobs before it are done. Dropping this future drops the job
    /// where it is. A job that panics does so here, and the next ones still run.
    pub async fn run<T, F>(&self, job: F) -> T
    where
        T: Send + 'static,
        F: for<'a> FnOnce(&'a mut S) -> BoxFuture<'a, T> + Send + 'static,
    {
        let (mut answer, answered) = oneshot::channel();
        let job: Job<S> = Box::new(move |state| {
            async move {
                tokio::select! {
                    biased;
                    () = answer.closed() => {}
                    done = AssertUnwindSafe(job(state)).catch_unwind() => {
                        // Nobody waits for it any more.
                        let _ = answer.send(done);
                    }
                }
            }
            .boxed()
        });

        if self.jobs.get_or_init(start).send(job).await.is_ok()
            && let Ok(done) = answered.await
        {
            return done.unwrap_or_else(|panic| resume_unwind(panic));
        }

        // The task ends before this owner only when the runtime does, and all of its tasks with it.
        std::future::pending().await
    }
}

fn start<S: Default + Send + 'static>() -> mpsc::Sender<Job<S>> {
    let (jobs, mut queue) = mpsc::channel::<Job<S>>(QUEUE);
    tokio::spawn(async move {
        let mut state = S::default();

        while let Some(job) = queue.recv().await {
            job(&mut state).await;
        }
    });
    jobs
}

/// A value that takes a while to make, made when first needed. One caller makes it and those
/// who ask meanwhile get the same one; when that fails, the next of them tries.
pub struct Made<T>(Mutex<Arc<OnceCell<T>>>);

impl<T> Default for Made<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> Made<T> {
    fn cell(&self) -> MutexGuard<'_, Arc<OnceCell<T>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The value, from `make` when there is none.
    pub async fn get_or_make<E>(
        &self,
        make: impl Future<Output = Result<T, E>> + Send,
    ) -> Result<T, E> {
        // Boxed, as one that connects is too large to pass around on the stack.
        let make = make.boxed();
        let cell = self.cell().clone();
        cell.get_or_try_init(|| make).await.cloned()
    }

    /// The value there is, or the one being made now.
    pub async fn get(&self) -> Option<T> {
        self.get_or_make(async { Err(()) }).await.ok()
    }

    /// The value `make` gives in place of the one there is. Who asks meanwhile waits for it, and
    /// makes their own when it fails.
    pub async fn replace<E>(
        &self,
        make: impl Future<Output = Result<T, E>> + Send,
    ) -> Result<T, E> {
        *self.cell() = Arc::default();
        self.get_or_make(make).await
    }

    /// Forgets the value if it is `stale`; one being made stays.
    pub fn forget_if(&self, stale: impl FnOnce(&T) -> bool) {
        let mut cell = self.cell();

        if cell.get().is_some_and(stale) {
            *cell = Arc::default();
        }
    }

    /// Takes the value out, if it is made.
    pub fn take(&self) -> Option<T> {
        let mut cell = self.cell();
        let value = cell.get().cloned()?;
        *cell = Arc::default();
        Some(value)
    }
}
