//! The server's browser in the side panel: its pictures come to the window,
//! and what the user does there goes back.

use crate::{
    error::{Result, unknown_op},
    thingy::{Service, Thingy},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{State, async_runtime::JoinHandle, ipc::Channel};
use thingy_proto::{
    BrowserEvent, BrowserField, BrowserInput, BrowserPageAct, GetBrowserField, UseBrowserPage,
    WatchBrowser,
};
use tokio::sync::mpsc;
use uuid::Uuid;

/// What the user does, waiting to go up.
const INPUTS: usize = 1024;

const TOO_OLD: &str = "Your server needs an update to do this in its browser.";
const DID_NOT: &str = "The browser did not do that. Try again.";
const LOST: &str = "The connection to the browser was lost.";

/// What the panel is told.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserView {
    /// `jpeg` is base64; `width` and `height` are the page's own pixels.
    Frame {
        seq: u64,
        jpeg: String,
        width: u32,
        height: u32,
    },
    Page {
        url: String,
    },
    Control {
        user: bool,
    },
    Closed,
    /// It stopped responding, so the server closed it.
    Stuck,
    Unavailable,
    /// What the page asks in a box that blocks it, none once it is gone.
    Dialog {
        message: Option<String>,
    },
    Failed {
        message: String,
    },
}

impl From<BrowserEvent> for BrowserView {
    fn from(event: BrowserEvent) -> Self {
        match event {
            BrowserEvent::Frame { frame } => Self::Frame {
                seq: frame.seq,
                jpeg: STANDARD.encode(frame.jpeg),
                width: frame.width,
                height: frame.height,
            },
            BrowserEvent::Page { url } => Self::Page { url },
            BrowserEvent::Control { user } => Self::Control { user },
            BrowserEvent::Closed {} => Self::Closed,
            BrowserEvent::Stuck {} => Self::Stuck,
            BrowserEvent::Unavailable {} => Self::Unavailable,
            BrowserEvent::Dialog { message } => Self::Dialog { message },
        }
    }
}

/// What the panel sends, as `BrowserInput`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserAct {
    Drawn {
        seq: u64,
    },
    Size {
        width: u32,
        height: u32,
    },
    TakeOver,
    HandBack,
    PointerMove {
        x: f64,
        y: f64,
    },
    PointerDown {
        x: f64,
        y: f64,
        right: bool,
        clicks: u32,
    },
    PointerUp {
        x: f64,
        y: f64,
        right: bool,
        clicks: u32,
    },
    Wheel {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    KeyDown {
        key: String,
        code: String,
        modifiers: u32,
    },
    KeyUp {
        key: String,
        code: String,
        modifiers: u32,
    },
    Text {
        text: String,
    },
    AnswerDialog {
        accept: bool,
    },
}

impl From<BrowserAct> for BrowserInput {
    fn from(act: BrowserAct) -> Self {
        match act {
            BrowserAct::Drawn { seq } => Self::Drawn { seq },
            BrowserAct::Size { width, height } => Self::Size { width, height },
            BrowserAct::TakeOver => Self::TakeOver {},
            BrowserAct::HandBack => Self::HandBack {},
            BrowserAct::PointerMove { x, y } => Self::PointerMove { x, y },
            BrowserAct::PointerDown {
                x,
                y,
                right,
                clicks,
            } => Self::PointerDown {
                x,
                y,
                right,
                clicks,
            },
            BrowserAct::PointerUp {
                x,
                y,
                right,
                clicks,
            } => Self::PointerUp {
                x,
                y,
                right,
                clicks,
            },
            BrowserAct::Wheel { x, y, dx, dy } => Self::Wheel { x, y, dx, dy },
            BrowserAct::KeyDown {
                key,
                code,
                modifiers,
            } => Self::KeyDown {
                key,
                code,
                modifiers,
            },
            BrowserAct::KeyUp {
                key,
                code,
                modifiers,
            } => Self::KeyUp {
                key,
                code,
                modifiers,
            },
            BrowserAct::Text { text } => Self::Text { text },
            BrowserAct::AnswerDialog { accept } => Self::AnswerDialog { accept },
        }
    }
}

/// The panel watching the browser, at most one.
#[derive(Default)]
pub struct BrowserWatch {
    running: Mutex<Option<Running>>,
}

struct Running {
    inputs: mpsc::Sender<BrowserInput>,
    task: JoinHandle<()>,
}

