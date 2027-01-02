//! Chats and runs: sending a message, following its events and answering approvals.

use super::{Reply, owned_run};
use crate::{
    agent::images::{
        MAX_IMAGE_BYTES, MAX_IMAGES, MAX_IMAGES_URI_BYTES, convert_photos, run_image_work,
        validate_image_uris,
    },
    agent::live::{LiveRun, SteerMessage, SteerRef, Subscription},
    api::router::{Cx, Sink},
    app::{Answer, Draws, Message, Sight, openrouter_model},
    protocol::*,
    store::CreateRun,
    tools::renamed,
};
use std::{collections::VecDeque, sync::Arc};
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

pub(super) async fn chat(cx: Cx, mut req: Chat, sink: Sink<Event>) -> Reply<()> {
    let progress = Progress {
        compacting: req.progress,
        agents: req.agents,
        read_shared: req.read_shared,
        tool_arguments: req.tool_arguments,
        secrets: req.secrets,
        choices: req.choices,
    };
    let untyped = req.message.trim().is_empty();

    if untyped && req.voice.is_none() && req.images.is_empty() && req.files.is_empty() {
        return Err(ApiError::bad_request("the message is empty"));
    }

    check_images(&req.images).await?;
    check_files(&req.files)?;
    // A run started now would be cut off by the restart; the app sends it
    // again to the next server.
    if cx.app.draining() {
        return Err(ApiError::Conflict {
            message: RESTARTING.into(),
        });
    }

    if let Some(id) = &req.model
        && cx.app.models.find(id).is_none()
    {
        return Err(ApiError::NotFound {});
    }

    let model = req
        .model_pick
        .as_deref()
        .map(openrouter_model)
        .transpose()?;
    // Transcribed last: a refused or retried message costs no transcription.
    if let Some(voice) = &req.voice {
        let request = req.request_id.to_string();

        match cx.user.run_for_spoken(req.session_id, &request).await? {
            Some(CreateRun::Created(run) | CreateRun::Existing(run)) => {
                return follow(&cx, run, 0, progress, &sink).await;
            }
            Some(CreateRun::Conflict) => {
                return Err(ApiError::Conflict {
                    message: "session busy".into(),
                });
            }
            Some(CreateRun::Restarting) => {
                return Err(ApiError::Conflict {
                    message: RESTARTING.into(),
                });
            }
            None => {}
        }

        let said = cx.app.transcribe(&cx.user, voice).await?;
        req.message = spoken_message(&req.message, &said);
    }

    if req.research {
        return Err(ApiError::bad_request(
            "research is not available on this server",
        ));
    }

    convert_photos(&mut req.images, &mut req.files).await;

    let message = Message {
        session_id: req.session_id,
        request_id: req.request_id,
        message: req.message,
        bot_id: req.bot_id,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        woken: None,
        images: req.images,
        files: req.files,
        mentions: req.mentions,
        answer: None,
        model,
        thinking: req.thinking_pick,
        origin: cx.device,
        platform: req.platform,
        draws: draws(req.openui, req.secrets, req.choices, req.browser, req.trips),
        handed: None,
        sight: None,
        resumed: false,
        untrusted: false,
        read_shared: false,
        voice: req.voice,
        spoken: req.spoken,
        screen: req.screen,
    };

    start(&cx, message, progress, &sink).await
}

