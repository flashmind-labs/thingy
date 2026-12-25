//! Serves the built Thingy web app bundle from a configured folder.

use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use std::{
    path::{Component, Path as FsPath, PathBuf},
    sync::Arc,
};
use tokio::fs;

struct WebFiles {
    root: PathBuf,
    index: String,
}

/// Routes that serve the built web app bundle at `/` and any non-API path.
pub fn routes(dir: PathBuf) -> Router {
    let root = dir.canonicalize().unwrap_or(dir);
    let index = if root.join("web.html").is_file() {
        "web.html".to_owned()
    } else if root.join("center.html").is_file() {
        "center.html".to_owned()
    } else {
        "index.html".to_owned()
    };
    let state = Arc::new(WebFiles { root, index });
    Router::new()
        .route("/", get(serve_index))
        .route("/{*path}", get(serve_path))
        .with_state(state)
}

async fn serve_index(State(files): State<Arc<WebFiles>>) -> Response {
    serve_file(&files.root, &files.root.join(&files.index)).await
}

async fn serve_path(State(files): State<Arc<WebFiles>>, Path(path): Path<String>) -> Response {
    let Some(candidate) = safe_join(&files.root, &path) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    if candidate.is_file() {
        return serve_file(&files.root, &candidate).await;
    }

    // SPA fallback for client-side routes without a file extension.
    if !path.contains('.') {
        return serve_file(&files.root, &files.root.join(&files.index)).await;
    }

    StatusCode::NOT_FOUND.into_response()
}

fn safe_join(root: &FsPath, relative: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();

    for component in FsPath::new(relative).components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    Some(out)
}

async fn serve_file(root: &FsPath, path: &FsPath) -> Response {
    let Ok(canonical) = path.canonicalize() else {
        return StatusCode::NOT_FOUND.into_response();
    };

    if !canonical.starts_with(root) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let Ok(bytes) = fs::read(&canonical).await else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let mime = mime_guess::from_path(&canonical)
        .first_or_octet_stream()
        .to_string();
    let cache = if canonical.extension().and_then(|e| e.to_str()) == Some("html") {
        "no-cache"
    } else {
        "public, max-age=300"
    };

    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_str(&mime)
                    .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        ],
        bytes,
    )
        .into_response()
}
