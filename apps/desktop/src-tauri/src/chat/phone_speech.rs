//! Dictation written on the phone by the system's own recognizer, which takes
//! the page's recording. The sound stays on the phone. The Android side is
//! `SpeechPlugin.kt` in the phone app.

use crate::{
    error::{DesktopError, Result},
    thingy::Service,
    voice::audio::MicChunk,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::AppHandle;
use thingy_desktop_core::state::SpeechLanguage;
use tokio::{
    sync::mpsc,
    time::{Instant, sleep},
};

/// How long a download the phone put off is watched, and how often.
const DOWNLOAD_WAIT: Duration = Duration::from_secs(60);
const DOWNLOAD_CHECK: Duration = Duration::from_secs(2);
const NO_DOWNLOAD: &str = "The language did not download. Pick it to try again.";

/// Where the phone's dictation is written, and the languages it can write
/// itself.
#[derive(Debug, Serialize)]
pub(crate) struct PhoneDictation {
    /// The language the phone writes; `None` while the server writes.
    language: Option<SpeechLanguage>,
    languages: Vec<PhoneLanguage>,
}

#[derive(Debug, Serialize)]
pub(crate) struct PhoneLanguage {
    language: SpeechLanguage,
    /// On the phone; the others download when picked.
    installed: bool,
}

/// What the recognizer says while a dictation runs.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum Heard {
    Ready,
    /// Words that may still change, replacing the last ones.
    Partial {
        text: String,
    },
    /// Settled words, in place of the last partial ones.
    Words {
        text: String,
    },
    Done,
    Failed {
        reason: Failure,
        code: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Failure {
    /// Nobody said anything.
    Silence,
    /// The language is not on the phone.
    Language,
    Busy,
    Microphone,
    Other,
}

/// The dictation setting; `None` where the phone cannot write speech itself.
#[tauri::command]
pub(crate) async fn phone_dictation(
    app: AppHandle,
    thingy: Service<'_>,
) -> Result<Option<PhoneDictation>> {
    let language = thingy.dictation_language();

    Ok(platform::languages(&app)
        .await?
        .map(|languages| PhoneDictation {
            language,
            languages,
        }))
}

/// Dictation is written on the phone in `language` from now on, or on the
/// server for `None`.
#[tauri::command]
pub(crate) fn set_phone_dictation(thingy: Service<'_>, language: Option<SpeechLanguage>) {
    thingy.set_dictation_language(language);
}

/// Downloads `language` to the phone, which asks the user first. Answers
/// whether it is there: the phone may put the download off.
#[tauri::command]
pub(crate) async fn download_speech_language(
    app: AppHandle,
    language: SpeechLanguage,
) -> Result<bool> {
    let ready = platform::download(&app, &language).await.map_err(|e| {
        log::warn!("a speech language did not download: {e}");
        DesktopError::BadRequest(NO_DOWNLOAD.to_owned())
    })?;
    if ready {
        return Ok(true);
    }

    // A phone that puts it off often starts at once, and does not say so.
    let gives_up = Instant::now() + DOWNLOAD_WAIT;
    while Instant::now() < gives_up {
        sleep(DOWNLOAD_CHECK).await;
        let languages = platform::languages(&app).await?.unwrap_or_default();

        if languages
            .iter()
            .any(|known| known.installed && known.language == language)
        {
            return Ok(true);
        }
    }

    Ok(false)
}

/// A dictation the phone is writing. Dropping it lets go of the recognizer.
pub(super) struct Recognizer {
    app: AppHandle,
    id: u64,
}

impl Recognizer {
    /// Starts writing `language`; what it hears comes back in order.
    pub(super) async fn start(
        app: &AppHandle,
        language: &SpeechLanguage,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Heard>)> {
        let (heard, events) = mpsc::unbounded_channel();
        // Made first, so one that is dropped while it starts lets go too.
        let recognizer = Self {
            app: app.clone(),
            id: platform::next_id(),
        };
        platform::start(app, recognizer.id, language, heard).await?;

        Ok((recognizer, events))
    }

    pub(super) async fn hear(&self, chunk: MicChunk) -> Result<()> {
        platform::audio(&self.app, self.id, chunk.pcm).await
    }

    /// The speech ended; its last words still come.
    pub(super) async fn finish(&self) -> Result<()> {
        platform::finish(&self.app, self.id).await
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        platform::release(self.app.clone(), self.id);
    }
}

#[cfg(target_os = "android")]
pub(crate) use platform::init;

#[cfg(target_os = "android")]
mod platform {
    use super::{Heard, PhoneLanguage};
    use crate::error::Result;
    use anyhow::Context;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Serialize, de::DeserializeOwned};
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tauri::{
        AppHandle, Manager, Wry,
        ipc::{Channel, InvokeResponseBody},
        plugin::{Builder, PluginHandle, TauriPlugin},
    };
    use thingy_desktop_core::state::SpeechLanguage;
    use tokio::sync::mpsc::UnboundedSender;

    struct Native(PluginHandle<Wry>);

    #[derive(Deserialize)]
    struct Languages {
        supported: bool,
        #[serde(default)]
        installed: Vec<SpeechLanguage>,
        #[serde(default)]
        downloadable: Vec<SpeechLanguage>,
    }

    #[derive(Deserialize)]
    struct Download {
        ready: bool,
    }

    #[derive(Serialize)]
    struct Start<'a> {
        id: u64,
        language: &'a SpeechLanguage,
        events: Channel,
    }

    pub(crate) fn init() -> TauriPlugin<Wry> {
        Builder::new("speech")
            .setup(|app, api| {
                let native = api.register_android_plugin("app.thingy.mobile", "SpeechPlugin")?;
                app.manage(Native(native));

                Ok(())
            })
            .build()
    }

    pub(super) fn next_id() -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

    async fn ask<T: DeserializeOwned>(
        app: &AppHandle,
        command: &str,
        args: impl Serialize,
    ) -> Result<T> {
        let answer = app
            .state::<Native>()
            .0
            .run_mobile_plugin_async(command, args)
            .await
            .with_context(|| format!("the phone's speech recognition refused {command}"))?;

        Ok(answer)
    }

    pub(super) async fn languages(app: &AppHandle) -> Result<Option<Vec<PhoneLanguage>>> {
        let known: Languages = ask(app, "languages", json!({})).await?;
        if !known.supported {
            return Ok(None);
        }

        let more = known
            .downloadable
            .into_iter()
            .filter(|language| !known.installed.contains(language))
            .map(|language| PhoneLanguage {
                language,
                installed: false,
            })
            .collect::<Vec<_>>();
        let installed = known.installed.into_iter().map(|language| PhoneLanguage {
            language,
            installed: true,
        });

        Ok(Some(installed.chain(more).collect()))
    }

    pub(super) async fn download(app: &AppHandle, language: &SpeechLanguage) -> Result<bool> {
        let download: Download = ask(app, "download", json!({ "language": language })).await?;

        Ok(download.ready)
    }

    pub(super) async fn start(
        app: &AppHandle,
        id: u64,
        language: &SpeechLanguage,
        heard: UnboundedSender<Heard>,
    ) -> Result<()> {
        let events = Channel::new(move |body| {
            if let InvokeResponseBody::Json(event) = body {
                match serde_json::from_str(&event) {
                    // A dictation that ended hears nothing more.
                    Ok(event) => drop(heard.send(event)),
                    Err(e) => log::warn!("the phone's speech recognition said something odd: {e}"),
                }
            }
            Ok(())
        });

        ask::<serde_json::Value>(
            app,
            "start",
            Start {
                id,
                language,
                events,
            },
        )
        .await?;
        Ok(())
    }

    pub(super) async fn audio(app: &AppHandle, id: u64, pcm: Vec<u8>) -> Result<()> {
        let pcm = STANDARD.encode(pcm);
        ask::<serde_json::Value>(app, "audio", json!({ "id": id, "pcm": pcm })).await?;
        Ok(())
    }

    pub(super) async fn finish(app: &AppHandle, id: u64) -> Result<()> {
        ask::<serde_json::Value>(app, "finish", json!({ "id": id })).await?;
        Ok(())
    }

    pub(super) fn release(app: AppHandle, id: u64) {
        tauri::async_runtime::spawn(async move {
            if let Err(e) = ask::<serde_json::Value>(&app, "release", json!({ "id": id })).await {
                log::warn!("{e}");
            }
        });
    }
}

