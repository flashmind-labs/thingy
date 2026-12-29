//! Live mode's calls besides `Transcribe`, and `LiveTalk` on a realtime engine.

use super::Reply;
use crate::{
    api::router::{Cx, Sink, Uplink},
    app::TalkError,
    protocol::{
        ApiError, CheckUtterance, ExpectTurn, Filler, ListLiveEngines, LiveEngineInfo, LiveTalk,
        LiveTalkEvent, MAX_SAY_CHARS, Say, SpokenTurns, TRANSCRIBE_RATE, UtteranceCheck, VoiceNote,
    },
    voice::filler,
};
use serde_bytes::ByteBuf;
use std::time::Duration;
use tokio::{sync::mpsc, time::timeout};

/// The pause that ends a turn for an app that does not say.
const DEFAULT_PAUSE_MS: u32 = 1000;
/// Audio waiting for a live session, about ten seconds.
const TALK_AUDIO_QUEUE: usize = 128;
/// How long the app may send no audio before the session ends.
const TALK_IDLE: Duration = Duration::from_secs(30);

/// Longest step label or message a `Filler` reads.
const MAX_FILLER_INPUT: usize = 4096;

pub(super) async fn spoken_turns(
    cx: Cx,
    SpokenTurns { session_id }: SpokenTurns,
) -> Reply<Vec<i64>> {
    Ok(cx.user.spoken_turns(session_id).await?)
}

pub(super) async fn say(cx: Cx, Say { text }: Say) -> Reply<VoiceNote> {
    if text.chars().count() > MAX_SAY_CHARS {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_SAY_CHARS} characters at a time"
        )));
    }

    cx.app.say(&cx.user, &text).await
}

pub(super) async fn filler(cx: Cx, Filler { step, said, still }: Filler) -> Reply<VoiceNote> {
    if step.len() > MAX_FILLER_INPUT || said.len() > MAX_FILLER_INPUT {
        return Err(ApiError::bad_request("too long"));
    }

    cx.app
        .say(&cx.user, &filler::line(&step, &said, still))
        .await
}

pub(super) async fn check_utterance(
    cx: Cx,
    CheckUtterance { text }: CheckUtterance,
) -> Reply<UtteranceCheck> {
    if text.len() > MAX_FILLER_INPUT {
        return Err(ApiError::bad_request("too long"));
    }

    Ok(cx.app.check_utterance(&cx.user, &text).await)
}

pub(super) async fn expect_turn(cx: Cx, ExpectTurn { text }: ExpectTurn) -> Reply<()> {
    if text.len() > MAX_FILLER_INPUT {
        return Err(ApiError::bad_request("too long"));
    }

    cx.app.expect_turn(&cx.user, text);
    Ok(())
}

pub(super) async fn list_live_engines(cx: Cx, _: ListLiveEngines) -> Reply<Vec<LiveEngineInfo>> {
    Ok(cx.app.live_engines(&cx.user))
}

/// `LiveTalk`: pumps the app's audio to the session and its events back.
pub(super) async fn live_talk(
    cx: Cx,
    req: LiveTalk,
    mut uplink: Uplink<ByteBuf>,
    sink: Sink<LiveTalkEvent>,
) -> Reply<()> {
    if req.sample_rate != TRANSCRIBE_RATE {
        return Err(ApiError::bad_request(format!(
            "audio must be at {TRANSCRIBE_RATE} Hz"
        )));
    }

    let pause = Duration::from_millis(u64::from(req.pause_ms.unwrap_or(DEFAULT_PAUSE_MS)));
    let (audio, heard) = mpsc::channel(TALK_AUDIO_QUEUE);
    let (out, mut events) = mpsc::unbounded_channel();
    let talking = cx
        .app
        .live_talk(&cx.user, req.engine, pause, req.session_id, heard, out);
    let mut pumping = Box::pin(async {
        loop {
            tokio::select! {
                chunk = timeout(TALK_IDLE, uplink.next()) => {
                    let Ok(chunk) = chunk else {
                        return Err(ApiError::bad_request("no audio came for too long"));
                    };

                    match chunk? {
                        Some(chunk) => {
                            if audio.send(chunk.into_vec()).await.is_err() {
                                return Ok(());
                            }
                        }
                        None => return Ok(()),
                    }
                }
                event = events.recv() => match event {
                    Some(event) => {
                        if sink.send(&event).await.is_err() {
                            return Ok(());
                        }
                    }
                    None => return Ok(()),
                },
            }
        }
    });
    tokio::pin!(talking);

    // Whichever ends first ends the session: the app going, or the engine.
    let ended = tokio::select! {
        talked = &mut talking => talked.map_err(talk_error),
        pumped = &mut pumping => pumped,
    };
    drop(pumping);

    // What the session said last still goes out.
    while let Ok(event) = events.try_recv() {
        let _ = sink.send(&event).await;
    }

    ended
}

fn talk_error(error: TalkError) -> ApiError {
    match error {
        TalkError::Busy => ApiError::Conflict {
            message: "too many live sessions at once".into(),
        },
        TalkError::Brain(_) => ApiError::Internal {},
    }
}
