//! The pictures a call starts from: what the user sent, or a file kept in the chat.

use crate::{
    account::user::User,
    tools::{
        files::{MAX_FILE, kept},
        image::image_mime,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, PoisonError};
use uuid::Uuid;

/// A picture a call names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Picture {
    /// By its place among the pictures of the user's newest message with any, from 1.
    Attached(usize),
    /// By the id a tool result in this chat gave.
    FileId(String),
}

pub(super) fn schema(what: &str) -> Value {
    json!({
        "type": "object",
        "description": format!("{what}. Exactly one of the two."),
        "properties": {
            "attached": { "type": "integer", "minimum": 1, "description": "A photo or drawing the user sent: its place among the pictures of their newest message that has any, 1 for the first" },
            "file_id": { "type": "string", "description": "The id a tool result in this chat gave for a picture, such as one made here" }
        },
        "minProperties": 1,
        "maxProperties": 1,
        "additionalProperties": false
    })
}

/// The pictures of the turn's newest message with any, as `data:` URLs. The chat keeps them
/// only once the turn ends, so a call in it reads them here.
#[derive(Clone, Default)]
pub(crate) struct SentPictures(Arc<Mutex<Vec<String>>>);

impl SentPictures {
    /// Takes over the pictures of a newer message, if it has any.
    pub(crate) fn sent(&self, pictures: &[String]) {
        if !pictures.is_empty() {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = pictures.to_vec();
        }
    }

    fn get(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// `picture` as a `data:` URL, or what the model reads when there is none.
pub(super) async fn load(
    user: &User,
    chat: Uuid,
    sent: &SentPictures,
    picture: &Picture,
) -> Result<String, String> {
    let data = match picture {
        Picture::FileId(id) => kept(user, chat, id, MAX_FILE).await?.data,
        Picture::Attached(place) => {
            let now = sent.get();

            if !now.is_empty() {
                return nth(&now, *place).cloned();
            }

            let unread = |error: anyhow::Error| format!("Could not read the picture: {error:#}");
            let messages = user.session_pictures(chat).await.map_err(unread)?;
            let newest = messages
                .last()
                .ok_or("The user sent no picture in this chat.")?;
            let image = nth(&newest.images, *place)?;
            user.file_part(&image.id, 0, MAX_FILE)
                .await
                .map_err(unread)?
                .ok_or("That picture is no longer kept.")?
                .data
        }
    };
    let mime = image_mime(&data).ok_or("That file is not a PNG, JPEG, WebP or GIF picture.")?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(&data)))
}

fn nth<T>(pictures: &[T], place: usize) -> Result<&T, String> {
    place
        .checked_sub(1)
        .and_then(|index| pictures.get(index))
        .ok_or_else(|| {
            format!(
                "The user's newest message with pictures has {}; there is no number {place}.",
                pictures.len()
            )
        })
}