impl BrowserWatch {
    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shows the page of chat `session` into `on_event`, in place of a panel that
/// watched before. A chat not started yet has no id, and no page.
#[tauri::command]
pub fn browser_watch(
    thingy: Service<'_>,
    watch: State<'_, Arc<BrowserWatch>>,
    session: Option<Uuid>,
    on_event: Channel<BrowserView>,
) {
    let thingy = thingy.inner().clone();
    let (inputs, acts) = mpsc::channel(INPUTS);
    let mut running = watch.running();

    if let Some(old) = running.take() {
        old.task.abort();
    }

    let task = tauri::async_runtime::spawn(async move {
        if let Err(message) = show(&thingy, session, acts, &on_event).await {
            // A window that closed hears nothing more.
            let _ = on_event.send(BrowserView::Failed { message });
        }
    });
    *running = Some(Running { inputs, task });
}

/// Sends what the user did. It runs in order with the others, so keys keep theirs.
#[tauri::command]
pub fn browser_input(watch: State<'_, Arc<BrowserWatch>>, act: BrowserAct) {
    if let Some(running) = watch.running().as_ref()
        && let Err(error) = running.inputs.try_send(act.into())
    {
        log::debug!("the browser took no more input: {}", why(&error));
    }
}

/// What the user would type into on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TypesInto {
    Nothing,
    Text,
    Password,
}

impl From<BrowserField> for TypesInto {
    fn from(field: BrowserField) -> Self {
        match field {
            BrowserField::None {} => Self::Nothing,
            BrowserField::Text {} => Self::Text,
            BrowserField::Password {} => Self::Password,
        }
    }
}

/// Asks what the focus is in on the page of chat `session`, so the phone's
/// keyboard opens only for a field.
#[tauri::command]
pub async fn browser_field(thingy: Service<'_>, session: Uuid) -> Result<TypesInto> {
    let field = thingy
        .call(GetBrowserField {
            session_id: session,
        })
        .await?;
    Ok(field.into())
}

/// What the user does with the page as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageAct {
    Reload,
    Reopen,
    Close,
}

impl From<PageAct> for BrowserPageAct {
    fn from(act: PageAct) -> Self {
        match act {
            PageAct::Reload => Self::Reload {},
            PageAct::Reopen => Self::Reopen {},
            PageAct::Close => Self::Close {},
        }
    }
}

/// Reloads, reopens or closes the page of chat `session`, and answers once that is done.
#[tauri::command]
pub async fn browser_page(
    thingy: Service<'_>,
    session: Uuid,
    act: PageAct,
) -> std::result::Result<(), String> {
    let used = UseBrowserPage {
        session_id: session,
        act: act.into(),
    };
    let done: Result<()> = thingy.call(used).await;
    done.map_err(|error| {
        log::warn!("the browser's page did not {act:?}: {error}");
        if unknown_op(&error) { TOO_OLD } else { DID_NOT }.to_owned()
    })
}

/// What went wrong, without the input, which may be a password.
fn why(error: &mpsc::error::TrySendError<BrowserInput>) -> &'static str {
    match error {
        mpsc::error::TrySendError::Full(_) => "too much waits",
        mpsc::error::TrySendError::Closed(_) => "it ended",
    }
}

/// Stops showing the browser, which gives it back to the assistant.
#[tauri::command]
pub fn browser_unwatch(watch: State<'_, Arc<BrowserWatch>>) {
    if let Some(running) = watch.running().take() {
        running.task.abort();
    }
}

async fn show(
    thingy: &Arc<Thingy>,
    session_id: Option<Uuid>,
    mut acts: mpsc::Receiver<BrowserInput>,
    on_event: &Channel<BrowserView>,
) -> std::result::Result<(), String> {
    let opened: Result<_> = thingy
        .duplex(WatchBrowser {
            session_id,
            stuck: true,
            dialogs: true,
        })
        .await;
    let (mut uplink, mut events) = opened.map_err(|error| {
        log::warn!("the browser did not show: {error}");
        if unknown_op(&error) { TOO_OLD } else { LOST }.to_owned()
    })?;

    loop {
        tokio::select! {
            event = events.next() => match event {
                Ok(Some(event)) => {
                    if on_event.send(event.into()).is_err() {
                        return Ok(());
                    }
                }
                Ok(None) => return Ok(()),
                Err(error) => {
                    log::warn!("the browser's pictures ended: {error:#}");
                    return Err(LOST.to_owned());
                }
            },
            act = acts.recv() => {
                let Some(act) = act else {
                    return Ok(());
                };

                if uplink.send(&act).await.is_err() {
                    return Err(LOST.to_owned());
                }
            }
        }
    }
}
