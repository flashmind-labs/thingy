//! Waiting for a service to make its file, stopped with the turn.

use anyhow::{Result, anyhow, bail};
use flashmind::types::{CompletionStream, StreamEvent, tool::ToolContext};
use futures::StreamExt;
use rust_decimal::Decimal;

/// A file a service made.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Made {
    pub(super) media_type: String,
    pub(super) data: Vec<u8>,
    /// What the service charged in dollars, when it says.
    pub(super) cost: Option<Decimal>,
}

/// The first file `stream` yields, with its progress shown on the call.
pub(super) async fn first_file(
    mut stream: CompletionStream,
    ctx: &ToolContext<'_>,
) -> Result<Made> {
    let cancel = ctx.cancel_token();
    let mut cost = None;
    // Speech comes in pieces, whole once the service says it finished.
    let mut sound = Vec::new();
    let mut sound_type = String::new();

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
            Some(Ok(StreamEvent::Finished(_))) if !sound.is_empty() => {
                return Ok(Made {
                    media_type: sound_type,
                    data: sound,
                    cost,
                });
            }
            None | Some(Ok(StreamEvent::Finished(_))) => {
                return Err(anyhow!("the service finished without sending a file"));
            }
            Some(Err(error)) => return Err(error),
            Some(Ok(StreamEvent::FileAttachment {
                media_type, data, ..
            })) => {
                return Ok(Made {
                    media_type,
                    data,
                    cost,
                });
            }
            Some(Ok(StreamEvent::Usage(usage))) => cost = usage.billed_usd.or(cost),
            Some(Ok(StreamEvent::ContentDelta(text))) => {
                for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
                    ctx.progress(line);
                }
            }
            Some(Ok(_)) => {}
        }
    }
}
