//! HTML dashboards and the HTML files of a chat: web pages shown in a frame of their own.
//!
//! A page is served from `thingyboard://localhost/<key>/`, an origin apart from the app's, in
//! a frame sandboxed to scripts and forms. It may reach the internet, and it reaches neither
//! the app's window nor its commands. The app's own scripts carry the key to those commands,
//! and the webview gives them to whatever its main frame shows, so a page must never load
//! there: each key loads its page once, in the frame it was made for ([`Frames::claim`]).

use crate::{
    error::{DesktopError, Result},
    thingy::{Service, Thingy},
};
use percent_encoding::percent_decode_str;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};
use tauri::{
    AppHandle, Manager, Runtime, UriSchemeContext, UriSchemeResponder,
    http::{Request, Response, StatusCode, header},
};
use thingy_desktop_core::chat::files;
use thingy_proto::{ApiError, GetDashboardFile, QueryDashboardData};
use url::Url;
use uuid::Uuid;

/// The scheme pages are served on.
pub(crate) const SCHEME: &str = "thingyboard";
/// The page a dashboard starts from.
const INDEX: &str = "index.html";
/// The script that gives a page its data, served from the app and not from the folder.
const BRIDGE: &str = "thingy.js";
/// Where the build puts that script among the app's own files.
const BRIDGE_ASSET: &str = "dashboard-bridge.js";
/// What a page may load: anything on the web, and its own folder. The app's own schemes are
/// left out, and so are frames, which the window's navigation rule refuses anyway.
const POLICY: &str = "default-src * thingyboard: data: blob: 'unsafe-inline' 'unsafe-eval'; \
                      frame-src 'none'; object-src 'none'; base-uri 'none'";
/// Frames whose pages keep loading files. The oldest closed long ago.
const KEPT_FRAMES: usize = 64;

/// The frames opened for pages.
pub(crate) static FRAMES: LazyLock<Frames> = LazyLock::new(Frames::default);

/// What a frame shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    /// The folder of the dashboard with this ID.
    Dashboard(String),
    /// One HTML file, in the app's cache.
    File(PathBuf),
}

/// One frame opened for a page.
#[derive(Debug)]
struct Frame {
    key: Uuid,
    page: Page,
    /// Whether its page already loaded.
    loaded: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Frames(Mutex<VecDeque<Frame>>);

impl Frames {
    /// Makes the address of a new frame for `page`.
    fn open(&self, page: Page) -> String {
        let key = Uuid::new_v4();
        let mut frames = self.0.lock().unwrap_or_else(PoisonError::into_inner);

        while frames.len() >= KEPT_FRAMES {
            frames.pop_front();
        }

        frames.push_back(Frame {
            key,
            page,
            loaded: false,
        });
        format!("{SCHEME}://localhost/{key}/{INDEX}")
    }

    /// Whether `url` is a page's address that has not loaded yet. It is used up.
    pub(crate) fn claim(&self, url: &Url) -> bool {
        if url.scheme() != SCHEME || url.host_str() != Some("localhost") {
            return false;
        }

        let Some((key, INDEX)) = split(url.path()) else {
            return false;
        };
        let mut frames = self.0.lock().unwrap_or_else(PoisonError::into_inner);

        match frames.iter_mut().find(|frame| frame.key == key) {
            Some(frame) => !std::mem::replace(&mut frame.loaded, true),
            None => false,
        }
    }

    /// What the frame `key` shows.
    fn page(&self, key: Uuid) -> Option<Page> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|frame| frame.key == key)
            .map(|frame| frame.page.clone())
    }
}

/// The key and the file's path in `/<key>/<path>`.
fn split(path: &str) -> Option<(Uuid, &str)> {
    let (key, file) = path.strip_prefix('/')?.split_once('/')?;
    Some((Uuid::parse_str(key).ok()?, file))
}

/// The address to load the page of dashboard `id` from, in one new frame.
#[tauri::command]
pub fn open_dashboard_page(id: String) -> Result<String> {
    // WebView2 runs the app's scripts in every frame, so there a page could reach the app.
    if cfg!(target_os = "windows") {
        return Err(DesktopError::BadRequest(
            "Web page dashboards do not open on Windows yet. Ask Thingy to rebuild this one with \
             OpenUI."
                .into(),
        ));
    }

    Ok(FRAMES.open(Page::Dashboard(id)))
}

