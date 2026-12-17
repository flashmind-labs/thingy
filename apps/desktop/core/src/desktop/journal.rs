//! What the assistant did on the Mac that can be taken back, task by task,
//! so "undo all of that" rewinds the last task step by step: a page it
//! opened closes, text it typed is undone in its app, a window it moved goes
//! back, an app it quit opens again, and the app that was in front comes
//! back. A task runs from `Begin` to `End`; an instant command is a task of
//! its own. Each rewind takes back one task, newest first, so saying it
//! again goes further back. Adapted from Benson's ActionJournal (MIT); see
//! THIRD_PARTY_NOTICES.

use super::hands::{self, Handled, Hands, Rect};
use std::sync::{Mutex, MutexGuard, PoisonError};
use thingy_proto::desktop::{Reply, Request};

/// A step that can be taken back.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// The app in front when the task began.
    WasInFront { pid: i32 },
    /// A web page opened in a new or blank tab, not one brought forward.
    OpenedPage { url: String },
    /// Text typed into app `pid`.
    Typed { pid: i32, chars: usize },
    /// App `pid`'s front window moved from `frame`.
    Moved { pid: i32, frame: Rect },
    /// An app quit, by the name it opens with.
    Quit { app: String },
}

/// One step of a rewind, in the order to run them.
#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    ClosePage {
        url: String,
    },
    /// Command-Z in app `pid`.
    UndoTyping {
        pid: i32,
    },
    MoveBack {
        pid: i32,
        frame: Rect,
    },
    Reopen {
        app: String,
    },
    /// Brings app `pid` back to the front, last.
    BringBack {
        pid: i32,
    },
}

impl Undo {
    /// The step in a few words, for the user.
    pub fn label(&self) -> &'static str {
        match self {
            Self::ClosePage { .. } => "closed a page",
            Self::UndoTyping { .. } => "undid typing",
            Self::MoveBack { .. } => "moved a window back",
            Self::Reopen { .. } => "reopened an app",
            Self::BringBack { .. } => "brought back the app in front",
        }
    }
}

/// The tasks done so far, oldest first, and the one going on.
#[derive(Debug, Default)]
pub struct Journal {
    tasks: Vec<Vec<Entry>>,
    open: Option<Vec<Entry>>,
}

impl Journal {
    /// A task begins, with app `front` in front.
    pub fn begin(&mut self, front: Option<i32>) {
        self.end();
        self.open = Some(
            front
                .map(|pid| Entry::WasInFront { pid })
                .into_iter()
                .collect(),
        );
    }

    /// Notes `entry` in the task going on, or as a task of its own.
    pub fn record(&mut self, entry: Entry) {
        match self.open.as_mut() {
            Some(open) => open.push(entry),
            None => self.keep(vec![entry]),
        }
    }

    /// The task going on ends.
    pub fn end(&mut self) {
        if let Some(task) = self.open.take() {
            self.keep(task);
        }
    }

    /// Takes back the last task that changed something: the steps to run,
    /// newest first, with the app that was in front brought back last.
    /// Empty when nothing is left to take back.
    pub fn rewind(&mut self) -> Vec<Undo> {
        self.end();
        let Some(task) = self.tasks.pop() else {
            return Vec::new();
        };
        let mut steps = Vec::new();
        let mut front = None;

        for entry in task.into_iter().rev() {
            steps.push(match entry {
                Entry::WasInFront { pid } => {
                    front = Some(pid);
                    continue;
                }
                Entry::OpenedPage { url } => Undo::ClosePage { url },
                Entry::Typed { pid, .. } => Undo::UndoTyping { pid },
                Entry::Moved { pid, frame } => Undo::MoveBack { pid, frame },
                Entry::Quit { app } => Undo::Reopen { app },
            });
        }

        steps.extend(front.map(|pid| Undo::BringBack { pid }));
        steps
    }

    /// Keeps `task` when it did something that can be taken back.
    fn keep(&mut self, task: Vec<Entry>) {
        if task
            .iter()
            .any(|entry| !matches!(entry, Entry::WasInFront { .. }))
        {
            self.tasks.push(task);
        }
    }
}

/// What `request`, answered `reply` with app `front` in front, did that can
/// be taken back.
pub fn entry(request: &Request, reply: &Reply, front: Option<i32>) -> Option<Entry> {
    let Reply::Done { detail } = reply else {
        return match (request, reply) {
            (Request::Act { action, .. }, Reply::Acted(acted)) => entry(
                action,
                &Reply::Done {
                    detail: acted.detail.clone(),
                },
                front,
            ),
            _ => None,
        };
    };

    match request {
        Request::Act { action, .. } => entry(action, reply, front),
        // A page brought forward was there already.
        Request::Open { target } if target.starts_with("http") && detail.starts_with("Opened") => {
            Some(Entry::OpenedPage {
                url: target.clone(),
            })
        }
        Request::Type { text } => Some(Entry::Typed {
            pid: front?,
            chars: text.chars().count(),
        }),
        _ => None,
    }
}

/// Runs `request` on `hands`, noting in the journal what can be taken back.
pub fn handle(hands: &mut dyn Hands, request: Request) -> Handled {
    let noted = matches!(
        request,
        Request::Open { .. } | Request::Type { .. } | Request::Act { .. }
    )
    .then(|| request.clone());
    let handled = hands.handle(request);

    // Typing brings the field's app to the front first: that one, after.
    if let Some(entry) = noted.and_then(|asked| entry(&asked, &handled.reply, hands::front_pid())) {
        journal().record(entry);
    }

    handled
}

/// This app's journal.
pub fn journal() -> MutexGuard<'static, Journal> {
    static JOURNAL: Mutex<Journal> = Mutex::new(Journal {
        tasks: Vec::new(),
        open: None,
    });
    JOURNAL.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "../tests/desktop_journal.rs"]
mod tests;
