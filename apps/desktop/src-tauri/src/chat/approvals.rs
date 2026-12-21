//! Answering an approval a chat's turn waits on, from the bar, the orb, the
//! command center or a notification, and following the run it resumes.

use crate::{
    error::{DesktopError, Result},
    thingy::{BarEvent, Decision, Failure, RunNews, Service, Thingy, to_bar},
    voice::{Answered, Voice},
};
use secrecy::SecretString;
use serde::Serialize;
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Emitter, Manager, ipc::Channel};
use thingy_desktop_core::chat::{email::EmailView, files};
use thingy_proto::{
    ChoiceAnswer, CommandSession, EmailAttachment, EmailRef, GetEmailAttachment, ReadEmail,
};

/// One email an approval card names, read whole and cleaned for the reader.
/// Cleaning a long HTML email is slow work, so it runs off the async workers.
#[tauri::command]
pub async fn read_email(thingy: Service<'_>, email: EmailRef) -> Result<EmailView> {
    let read = thingy.call(ReadEmail { email }).await?;
    Ok(
        tauri::async_runtime::spawn_blocking(move || EmailView::from(read))
            .await
            .map_err(anyhow::Error::from)?,
    )
}

/// Downloads one file of an email the reader shows and saves it to
/// Downloads, under a name not taken there yet; returns where it went.
#[tauri::command]
pub async fn save_email_attachment(
    app: AppHandle,
    thingy: Service<'_>,
    email: EmailRef,
    file: EmailAttachment,
) -> Result<PathBuf> {
    let attachment = file
        .id
        .ok_or_else(|| DesktopError::BadRequest("This file cannot be downloaded".into()))?;
    let got = thingy
        .call(GetEmailAttachment {
            email,
            attachment,
            name: file.name,
        })
        .await?;
    let downloads = app.path().download_dir().map_err(anyhow::Error::from)?;
    let mime = got.mime.or(file.mime);
    tauri::async_runtime::spawn_blocking(move || {
        files::save_download(&downloads, &got.name, mime.as_deref(), &got.data)
    })
    .await
    .map_err(anyhow::Error::from)?
}

/// An approval card that was answered, for every webview to drop.
#[derive(Debug, Clone, Serialize)]
struct ApprovalAnswered {
    session: String,
    query_id: String,
}

/// An answer to an approval a chat's turn waits on.
pub(crate) struct ChatAnswer {
    pub(crate) session: String,
    pub(crate) query_id: String,
    pub(crate) decision: Decision,
}

/// Answers an approval card and streams the run it resumes into `on_event`.
#[tauri::command]
pub async fn answer_approval(
    app: AppHandle,
    session: String,
    query_id: String,
    decision: Decision,
    on_event: Channel<BarEvent>,
) -> Result<()> {
    let answer = ChatAnswer {
        session,
        query_id,
        decision,
    };
    answer_chat(&app, answer, Some(on_event)).await
}

/// Answers secret card `query_id` of run `run_id` for command session
/// `session`, such as `mac-3`: `None` cancels it. The secret is wrapped at
/// once and never logged or put in an error. Returns whether the run was
/// still waiting.
#[tauri::command]
pub async fn answer_secret(
    thingy: Service<'_>,
    run_id: String,
    query_id: String,
    session: String,
    secret: Option<String>,
) -> Result<bool> {
    let secret = secret.map(SecretString::from);
    let session: CommandSession = session.parse().map_err(DesktopError::BadRequest)?;

    thingy
        .answer_secret(run_id, query_id, session, secret)
        .await
}

/// Answers choice card `query_id` of run `run_id` with the options at
/// `picked`, or with `typed` words when `picked` is `None`. Returns whether
/// the run was still waiting.
#[tauri::command]
pub async fn answer_choice(
    thingy: Service<'_>,
    run_id: String,
    query_id: String,
    picked: Option<Vec<u32>>,
    typed: Option<String>,
) -> Result<bool> {
    let answer = match (picked, typed) {
        (Some(options), _) => ChoiceAnswer::Picked { options },
        (None, Some(text)) => ChoiceAnswer::Typed { text },
        (None, None) => return Err(DesktopError::BadRequest("No answer".to_owned())),
    };

    thingy.answer_choice(run_id, query_id, answer).await
}

/// Answers a call of an agent a running turn spawned. The turn goes on, so
/// there is no run to follow: the bar is following it already.
#[tauri::command]
pub async fn answer_agent_approval(
    app: AppHandle,
    session: String,
    query_id: String,
    decision: Decision,
) -> Result<()> {
    let thingy = app.state::<Arc<Thingy>>().inner().clone();
    thingy.approve(&session, query_id.clone(), decision).await?;
    crate::notices::notify::dismiss_session(&app, &session);

    if let Err(e) = app.emit("approval-answered", ApprovalAnswered { session, query_id }) {
        log::warn!("telling the windows an approval was answered: {e}");
    }

    Ok(())
}

/// Answers an approval a turn waits on and streams the run it resumes into
/// `on_event`. Without one, from a notification, the run is followed only
/// when live mode reads it out; the bar follows it on `approval-answered`.
pub(crate) async fn answer_chat(
    app: &AppHandle,
    answer: ChatAnswer,
    on_event: Option<Channel<BarEvent>>,
) -> Result<()> {
    let ChatAnswer {
        session,
        query_id,
        decision,
    } = answer;
    let thingy = app.state::<Arc<Thingy>>().inner().clone();
    let voice = app.state::<Arc<Voice>>().inner().clone();
    let run = thingy.approve(&session, query_id.clone(), decision).await?;
    crate::notices::notify::dismiss_session(app, &session);
    let answered = ApprovalAnswered {
        session: session.clone(),
        query_id: query_id.clone(),
    };
    // Whichever of the bar and the orb answered, the other drops its card,
    // and live mode reads the rest of the reply out when it waits on it.
    let news = voice.answered(Answered {
        session,
        query_id,
        run: run.clone(),
        decision,
    });
    // Then every webview still showing the card drops it. Sent after live
    // mode's event, so the bar follows the run with the decision it names.
    if let Err(e) = app.emit("approval-answered", answered) {
        log::warn!("telling the windows an approval was answered: {e}");
    }

    let on_event = match (on_event, &news) {
        (Some(channel), _) => channel,
        (None, Some(_)) => Channel::new(|_| Ok(())),
        (None, None) => return Ok(()),
    };
    let followed = thingy
        .follow_answered(run, to_bar(on_event, news.as_ref()))
        .await;

    if let (Err(e), Some(news)) = (&followed, &news) {
        news.tell(RunNews::Failed(Failure::Lost(e.to_string())));
    }

    followed
}

#[cfg(test)]
#[path = "../tests/chat_approvals.rs"]
mod tests;