/// Asks about what the user shows live. The pictures are for this turn only.
pub(super) async fn chat_live(cx: Cx, req: ChatLive, sink: Sink<Event>) -> Reply<()> {
    if req.message.trim().is_empty() {
        return Err(ApiError::bad_request("the message is empty"));
    }

    check_frames(&req.frames)?;

    if cx.app.draining() {
        return Err(ApiError::Conflict {
            message: RESTARTING.into(),
        });
    }

    let model = req
        .model_pick
        .as_deref()
        .map(openrouter_model)
        .transpose()?;
    let progress = Progress {
        compacting: true,
        agents: true,
        read_shared: req.read_shared,
        tool_arguments: req.tool_arguments,
        secrets: req.secrets,
        choices: req.choices,
    };
    let message = Message {
        mentions: Vec::new(),
        session_id: req.session_id,
        request_id: req.request_id,
        message: req.message,
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        woken: None,
        images: Vec::new(),
        files: Vec::new(),
        answer: None,
        model,
        thinking: req.thinking_pick,
        origin: cx.device,
        platform: req.platform,
        draws: draws(req.openui, req.secrets, req.choices, req.browser, req.trips),
        handed: None,
        sight: Some(Sight {
            source: req.source,
            frames: req.frames,
        }),
        resumed: false,
        untrusted: false,
        read_shared: false,
        voice: None,
        spoken: req.spoken,
        screen: None,
    };
    start(&cx, message, progress, &sink).await
}

/// Starts the turn of `message`, or finds the one it started, and follows it.
async fn start(cx: &Cx, message: Message, progress: Progress, sink: &Sink<Event>) -> Reply<()> {
    match cx.app.submit(&cx.user, message).await? {
        CreateRun::Created(run) | CreateRun::Existing(run) => {
            follow(cx, run, 0, progress, sink).await
        }
        CreateRun::Conflict => Err(ApiError::Conflict {
            message: "session busy".into(),
        }),
        CreateRun::Restarting => Err(ApiError::Conflict {
            message: RESTARTING.into(),
        }),
    }
}

/// The transcript, after anything typed with it.
pub(super) fn spoken_message(typed: &str, said: &str) -> String {
    match typed.trim() {
        "" => said.to_owned(),
        typed => format!("{typed}\n\n{said}"),
    }
}

/// A notice, or a reply, as a voice note.
pub(super) async fn speak_notice(
    cx: Cx,
    SpeakNotice { title, body }: SpeakNotice,
) -> Reply<VoiceNote> {
    if title.trim().is_empty() && body.trim().is_empty() {
        return Err(ApiError::bad_request("nothing to say"));
    }

    cx.app.speak_notice(&cx.user, &title, &body).await
}

/// What the app that started a run can show.
fn draws(openui: bool, secrets: bool, choices: bool, browser: bool, trips: bool) -> Draws {
    Draws {
        openui,
        sources: true,
        secrets,
        choices,
        browser,
        trips,
    }
}

/// Refuses too many images, a combined data URI payload past `MAX_IMAGES_URI_BYTES`, or an
/// invalid or oversized image.
async fn check_images(images: &[String]) -> Reply<()> {
    if images.len() > MAX_IMAGES {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_IMAGES} images per message"
        )));
    }

    let total = images
        .iter()
        .fold(0usize, |sum, image| sum.saturating_add(image.len()));

    if total > MAX_IMAGES_URI_BYTES {
        return Err(ApiError::bad_request(format!(
            "images may be at most {} MiB in all",
            MAX_IMAGES_URI_BYTES >> 20
        )));
    }

    if images.is_empty() {
        return Ok(());
    }

    let owned = images.to_vec();
    run_image_work(move || validate_image_uris(&owned))
        .await
        .map_err(|error| {
            log::warn!("checking attached images failed: {error}");
            ApiError::Internal {}
        })?
        .map_err(ApiError::bad_request)
}

/// Refuses no live pictures, too many, or one that is too large or no JPEG.
fn check_frames(frames: &[LiveFrame]) -> Reply<()> {
    if frames.is_empty() || frames.len() > MAX_LIVE_FRAMES {
        return Err(ApiError::bad_request(format!(
            "a live question carries 1 to {MAX_LIVE_FRAMES} pictures"
        )));
    }

    if frames
        .iter()
        .any(|frame| frame.jpeg.len().div_ceil(3) * 4 > MAX_IMAGE_BYTES)
    {
        return Err(ApiError::bad_request(format!(
            "each picture must be at most {} MiB",
            MAX_IMAGE_BYTES >> 20
        )));
    }

    if !frames
        .iter()
        .all(|frame| frame.jpeg.starts_with(&[0xff, 0xd8, 0xff]))
    {
        return Err(ApiError::bad_request("each picture must be a JPEG"));
    }

    Ok(())
}