#[cfg(not(target_os = "android"))]
mod platform {
    use super::{Heard, PhoneLanguage};
    use crate::error::{DesktopError, Result};
    use tauri::AppHandle;
    use thingy_desktop_core::state::SpeechLanguage;
    use tokio::sync::mpsc::UnboundedSender;

    fn only_android<T>() -> Result<T> {
        Err(DesktopError::BadRequest(
            "Only an Android phone writes speech itself.".to_owned(),
        ))
    }

    pub(super) fn next_id() -> u64 {
        0
    }

    pub(super) async fn languages(_app: &AppHandle) -> Result<Option<Vec<PhoneLanguage>>> {
        Ok(None)
    }

    pub(super) async fn download(_app: &AppHandle, _language: &SpeechLanguage) -> Result<bool> {
        only_android()
    }

    pub(super) async fn start(
        _app: &AppHandle,
        _id: u64,
        _language: &SpeechLanguage,
        _heard: UnboundedSender<Heard>,
    ) -> Result<()> {
        only_android()
    }

    pub(super) async fn audio(_app: &AppHandle, _id: u64, _pcm: Vec<u8>) -> Result<()> {
        only_android()
    }

    pub(super) async fn finish(_app: &AppHandle, _id: u64) -> Result<()> {
        only_android()
    }

    pub(super) fn release(_app: AppHandle, _id: u64) {}
}