/// The address to load the HTML file `id` of a chat from, in one new frame. `None` where the
/// webview gives the app's scripts to every frame, so that a page's own could reach the app:
/// there the window shows it with its scripts off.
#[tauri::command]
pub async fn open_file_page(
    app: AppHandle,
    thingy: Service<'_>,
    id: String,
    name: String,
    mime: Option<String>,
) -> Result<Option<String>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }

    let cache = app.path().app_cache_dir().map_err(anyhow::Error::from)?;
    let file = files::cached_file(&thingy, &cache, &id, &name, mime.as_deref()).await?;
    Ok(Some(FRAMES.open(Page::File(file))))
}

/// Runs the query dashboard `id` declared as `name`, for its page.
#[tauri::command]
pub async fn query_dashboard_data(thingy: Service<'_>, id: String, name: String) -> Result<String> {
    match thingy.call(QueryDashboardData { id, name }).await {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}

/// Answers a page's request for a file.
pub(crate) fn serve<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = context.app_handle().clone();

    tauri::async_runtime::spawn(async move {
        responder.respond(answer(&app, request.uri().path()).await);
    });
}

async fn answer<R: Runtime>(app: &AppHandle<R>, path: &str) -> Response<Vec<u8>> {
    let asked = split(path).and_then(|(key, file)| {
        let file = percent_decode_str(file).decode_utf8().ok()?.into_owned();
        Some((FRAMES.page(key)?, file))
    });
    let Some((page, file)) = asked else {
        return refused(StatusCode::NOT_FOUND, "Not found");
    };
    let dashboard = match page {
        Page::Dashboard(id) => id,
        Page::File(path) => return html_file(&path, &file).await,
    };

    if file == BRIDGE {
        return match app.asset_resolver().get(BRIDGE_ASSET.to_owned()) {
            Some(script) => found(&file, script.bytes),
            None => refused(StatusCode::NOT_FOUND, "Not found"),
        };
    }

    let Some(thingy) = app.try_state::<Arc<Thingy>>() else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, "Not connected");
    };

    match download(&thingy, &dashboard, &file).await {
        Ok(data) => found(&file, data),
        Err(DesktopError::Api(ApiError::NotFound {})) => {
            refused(StatusCode::NOT_FOUND, "This file is not in the dashboard")
        }
        Err(error) => {
            log::warn!("dashboard page: {error}");
            refused(
                StatusCode::BAD_GATEWAY,
                "The server did not send this file. Try Refresh.",
            )
        }
    }
}

/// The HTML file at `path`, which has no other files with it.
async fn html_file(path: &Path, asked: &str) -> Response<Vec<u8>> {
    if asked != INDEX {
        return refused(StatusCode::NOT_FOUND, "Not found");
    }

    match tokio::fs::read(path).await {
        // Other encodings are for the page to name.
        Ok(data) if std::str::from_utf8(&data).is_err() => {
            respond(StatusCode::OK, "text/html", data)
        }
        Ok(data) => found(INDEX, data),
        Err(error) => {
            log::warn!("file page: {error}");
            refused(StatusCode::NOT_FOUND, "This file is no longer here")
        }
    }
}

/// Every part of the file at `path` in the folder of `dashboard`.
async fn download(thingy: &Thingy, dashboard: &str, path: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();

    loop {
        let part = thingy
            .call(GetDashboardFile {
                id: dashboard.to_owned(),
                path: path.to_owned(),
                offset: data.len() as u64,
            })
            .await?;
        let ended = part.data.is_empty();
        data.extend(part.data);

        if data.len() as u64 >= part.size {
            return Ok(data);
        }

        if ended {
            return Err(DesktopError::BadRequest(
                "the file changed while it was read".into(),
            ));
        }
    }
}

fn found(file: &str, data: Vec<u8>) -> Response<Vec<u8>> {
    let mime = mime_guess::from_path(file).first_or_octet_stream();
    let mime = match mime.type_() {
        mime_guess::mime::TEXT => format!("{}; charset=utf-8", mime.essence_str()),
        _ => mime.essence_str().to_owned(),
    };

    respond(StatusCode::OK, &mime, data)
}

fn refused(status: StatusCode, why: &str) -> Response<Vec<u8>> {
    respond(status, "text/plain; charset=utf-8", why.into())
}

fn respond(status: StatusCode, mime: &str, data: Vec<u8>) -> Response<Vec<u8>> {
    let mut response = Response::new(data);
    *response.status_mut() = status;
    let headers = response.headers_mut();

    for (name, value) in [
        (header::CONTENT_TYPE, mime),
        // The sandbox gives the page an origin of its own, so even its folder is another's.
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        (header::CACHE_CONTROL, "no-store"),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        if let Ok(value) = header::HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    }

    response
}

#[cfg(test)]
#[path = "../tests/settings_dashboard_pages.rs"]
mod tests;