/// Refuses files past `MAX_UPLOAD` in all, or one without a name.
pub(super) fn check_files(files: &[Upload]) -> Reply<()> {
    if files.len() > MAX_IMAGES {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_IMAGES} files per message"
        )));
    }

    if files.iter().map(|file| file.data.len()).sum::<usize>() > MAX_UPLOAD {
        return Err(ApiError::bad_request(format!(
            "files may be at most {} MiB in all",
            MAX_UPLOAD >> 20
        )));
    }

    if files
        .iter()
        .any(|file| file.name.trim().is_empty() || file.name.len() > 255 || file.mime.len() > 255)
    {
        return Err(ApiError::bad_request("each file needs a name"));
    }

    Ok(())
}

/// Runs an image edit directly on the chosen media model without invoking the chat LLM.
pub(super) async fn edit_image(cx: Cx, req: EditImage) -> Reply<EditImageReply> {
    if req.user_message.trim().is_empty() || req.prompt.trim().is_empty() {
        return Err(ApiError::bad_request("the edit prompt is empty"));
    }

    let base_file_id = req
        .base_file_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let base_image = req
        .base_image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if base_file_id.is_some() == base_image.is_some() {
        return Err(ApiError::bad_request(
            "give either base_file_id or base_image",
        ));
    }

    let mut attached = Vec::new();
    if let Some(base) = base_image {
        attached.push(base.to_owned());
    }
    if let Some(guide) = req
        .guide_image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        attached.push(guide.to_owned());
    }
    if let Some(reference) = req
        .reference_image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        attached.push(reference.to_owned());
    }
    check_images(&attached).await?;

    if cx.app.draining() {
        return Err(ApiError::Conflict {
            message: RESTARTING.into(),
        });
    }

    cx.app.edit_image(&cx.user, req).await
}

pub(super) async fn get_run(cx: Cx, GetRun { id }: GetRun) -> Reply<Run> {
    owned_run(&cx, &id).await
}

pub(super) async fn active_run(cx: Cx, ActiveRun { session_id }: ActiveRun) -> Reply<Option<Run>> {
    Ok(cx.user.active_run(session_id).await?)
}

pub(super) async fn list_active_runs(cx: Cx, _: ListActiveRuns) -> Reply<Vec<Run>> {
    Ok(cx.user.active_runs().await?)
}

pub(super) async fn cancel_run(cx: Cx, CancelRun { id }: CancelRun) -> Reply<()> {
    owned_run(&cx, &id).await?;
    cx.app.cancel(&id).await;
    Ok(())
}

pub(super) async fn cancel_image_edit(
    cx: Cx,
    CancelImageEdit { request_id }: CancelImageEdit,
) -> Reply<bool> {
    Ok(cx.app.cancel_image_edit(cx.user.id(), request_id))
}

/// Sends a message into a running run; answers once the run takes it, or
/// `Ended` when it ended first.
pub(super) async fn steer_run(
    cx: Cx,
    SteerRun {
        run_id,
        message,
        mentions,
    }: SteerRun,
) -> Reply<Steered> {
    let message = SteerMessage {
        text: message,
        mentions,
        ..SteerMessage::default()
    };
    steer(&cx, &run_id, message).await
}

/// `steer_run` for a message with pictures and files.
pub(super) async fn steer_run_with(cx: Cx, mut req: SteerRunWith) -> Reply<Steered> {
    check_images(&req.images).await?;
    check_files(&req.files)?;
    convert_photos(&mut req.images, &mut req.files).await;

    let message = SteerMessage {
        id: Some(req.id),
        text: req.message,
        images: req.images,
        files: req.files,
        mentions: req.mentions,
    };
    steer(&cx, &req.run_id, message).await
}

