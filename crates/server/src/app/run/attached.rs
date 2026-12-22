//! The pictures and files that come with a message: what the turn's model
//! reads of them, and what the chat keeps.

use crate::{
    account::user::User,
    agent::{
        attachments::{self, Handed},
        images,
    },
    app::App,
    protocol::{Run, Upload},
    store::PicturesOf,
};
use flashmind::types::{ContentPart, Model};
use tokio_util::task::AbortOnDropHandle;

/// Descriptions on their way for pictures the model already sees, which take
/// the pictures' place once the turn is saved.
pub(super) type Describing = AbortOnDropHandle<Vec<Option<String>>>;

/// What the model reads of a message's pictures and files.
#[derive(Default)]
pub(super) struct Reading {
    pub(super) parts: Vec<ContentPart>,
    pub(super) describing: Option<Describing>,
}

/// Reads what comes with the messages of a turn on `model`.
#[derive(Clone, Copy)]
pub(super) struct Reader<'a> {
    pub(super) app: &'a App,
    pub(super) user: &'a User,
    pub(super) model: &'a Model,
}

impl Reader<'_> {
    /// The parts for `pictures` and `files`, sent with `text`. A model that
    /// sees pictures gets them at once; one that does not waits here for
    /// their descriptions.
    pub(super) async fn read(&self, text: &str, pictures: &[String], files: &[Upload]) -> Reading {
        let mut reading = self.read_pictures(text, pictures).await;
        let handed: Vec<Handed> = files
            .iter()
            .map(|file| Handed {
                name: &file.name,
                mime: &file.mime,
                data: &file.data,
            })
            .collect();
        reading.parts.extend(attachments::parts(&handed));
        reading
    }

    async fn read_pictures(&self, text: &str, uris: &[String]) -> Reading {
        let pictures: Vec<ContentPart> = uris
            .iter()
            .filter_map(|uri| images::parse_data_uri(uri))
            .collect();

        if pictures.is_empty() {
            return Reading::default();
        }

        let sees = self.app.provider.capabilities(self.model).await.images;
        let describer = self.app.describer(self.user, self.model, sees);

        if sees {
            let parts = images::labelled(&pictures);
            let text = text.to_owned();
            let describing = describer.map(|describer| {
                AbortOnDropHandle::new(tokio::spawn(async move {
                    describer.describe_all(&pictures, &text).await
                }))
            });
            return Reading { parts, describing };
        }

        let mut descriptions = match describer {
            Some(describer) => describer.describe_all(&pictures, text).await,
            None => Vec::new(),
        };
        descriptions.resize(pictures.len(), None);
        Reading {
            parts: images::described(&descriptions),
            describing: None,
        }
    }
}

/// Keeps `pictures` and `files` with the message `of` they came with, so every
/// device shows them after the model only keeps their descriptions. One that
/// cannot be kept is logged: the turn itself is saved.
pub(super) async fn keep(
    user: &User,
    run: &Run,
    of: PicturesOf,
    pictures: &[String],
    files: &[Upload],
) {
    if !pictures.is_empty() {
        match user.save_pictures(of, &images::pictures(pictures)).await {
            Ok(_) => user.changed(&run.session_id),
            Err(error) => log::warn!(
                "unable to keep a message's pictures: {error}; run_id={}",
                run.id
            ),
        }
    }

    if !files.is_empty() {
        match user.save_attachments(of, files).await {
            Ok(()) => user.changed(&run.session_id),
            Err(error) => log::warn!(
                "unable to keep a message's files: {error:#}; run_id={}",
                run.id
            ),
        }
    }
}
