//! Where a run goes in this app: the bar's channel, and what live mode hears
//! of a run it reads out (`RunNews`).

use crate::voice::{
    news::Teller,
    rows::{self, Progress, Row},
    steps,
};
use tauri::ipc::Channel;
use thingy_desktop_core::thingy::{Asking, BarEvent, Failure, Listener, RunSink};

/// What live mode hears of a run it sent, to read the reply out as it
/// streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunNews {
    /// The run started, with its id, so live mode can cancel it.
    Started(String),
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

/// The run streamed into the bar's `channel`, and told to `news` too when
/// live mode reads it out. It stops once the bar is gone.
pub fn to_bar(channel: Channel<BarEvent>, news: Option<&Teller>) -> RunSink<'_> {
    RunSink::new(move |event| channel.send(event).is_ok())
        .heard_by(news.map(|news| news as &dyn Listener))
}

impl Listener for Teller {
    fn started(&self, run_id: &str) {
        self.tell(RunNews::Started(run_id.to_owned()));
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