async fn steer(cx: &Cx, run_id: &str, message: SteerMessage) -> Reply<Steered> {
    if message.text.trim().is_empty() && !message.carries() {
        return Err(ApiError::bad_request("the message is empty"));
    }

    let Some(live) = owned_live(cx, run_id).await? else {
        return Ok(Steered::Ended {});
    };

    let steered = cx.app.steer(cx.user.id(), run_id, &live, message).await;

    if matches!(steered, Steered::Taken {}) {
        cx.user.restore_run_chat(run_id).await?;
    }

    Ok(steered)
}

/// Takes back a message sent into a running run before the run takes it.
pub(super) async fn drop_steer(cx: Cx, DropSteer { run_id, message }: DropSteer) -> Reply<bool> {
    let live = owned_live(&cx, &run_id).await?;
    Ok(live.is_some_and(|live| live.drop_steer(SteerRef::Text(&message))))
}

/// `drop_steer` for a message sent with `SteerRunWith`.
pub(super) async fn drop_steer_with(
    cx: Cx,
    DropSteerWith { run_id, id }: DropSteerWith,
) -> Reply<bool> {
    let live = owned_live(&cx, &run_id).await?;
    Ok(live.is_some_and(|live| live.drop_steer(SteerRef::Id(id))))
}

/// The feed of the caller's run `run_id`, `None` once it ended.
async fn owned_live(cx: &Cx, run_id: &str) -> Reply<Option<Arc<LiveRun>>> {
    owned_run(cx, run_id).await?;
    Ok(cx.app.live(run_id))
}

/// Stops one agent a running run spawned; the run goes on.
pub(super) async fn stop_agent(cx: Cx, StopAgent { run_id, agent }: StopAgent) -> Reply<bool> {
    owned_run(&cx, &run_id).await?;
    Ok(cx.app.stop_agent(&run_id, &agent))
}

/// Resumes a run's events after `after`, the last `seq` the client saw.
pub(super) async fn get_events(cx: Cx, req: GetEvents, sink: Sink<Event>) -> Reply<()> {
    let GetEvents {
        run_id,
        after,
        progress,
        secrets,
        choices,
        agents,
        read_shared,
        tool_arguments,
    } = req;

    if after < 0 {
        return Err(ApiError::bad_request("after must be >= 0"));
    }

    let run = owned_run(&cx, &run_id).await?;
    let progress = Progress {
        compacting: progress,
        secrets,
        choices,
        agents,
        read_shared,
        tool_arguments,
    };
    follow(&cx, run, after, progress, &sink).await
}

/// Which events older apps cannot read a stream carries: those that say
/// what the run does while nothing else streams, secret and choice cards, that
/// the reply can hold another person's text, and what calls were called with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Progress {
    pub(super) compacting: bool,
    pub(super) secrets: bool,
    pub(super) choices: bool,
    pub(super) agents: bool,
    pub(super) read_shared: bool,
    pub(super) tool_arguments: bool,
}

impl Progress {
    /// Whether a stream with this setting sends `event`.
    pub(super) fn sends(self, event: &RunEvent) -> bool {
        match event {
            RunEvent::Compacting {} | RunEvent::Compacted {} => self.compacting,
            RunEvent::AgentStarted { .. } => self.agents,
            RunEvent::ReadShared {} => self.read_shared,
            RunEvent::ToolArguments { .. } => self.tool_arguments,
            RunEvent::DeviceQuery {
                query: DeviceQuery::Secret { .. },
                ..
            } => self.secrets,
            RunEvent::DeviceQuery {
                query: DeviceQuery::Choice { .. },
                ..
            } => self.choices,
            _ => true,
        }
    }
}

