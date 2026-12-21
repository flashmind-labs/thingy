//! The questions background sub-agents ask through notices, answered at the
//! end of their chat (`thingy_desktop_core::notices::work`).

use super::notify;
use crate::{
    error::Result,
    thingy::{Decision, Service},
    voice::Voice,
};
use std::sync::Arc;
use tauri::{AppHandle, State};
pub(crate) use thingy_desktop_core::notices::work::{Resolved, WorkAnswer, WorkQuestion, answer};

#[tauri::command]
pub async fn answer_work(
    app: AppHandle,
    thingy: Service<'_>,
    voice: State<'_, Arc<Voice>>,
    session: String,
    query_id: String,
    decision: Decision,
) -> Result<WorkAnswer> {
    let answered = answer(&thingy, &session, query_id.clone(), decision).await?;
    notify::dismiss_session(&app, &session);
    // Live mode's orb drops its card, however it was answered.
    voice.withdrawn(&query_id);
    Ok(answered)
}
