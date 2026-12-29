//! Meeting notes: a recorded call becomes who said what, and short notes
//! while it goes on. Nothing of a meeting is kept here; the app sends the
//! transcript to a chat, and the recording is gone once this answers.

use super::Reply;
use crate::{
    api::router::{Cx, Sink, Uplink},
    protocol::{
        ApiError, MAX_MEETING_BYTES, MAX_MEETING_CHARS, MeetingHeard, MeetingSoFar,
        TranscribeMeeting, VOICE_TYPES,
    },
    voice::scribe::Conversation,
};
use serde_bytes::ByteBuf;
use std::time::Duration;
use tokio::time::timeout;

/// How long the app may send nothing before its recording is given up.
const IDLE: Duration = Duration::from_secs(60);
/// How often the app hears that the work goes on, so the connection stays.
const STILL_EVERY: Duration = Duration::from_secs(10);

pub(super) async fn transcribe_meeting(
    cx: Cx,
    req: TranscribeMeeting,
    mut uplink: Uplink<ByteBuf>,
    sink: Sink<MeetingHeard>,
) -> Reply<()> {
    if !VOICE_TYPES.contains(&req.mime.as_str()) {
        return Err(ApiError::bad_request("that is not a sound file"));
    }

    let Some(scribe) = cx.app.scribe(&cx.user) else {
        return Ok(sink.send(&MeetingHeard::Unavailable {}).await?);
    };
    let mut audio: Vec<u8> = Vec::new();

    loop {
        let Ok(chunk) = timeout(IDLE, uplink.next()).await else {
            return Err(ApiError::bad_request("no audio came for too long"));
        };
        let Some(chunk) = chunk? else { break };

        if audio.len() + chunk.len() > MAX_MEETING_BYTES {
            return Err(ApiError::bad_request("the recording is too long"));
        }
        audio.extend_from_slice(&chunk);
    }

    let mine = usize::try_from(req.mine_bytes).unwrap_or(usize::MAX);

    if mine > audio.len() {
        return Err(ApiError::bad_request("part of the recording is missing"));
    }

    let theirs = audio.split_off(mine);
    let listening = scribe.meeting(audio, theirs, &req.mime);
    tokio::pin!(listening);

    let heard = loop {
        match timeout(STILL_EVERY, &mut listening).await {
            Ok(heard) => break heard,
            Err(_) => sink.send(&MeetingHeard::Working {}).await?,
        }
    };
    let Conversation { lines, names } = heard.map_err(|_| ApiError::Internal {})?;
    log::info!("a meeting was transcribed: {} lines", lines.len());
    Ok(sink.send(&MeetingHeard::Done { lines, names }).await?)
}

pub(super) async fn meeting_so_far(
    cx: Cx,
    MeetingSoFar { transcript }: MeetingSoFar,
) -> Reply<String> {
    if transcript.len() > MAX_MEETING_CHARS {
        return Err(ApiError::bad_request("too long"));
    }

    cx.app
        .meeting_so_far(&cx.user, transcript)
        .await
        .map_err(|error| {
            log::warn!("notes during a meeting failed: {error:#}");
            ApiError::Internal {}
        })
}