/// Sends the run's events after `after` until it finishes; a finished run keeps only its status.
pub(super) async fn follow(
    cx: &Cx,
    run: Run,
    mut after: i64,
    progress: Progress,
    sink: &Sink<Event>,
) -> Reply<()> {
    let Some(live) = cx.app.live(&run.id) else {
        let finished = Event {
            seq: after + 1,
            event: RunEvent::RunFinished {
                status: run.status,
                updated_at: None,
            },
        };
        sink.send(&finished).await?;
        return Ok(());
    };

    let Subscription {
        backlog,
        live: mut rx,
    } = live.subscribe(after);
    let mut pending = VecDeque::from(backlog);

    loop {
        let event = match pending.pop_front() {
            Some(event) => event,
            None => match rx.recv().await {
                Ok(event) => event,
                Err(RecvError::Lagged(_)) => {
                    pending.extend(live.since(after));
                    continue;
                }
                Err(RecvError::Closed) => return Ok(()),
            },
        };

        if event.seq <= after {
            continue;
        }

        after = event.seq;

        if !progress.sends(&event.event) {
            continue;
        }

        let finished = matches!(event.event, RunEvent::RunFinished { .. });
        let event = Event {
            seq: event.seq,
            event: renamed::for_apps(event.event),
        };
        sink.send(&event).await?;

        if finished {
            return Ok(());
        }
    }
}

/// Takes the user's answer to a secret card; the secret is never logged or kept.
pub(super) async fn answer_secret(cx: Cx, req: AnswerSecret) -> Reply<bool> {
    let AnswerSecret {
        run_id,
        query_id,
        answer,
    } = req;
    owned_run(&cx, &run_id).await?;

    cx.app
        .answer_secret(cx.user.id(), &run_id, &query_id, answer)
        .await
        .map_err(ApiError::bad_request)
}

/// Takes the user's answer to a choice card.
pub(super) async fn answer_choice(cx: Cx, req: AnswerChoice) -> Reply<bool> {
    let AnswerChoice {
        run_id,
        query_id,
        answer,
    } = req;
    owned_run(&cx, &run_id).await?;

    cx.app
        .answer_choice(cx.user.id(), &run_id, &query_id, answer)
        .map_err(ApiError::bad_request)
}

pub(super) async fn device_result(cx: Cx, req: DeviceResult) -> Reply<bool> {
    owned_run(&cx, &req.run_id).await?;
    Ok(cx.app.resolve_device_query(&req.query_id, req.answer).await)
}

/// Resumes a session stopped on a question; answering again returns the first answer's run.
pub(super) async fn answer_approval(cx: Cx, req: AnswerApproval) -> Reply<Run> {
    let AnswerApproval {
        session_id,
        query_id,
        decision,
        for_session,
        secrets,
        choices,
        browser,
        trips,
        openui,
    } = req;
    // A call of an agent the running turn spawned waits for its answer in the turn.
    if let Some(run) = cx
        .app
        .answer_agent_call(cx.user.id(), &query_id, decision, for_session)
    {
        return Ok(run);
    }

    let message = Message {
        mentions: Vec::new(),
        session_id,
        request_id: Uuid::nil(),
        message: decision.as_ref().to_owned(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        woken: None,
        images: Vec::new(),
        files: Vec::new(),
        answer: Some(Answer {
            card: query_id.clone(),
            call_id: query_id.clone(),
            decision,
            for_session,
        }),
        model: None,
        thinking: None,
        origin: cx.device,
        platform: None,
        draws: draws(openui, secrets, choices, browser, trips),
        handed: None,
        sight: None,
        resumed: false,
        untrusted: false,
        read_shared: false,
        voice: None,
        spoken: false,
        screen: None,
    };
    let request = message.request();
    let text = message.message.clone();
    let created = match cx.app.submit_answer(&cx.user, message, &query_id).await? {
        Some(created) => created,
        None => cx
            .user
            .existing_run(session_id, &request, &text)
            .await?
            .ok_or_else(|| ApiError::Conflict {
                message: "nothing is waiting for this answer".into(),
            })?,
    };

    match created {
        CreateRun::Created(run) | CreateRun::Existing(run) => Ok(run),
        CreateRun::Conflict => Err(ApiError::Conflict {
            message: "session busy".into(),
        }),
        CreateRun::Restarting => Err(ApiError::Conflict {
            message: RESTARTING.into(),
        }),
    }
}
