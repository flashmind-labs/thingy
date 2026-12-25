//! Keep app windows on the bundled UI and deny web popups.

use crate::settings::dashboard_pages::FRAMES;
use tauri::{Manager, Runtime, WebviewWindowBuilder, webview::NewWindowResponse};
use url::Url;

pub(crate) fn guard<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    builder
        .on_navigation(allowed)
        .on_new_window(|_, _| NewWindowResponse::Deny)
}

fn allowed(url: &Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return false;
    }
    // A dashboard's page, once, in the frame opened for it.
    if FRAMES.claim(url) {
        return true;
    }

    // WebKit also sends iframe navigations here. Hidden previews navigate
    // to about:blank to stop their scripts, and a frame that carries its own
    // page loads about:srcdoc.
    if matches!(url.as_str(), "about:blank" | "about:srcdoc") {
        return true;
    }

    let app_origin = if cfg!(target_os = "windows") {
        url.scheme() == "http" && url.host_str() == Some("tauri.localhost")
    } else {
        url.scheme() == "tauri" && url.host_str() == Some("localhost")
    };
    // WebKit asks about the sandboxed diagram iframe as well as app windows.
    app_origin
        && matches!(
            url.path(),
            "" | "/"
                | "/index.html"
                | "/center.html"
                | "/avatar.html"
                | "/overlay.html"
                | "/diagrams/index.html"
                | "/diagrams/scene3d.html"
        )
}

#[cfg(test)]
#[path = "tests/navigation.rs"]
mod tests;
