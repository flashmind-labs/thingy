//! The system notification for a reply that finished while its chat was not
//! on screen. The windows report it: the server sends no notice for a run the
//! user started.

use super::{notify, route};
use crate::{error::Result, thingy::Service};
use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};
use tauri::{AppHandle, State};
use thingy_proto::Notice;
use uuid::Uuid;

/// Runs remembered in `Told`. Windows report one run within moments.
const REMEMBERED: usize = 32;

/// The runs already notified about, oldest first: every window that follows a
/// run reports its end.
#[derive(Default)]
pub(crate) struct Told(Mutex<VecDeque<String>>);

impl Told {
    /// Notes `run_id`; false when it was noted before.
    fn first(&self, run_id: String) -> bool {
        let mut runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);

        if runs.contains(&run_id) {
            return false;
        }

        if runs.len() == REMEMBERED {
            runs.pop_front();
        }

        runs.push_back(run_id);
        true
    }
}

/// Shows that the reply of run `run_id` in chat `session` is ready, with `body`
/// as its text, unless the chat is on screen.
#[tauri::command]
pub async fn reply_ready(
    app: AppHandle,
    thingy: Service<'_>,
    told: State<'_, Told>,
    session: Uuid,
    run_id: String,
    title: String,
    body: String,
) -> Result<()> {
    let session_id = session.to_string();

    if route::chat_on_screen(&app, &thingy, &session_id) || !told.first(run_id) {
        return Ok(());
    }

    let notice = Notice {
        title,
        body,
        session_id,
        app: None,
        approval: None,
        changed: false,
        group: false,
        waiting: false,
    };
    notify::notice(&app, &notice);
    Ok(())
}
