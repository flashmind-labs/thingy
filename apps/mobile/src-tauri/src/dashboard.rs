//! HTML dashboards on Android: a WebView apart from the app (`android/DashboardPlugin.kt`) shows
//! the page. It hands over what the page asks as it came; it is checked and answered here. The
//! dashboard is the one the app opened, so a page cannot name another.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tauri::{AppHandle, Wry, ipc::Channel, plugin::TauriPlugin};
use url::Url;

/// The script a page loads as `thingy.js`, served from the app and not from the folder.
const BRIDGE: &str = "thingy.js";
const MAX_PATH: usize = 512;
const MAX_NAME: usize = 256;
const MAX_URL: usize = 8192;

/// The skin's colors and fonts, as the app draws them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Theme {
    dark: bool,
    tokens: BTreeMap<String, String>,
}

/// What a page asks of the app.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum PageRequest {
    #[serde(rename = "thingy-ready")]
    Ready {},
    #[serde(rename = "thingy-data")]
    Data { call: u64, name: String },
    #[serde(rename = "thingy-json")]
    Json { call: u64, url: String },
    #[serde(rename = "thingy-open")]
    Open { url: String },
}

impl PageRequest {
    /// The request in `message`, or None for anything else a page posts.
    fn parse(message: &str) -> Option<Self> {
        let request = serde_json::from_str(message).ok()?;
        let valid = match &request {
            Self::Ready {} => true,
            Self::Data { name, .. } => !name.is_empty() && name.len() <= MAX_NAME,
            Self::Json { url, .. } | Self::Open { url } => is_web_link(url),
        };

        valid.then_some(request)
    }
}

fn is_web_link(url: &str) -> bool {
    url.len() <= MAX_URL
        && Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// Whether `path` names a file inside the dashboard's folder.
fn is_file_path(path: &str) -> bool {
    path.len() <= MAX_PATH
        && !path.contains(['\\', '\0'])
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Shows the page of dashboard `id`.
#[tauri::command]
pub(super) async fn open_dashboard_page(
    app: AppHandle<Wry>,
    id: String,
    title: String,
    theme: Theme,
    chat: Channel<()>,
) -> tauri::Result<()> {
    #[cfg(target_os = "android")]
    return Ok(native::open(app, id, title, theme, chat).await?);

    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, id, title, theme, chat);
        Err(anyhow::anyhow!("Web page dashboards do not open on this device").into())
    }
}

pub(super) fn init() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("dashboard")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            native::register(_app, _api)?;

            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
mod native {
    use super::{BRIDGE, PageRequest, Theme, is_file_path};
    use crate::Phone;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::Deserialize;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use tauri::{
        AppHandle, Manager, Wry,
        ipc::Channel,
        plugin::{PluginApi, PluginHandle},
    };
    use thingy_proto::{ApiError, Call, GetDashboardFile, QueryDashboardData, QueryDashboardTool};
    use uuid::Uuid;

    struct Native(PluginHandle<Wry>);

    /// One opening of one dashboard's page.
    struct Page {
        app: AppHandle<Wry>,
        id: Uuid,
        dashboard: String,
        theme: Theme,
        /// Told when the user asks for the dashboard's chat.
        chat: Channel<()>,
    }

    /// What the WebView reports.
    #[derive(Deserialize)]
    #[serde(tag = "event", rename_all = "lowercase")]
    enum Event {
        File { request: u32, path: String },
        Message { data: String },
        Chat {},
    }

    pub(super) fn register(
        app: &AppHandle<Wry>,
        api: PluginApi<Wry, ()>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let handle = api.register_android_plugin("app.thingy.mobile", "DashboardPlugin")?;
        app.manage(Native(handle));
        Ok(())
    }

