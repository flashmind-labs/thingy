//! The pictures and files that come with a message: what the turn's model
//! reads of them, and what the chat keeps.

use crate::{
    account::user::User,
    agent::{
        attachments::{self, Handed},
        images::{self, Descriptions},
    },
    app::App,
    protocol::{Run, SharedUse, Upload},
    store::PicturesOf,
    voice::Voice,
};
use flashmind::types::{ContentPart, Model};
use futures::future::join_all;
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;

/// Descriptions on their way for pictures the model already sees and audio it
/// already hears, which take their place once the turn is saved.
pub(super) type Describing = AbortOnDropHandle<Descriptions>;

/// Descriptions on their way for attachments of one kind.
type InWords = AbortOnDropHandle<Vec<Option<String>>>;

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
    pub(super) chat: Uuid,
}

impl Reader<'_> {
    /// The parts for `pictures` and `files`, sent with `text`. A model that
    /// sees pictures and hears audio gets them at once; one that does not
    /// waits here for their descriptions and transcripts.
    pub(super) async fn read(&self, text: &str, pictures: &[String], files: &[Upload]) -> Reading {
        let ((mut parts, seen), (file_parts, heard)) =
            tokio::join!(self.read_pictures(text, pictures), self.read_files(files));
        parts.extend(file_parts);

        if seen.is_none() && heard.is_none() {
            return Reading {
                parts,
                describing: None,
            };
        }

        let describing = AbortOnDropHandle::new(tokio::spawn(async move {
            let (images, audio) = tokio::join!(in_words(seen), in_words(heard));
            Descriptions { images, audio }
        }));
        Reading {
            parts,
            describing: Some(describing),
        }
    }

    async fn read_files(&self, files: &[Upload]) -> (Vec<ContentPart>, Option<InWords>) {
        let has_audio = files.iter().any(|file| handed(file).audio().is_some());
        let hears = has_audio && self.app.provider.capabilities(self.model).await.audio;
        let voice = &self
            .user
            .may_use(SharedUse::Voice)
            .then(|| self.app.voice.clone());

        let read = join_all(files.iter().map(|file| async move {
            let handed = handed(file);

            if handed.audio().is_none() {
                return (vec![text_part(attachments::describe(&handed))], false);
            }

            match attachments::heard(&handed).filter(|_| hears) {
                Some(audio) => (vec![attachments::audio_label(&file.name), audio], true),
                None => {
                    let said = match voice.as_deref() {
                        Some(voice) => transcribe(voice, file).await,
                        None => None,
                    };
                    let text = attachments::transcript(&handed, said.as_deref());
                    (vec![text_part(text)], false)
                }
            }
        }))
        .await;

        let mut parts = Vec::new();
        let mut heard: Vec<Upload> = Vec::new();

        for (file, (added, native)) in files.iter().zip(read) {
            parts.extend(added);

            if native {
                heard.push(file.clone());
            }
        }

        if heard.is_empty() {
            return (parts, None);
        }

        let voice = voice.clone();
        let transcribing = AbortOnDropHandle::new(tokio::spawn(async move {
            join_all(heard.iter().map(|file| async {
                let said = transcribe(voice.as_deref()?, file).await?;
                Some(attachments::transcript(&handed(file), Some(&said)))
            }))
            .await
        }));
        (parts, Some(transcribing))
    }

    async fn read_pictures(
        &self,
        text: &str,
        uris: &[String],
    ) -> (Vec<ContentPart>, Option<InWords>) {
        let pictures = images::previews(uris).await;

        if pictures.is_empty() {
            return (Vec::new(), None);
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
            return (parts, describing);
        }

        let mut descriptions = match describer {
            Some(describer) => describer.describe_all(&pictures, text).await,
            None => Vec::new(),
        };
        descriptions.resize(pictures.len(), None);
        (images::described(&descriptions), None)
    }
}

/// What the model reads later of `pictures` and `files` whose turn was stopped
/// before they were read.
pub(super) fn unread(pictures: &[String], files: &[Upload]) -> Vec<ContentPart> {
    let mut parts = images::described(&vec![None; pictures.len()]);
    parts.extend(files.iter().map(|file| {
        let handed = handed(file);
        text_part(match handed.audio() {
            Some(_) => attachments::transcript(&handed, None),
            None => attachments::describe(&handed),
        })
    }));
    parts
}

fn handed(file: &Upload) -> Handed<'_> {
    Handed {
        name: &file.name,
        mime: &file.mime,
        data: &file.data,
    }
}

fn text_part(text: String) -> ContentPart {
    ContentPart::Text { text }
}

/// The words said in the audio `file`; `None` when there are none or they
/// could not be made out.
async fn transcribe(voice: &Voice, file: &Upload) -> Option<String> {
    let media_type = handed(file).audio()?.media_type();

    match voice.transcribe_file(&file.data, media_type).await {
        Ok(said) => Some(said),
        Err(error) => {
            log::warn!("unable to transcribe an attached recording: {error}");
            None
        }
    }
}

/// What `describing` comes to, or nothing when it failed.
async fn in_words(describing: Option<InWords>) -> Vec<Option<String>> {
    let Some(describing) = describing else {
        return Vec::new();
    };

    describing.await.unwrap_or_else(|error| {
        log::warn!("describing attachments failed: {error}");
        Vec::new()
    })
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
        let owned = pictures.to_vec();
        let saved = match tokio::task::spawn_blocking(move || images::pictures(&owned)).await {
            Ok(decoded) => user.save_pictures(of, &decoded).await,
            Err(error) => Err(error.into()),
        };

        match saved {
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
