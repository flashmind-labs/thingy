//! Waiting for a service to make its file, stopped with the turn.

use anyhow::{Result, anyhow, bail};
use flashmind::types::{CompletionStream, FinishReason, StreamEvent, tool::ToolContext};
use futures::StreamExt;
use rust_decimal::Decimal;
use tokio_util::sync::CancellationToken;

/// Maximum streamed text kept when a media model answers with words instead of a file.
const MAX_REFUSAL_CHARS: usize = 1024;

/// A file a service made.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Made {
    pub(super) media_type: String,
    pub(super) data: Vec<u8>,
    /// What the service charged in dollars, when reported or calculated from usage.
    pub(super) cost: Option<Decimal>,
    pub(super) input_tokens: Option<u64>,
    pub(super) output_tokens: Option<u64>,
    pub(super) total_tokens: Option<u64>,
}

/// The first file `stream` yields, with its progress shown on the call.
pub(super) async fn first_file(stream: CompletionStream, ctx: &ToolContext<'_>) -> Result<Made> {
    first_file_with(stream, ctx.cancel_token(), |line| ctx.progress(line)).await
}

/// The first file `stream` yields, draining trailing usage events and stopping when `cancel` fires.
pub(super) async fn first_file_with(
    mut stream: CompletionStream,
    cancel: &CancellationToken,
    mut on_progress: impl FnMut(&str),
) -> Result<Made> {
    let mut cost = None;
    let mut input_tokens = None;
    let mut output_tokens = None;
    let mut total_tokens = None;
    let mut file: Option<(String, Vec<u8>)> = None;
    // Speech comes in pieces, whole once the service says it finished.
    let mut sound = Vec::new();
    let mut sound_type = String::new();
    let mut notes = String::new();

    loop {
        let event = tokio::select! {
            biased;
            () = cancel.cancelled() => bail!("the user stopped it"),
            event = stream.next() => event,
        };

        match event {
            Some(Ok(StreamEvent::AudioDelta { data, format })) => {
                sound.extend(data);
                sound_type = match format.as_str() {
                    "mp3" => "audio/mpeg".to_owned(),
                    other => format!("audio/{other}"),
                };
            }
            Some(Ok(StreamEvent::FileAttachment {
                media_type, data, ..
            })) => {
                if file.is_none() {
                    file = Some((media_type, data));
                }
            }
            Some(Ok(StreamEvent::Usage(usage))) => {
                cost = usage.billed_usd.or(cost);
                if usage.prompt_tokens > 0 || usage.completion_tokens > 0 || usage.total_tokens > 0
                {
                    input_tokens = Some(u64::from(usage.prompt_tokens));
                    output_tokens = Some(u64::from(usage.completion_tokens));
                    let sum = usage.prompt_tokens.saturating_add(usage.completion_tokens);
                    let total = if usage.total_tokens > 0 {
                        usage.total_tokens
                    } else {
                        sum
                    };
                    total_tokens = Some(u64::from(total));
                }
            }
            Some(Ok(StreamEvent::Finished(reason))) => {
                if let Some((media_type, data)) = file {
                    return Ok(Made {
                        media_type,
                        data,
                        cost,
                        input_tokens,
                        output_tokens,
                        total_tokens,
                    });
                }

                if !sound.is_empty() {
                    return Ok(Made {
                        media_type: sound_type,
                        data: sound,
                        cost,
                        input_tokens,
                        output_tokens,
                        total_tokens,
                    });
                }

                return Err(missing_file_error(Some(reason), &notes));
            }
            None => {
                if let Some((media_type, data)) = file {
                    return Ok(Made {
                        media_type,
                        data,
                        cost,
                        input_tokens,
                        output_tokens,
                        total_tokens,
                    });
                }

                return Err(missing_file_error(None, &notes));
            }
            Some(Err(error)) => {
                if let Some((media_type, data)) = file {
                    log::debug!("media: keeping file after trailing stream error: {error:#}");
                    return Ok(Made {
                        media_type,
                        data,
                        cost,
                        input_tokens,
                        output_tokens,
                        total_tokens,
                    });
                }

                return Err(error);
            }
            Some(Ok(StreamEvent::ContentDelta(text))) => {
                for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
                    on_progress(line);
                    append_note(&mut notes, line);
                }
            }
            Some(Ok(_)) => {}
        }
    }
}

fn append_note(notes: &mut String, line: &str) {
    if line
        .get(..15)
        .is_some_and(|head| head.eq_ignore_ascii_case("revised prompt:"))
    {
        return;
    }

    let used = notes.chars().count();
    if used >= MAX_REFUSAL_CHARS {
        return;
    }

    if !notes.is_empty() {
        notes.push(' ');
    }

    let remaining = MAX_REFUSAL_CHARS.saturating_sub(notes.chars().count());
    notes.extend(line.chars().take(remaining));
}

fn missing_file_error(reason: Option<FinishReason>, notes: &str) -> anyhow::Error {
    let notes = notes.trim();

    if matches!(reason, Some(FinishReason::ContentFilter)) {
        return match notes.is_empty() {
            true => anyhow!("refused by the model's content filter"),
            false => anyhow!("refused by the model's content filter: {notes}"),
        };
    }

    if !notes.is_empty() {
        return anyhow!("returned text instead of a file: {notes}");
    }

    anyhow!("returned no file (likely refused by the model's safety filter)")
}
