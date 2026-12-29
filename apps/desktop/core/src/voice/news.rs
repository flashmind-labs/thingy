//! What live mode hears of a reply as it streams. Telling never waits, so
//! the chat stream is never held up by the reader, and nothing is dropped:
//! text that arrives while the reader is behind joins the text still
//! waiting, so the queue holds no more than the reply itself.

use super::{
    rows::{self, Progress, Row},
    steps,
};
use crate::thingy::{Asking, Failure, Listener};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::Notify;

/// What live mode hears of a run it sent, to read the reply out as it
/// streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunNews {
    /// The run started, with its id, so live mode can cancel it.
    Started(String),
    /// The reply can hold text that another person shared.
    ReadShared,
    /// More of the reply's text, as the model writes it.
    Text(String),
    /// A tool step started.
    Tool(ToolNews),
    /// What a tool step found, for live mode's card.
    Rows(Vec<Row>),
    /// How far the task's checklist got.
    Progress(Progress),
    /// The run waits for the user to allow an action.
    Approval(Asking),
    /// The run, or the stream of it, failed.
    Failed(Failure),
    /// The run finished with this status, such as `completed`, `waiting`
    /// for an approval, or `cancelled`.
    Finished(String),
}

/// A tool step that started: its label, and the connected app it uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolNews {
    pub label: String,
    pub app: Option<String>,
}

#[derive(Default)]
struct Queue {
    news: VecDeque<RunNews>,
    teller_gone: bool,
    hearer_gone: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Notify,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A teller and the hearer it tells.
pub fn channel() -> (Teller, Heard) {
    let shared = Arc::new(Shared::default());
    (Teller(shared.clone()), Heard(shared))
}

/// The chat stream's end.
pub struct Teller(Arc<Shared>);

impl Teller {
    /// Queues `news` without waiting. Text right after text still waiting
    /// is added to it.
    pub fn tell(&self, news: RunNews) {
        {
            let mut queue = self.0.queue();

            if queue.hearer_gone {
                return;
            }

            if let RunNews::Text(more) = &news
                && let Some(RunNews::Text(waiting)) = queue.news.back_mut()
            {
                waiting.push_str(more);
            } else {
                queue.news.push_back(news);
            }
        }
        self.0.ready.notify_one();
    }
}

impl Drop for Teller {
    fn drop(&mut self) {
        self.0.queue().teller_gone = true;
        self.0.ready.notify_one();
    }
}

/// The reader's end.
pub struct Heard(Arc<Shared>);

impl Heard {
    /// The next news, or `None` once the teller is gone and everything it
    /// told was heard. Cancel safe: news is taken only when returned.
    pub async fn recv(&mut self) -> Option<RunNews> {
        loop {
            {
                let mut queue = self.0.queue();

                if let Some(news) = queue.news.pop_front() {
                    return Some(news);
                }

                if queue.teller_gone {
                    return None;
                }
            }
            // A notify sent since the check above left a permit, so this
            // cannot miss it.
            self.0.ready.notified().await;
        }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        let mut queue = self.0.queue();
        queue.hearer_gone = true;
        queue.news.clear();
    }
}

impl Listener for Teller {
    fn started(&self, run_id: &str) {
        self.tell(RunNews::Started(run_id.to_owned()));
    }

    fn read_shared(&self) {
        self.tell(RunNews::ReadShared);
    }

    fn text(&self, delta: &str) {
        self.tell(RunNews::Text(delta.to_owned()));
    }

    fn tool_started(&self, name: &str, description: &str) {
        let step = steps::step(name, description);
        self.tell(RunNews::Tool(ToolNews {
            label: step.label,
            app: step.app,
        }));
    }

    fn tool_result(&self, name: &str, output: &str, success: bool) {
        let found = if success {
            rows::of(name, output)
        } else {
            Vec::new()
        };

        if !found.is_empty() {
            self.tell(RunNews::Rows(found));
        }

        if let Some(progress) = rows::progress_of(name, output) {
            self.tell(RunNews::Progress(progress));
        }
    }

    fn approval(&self, asking: &Asking) {
        self.tell(RunNews::Approval(asking.clone()));
    }

    fn failed(&self, failure: Failure) {
        self.tell(RunNews::Failed(failure));
    }

    fn finished(&self, status: &str) {
        self.tell(RunNews::Finished(status.to_owned()));
    }
}