    pub(super) async fn open(
        app: AppHandle<Wry>,
        dashboard: String,
        title: String,
        theme: Theme,
        chat: Channel<()>,
    ) -> anyhow::Result<()> {
        let dark = theme.dark;
        let page = Arc::new(Page {
            app,
            id: Uuid::new_v4(),
            dashboard,
            theme,
            chat,
        });
        let id = page.id;
        let opened = page.clone();
        let events: Channel = Channel::new(move |body| {
            let event = body.deserialize::<Event>()?;
            let page = page.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = page.handle(event).await {
                    eprintln!("dashboard page: {error:#}");
                }
            });
            Ok(())
        });

        opened
            .tell(
                "open",
                json!({ "page": id, "title": title, "dark": dark, "events": events }),
            )
            .await
    }

    impl Page {
        async fn tell(&self, command: &str, payload: Value) -> anyhow::Result<()> {
            self.app
                .state::<Native>()
                .0
                .run_mobile_plugin_async::<()>(command, payload)
                .await?;

            Ok(())
        }

        async fn handle(&self, event: Event) -> anyhow::Result<()> {
            match event {
                Event::Chat {} => Ok(self.chat.send(())?),
                Event::File { request, path } => {
                    let (status, mime, data) = self.file(&path).await;
                    let data = STANDARD.encode(data);
                    self.tell(
                        "file",
                        json!({ "page": self.id, "request": request, "status": status, "mime": mime, "data": data }),
                    )
                    .await
                }
                Event::Message { data } => match PageRequest::parse(&data) {
                    Some(request) => self.answer(request).await,
                    None => Ok(()),
                },
            }
        }

        async fn answer(&self, request: PageRequest) -> anyhow::Result<()> {
            let (call, answer) = match request {
                PageRequest::Ready {} => {
                    return self
                        .post(json!({ "kind": "thingy-theme", "theme": self.theme }))
                        .await;
                }
                PageRequest::Open { url } => {
                    return self
                        .tell("link", json!({ "page": self.id, "url": url }))
                        .await;
                }
                PageRequest::Data { call, name } => {
                    let request = QueryDashboardData {
                        id: self.dashboard.clone(),
                        name,
                    };
                    (call, self.query(request).await)
                }
                PageRequest::Json { call, url } => {
                    let request = QueryDashboardTool {
                        tool: "fetch_json".into(),
                        arguments: json!({ "url": url }).to_string(),
                    };
                    (call, self.query(request).await)
                }
            };

            self.post(match answer {
                Ok(json) => json!({ "kind": "thingy-answer", "call": call, "ok": true, "json": json }),
                Err(error) => {
                    json!({ "kind": "thingy-answer", "call": call, "ok": false, "error": error.to_string() })
                }
            })
            .await
        }

        /// A query for the page. It may take longer than a read, and is not sent twice.
        async fn query<R: Call<Reply = String> + Sync>(
            &self,
            request: R,
        ) -> anyhow::Result<String> {
            self.app.state::<Phone>().current()?.call(&request).await
        }

        async fn post(&self, message: Value) -> anyhow::Result<()> {
            self.tell(
                "post",
                json!({ "page": self.id, "message": message.to_string() }),
            )
            .await
        }

        /// The status, type and content to answer a request for `path` with.
        async fn file(&self, path: &str) -> (u16, String, Vec<u8>) {
            let refused = |status, why: &str| (status, "text/plain".to_owned(), why.into());
            let mime = mime_guess::from_path(path)
                .first_or_octet_stream()
                .essence_str()
                .to_owned();

            if path == BRIDGE {
                return match self
                    .app
                    .asset_resolver()
                    .get("dashboard-bridge.js".to_owned())
                {
                    Some(script) => (200, mime, script.bytes),
                    None => refused(404, "Not found"),
                };
            }

            if !is_file_path(path) {
                return refused(404, "Not found");
            }

            match self.download(path).await {
                Ok(data) => (200, mime, data),
                Err(error) if matches!(error.downcast_ref(), Some(ApiError::NotFound {})) => {
                    refused(404, "This file is not in the dashboard")
                }
                Err(error) => {
                    eprintln!("dashboard page: {error:#}");
                    refused(
                        502,
                        "The server did not send this file. Open the dashboard again.",
                    )
                }
            }
        }

        /// Every part of the file at `path` in the dashboard's folder.
        async fn download(&self, path: &str) -> anyhow::Result<Vec<u8>> {
            let phone = self.app.state::<Phone>();
            let mut data = Vec::new();

            loop {
                let part = phone
                    .read(&GetDashboardFile {
                        id: self.dashboard.clone(),
                        path: path.to_owned(),
                        offset: data.len() as u64,
                    })
                    .await?;
                let ended = part.data.is_empty();
                data.extend(part.data);

                if data.len() as u64 >= part.size {
                    return Ok(data);
                }

                anyhow::ensure!(!ended, "the file changed while it was read");
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/dashboard.rs"]
mod tests;
