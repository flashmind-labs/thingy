//! `audio_gen` and `voices`: text read aloud into a file, in any voice of any service.

use super::{
    consent::{self, Bill},
    job::first_file,
    services::{Making, Picked, Service, VoiceList},
    tools::{Media, failed, file_name},
};
use crate::apps::permissions::Approved;
use anyhow::{Result, ensure};
use async_trait::async_trait;
use flashmind::types::{
    AudioFormat, TtsRequest,
    tool::{Tool, ToolContext, ToolResult},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const AUDIO: &str = "audio_gen";
const VOICES: &str = "voices";
const AUDIO_SECS: u64 = 10 * 60;
/// How many voices one listing returns.
const LISTED: usize = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AudioArgs {
    text: String,
    voice: Option<String>,
    model: Option<String>,
    name: Option<String>,
}

pub(super) struct AudioTool {
    pub(super) media: Arc<Media>,
    pub(super) approved: Approved,
}

#[async_trait]
impl Tool for AudioTool {
    fn name(&self) -> &str {
        AUDIO
    }

    fn description(&self) -> &str {
        "Read text aloud into a sound file the user plays in the chat. Use it only when the user \
         asks for audio or to hear a voice, never to speak your own replies. Any voice of any \
         service works: find them with voices. To let the user compare voices, make one short \
         call per voice with the same sentence, and name each file after its voice. When the \
         user picks a voice to keep, save its model and voice id to memory, and use them from \
         then on. The user sees a card with the model and cost, and it runs once they allow it. \
         The user sees the result in the chat, so do not send it again."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "text": { "type": "string", "minLength": 1, "description": "The exact words to say, in the language to say them in" },
                "voice": { "type": "string", "description": "A voice id from voices. Leave out only together with `model`, for the usual voice" },
                "model": { "type": "string", "description": "As service:model from media_models with makes speech. Leave out for the usual one" },
                "name": { "type": "string", "maxLength": 100, "description": "A short file name; from the text when left out" }
            },
            "required": ["text"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(AUDIO_SECS)
    }

    fn humanize(&self, _args: &Value) -> String {
        "Making audio…".into()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: AudioArgs = match ctx.parse_args(AUDIO) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let services = &self.media.services;
        let picked = match services.pick(args.model.as_deref(), Making::Speech) {
            Ok(picked) => picked,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        let usual = || {
            let usual = picked.service.default_model(Making::Speech) == Some(&*picked.model);
            usual.then(|| picked.service.default_voice()).flatten()
        };
        let Some(voice) = args.voice.or_else(|| usual().map(str::to_owned)) else {
            return Ok(ToolResult::failure(
                id,
                "This model has no usual voice: give `voice`, as voices lists it.",
            ));
        };

        let bill = Bill::Audio {
            text: &args.text,
            voice: &voice,
        };

        if let Some(card) =
            consent::hold(services, &self.approved, AUDIO, &ctx, &picked, bill).await
        {
            return Ok(card);
        }

        let name = file_name(args.name.as_deref(), &args.text);
        let stream = picked.client.text_to_speech(TtsRequest {
            model: picked.model.clone(),
            input: args.text,
            voice: voice.clone(),
            response_format: AudioFormat::Mp3,
        });
        let made = async {
            let made = first_file(stream, &ctx).await?;
            let mut output = self.media.keep(made, &name, &picked).await?;
            output["voice"] = json!(voice);
            anyhow::Ok(output)
        };
        Ok(match made.await {
            Ok(output) => ToolResult::success(id, output.to_string()),
            Err(error) => failed(id, &picked, &error),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VoicesArgs {
    model: Option<String>,
    query: Option<String>,
}

pub(super) struct VoicesTool {
    pub(super) media: Arc<Media>,
}

/// The voices `picked` speaks with, as (id, name).
async fn voices(picked: &Picked, list: &dyn VoiceList) -> Result<Vec<(String, String)>> {
    let voices: Vec<(String, String)> = if picked.service == Service::OpenRouter {
        let ids = list.voices(&picked.model).await;
        ids.into_iter().map(|id| (id.clone(), id)).collect()
    } else {
        let listed = picked.client.list_voices(&picked.model).await;
        listed
            .unwrap_or_default()
            .into_iter()
            .map(|voice| (voice.id, voice.name))
            .collect()
    };
    ensure!(
        !voices.is_empty(),
        "{} lists no voices for {}.",
        picked.service.name(),
        picked.model
    );
    Ok(voices)
}

#[async_trait]
impl Tool for VoicesTool {
    fn name(&self) -> &str {
        VOICES
    }

    fn description(&self) -> &str {
        "List the voices a speech model has, for audio_gen. Without `model` it lists those of \
         the usual one; media_models with makes speech lists the other models. A voice belongs \
         to its model, so give audio_gen both."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "model": { "type": "string", "description": "As service:model from media_models" },
                "query": { "type": "string", "description": "Part of a voice's name or id" }
            },
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Looking up voices…".into()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: VoicesArgs = match ctx.parse_args(VOICES) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let listed = async {
            let services = &self.media.services;
            let picked = services.pick(args.model.as_deref(), Making::Speech)?;
            let voices = voices(&picked, &*self.media.voices).await?;
            anyhow::Ok((picked, voices))
        };
        let (picked, mut voices) = match listed.await {
            Ok(listed) => listed,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };

        if let Some(query) = args.query.map(|query| query.to_lowercase()) {
            voices.retain(|(id, name)| {
                id.to_lowercase().contains(&query) || name.to_lowercase().contains(&query)
            });
        }

        let shown: Vec<Value> = voices
            .iter()
            .take(LISTED)
            .map(|(id, name)| json!({ "voice": id, "name": name }))
            .collect();
        let result = json!({
            "model": format!("{}:{}", picked.service.as_ref(), picked.model),
            "found": voices.len(),
            "voices": shown,
        });
        Ok(ToolResult::success(id, result.to_string()))
    }
}
