//! The page behind a share link (`GET /s`). It hands the ticket in the link's
//! fragment, which no browser sends to a server, to the app. It answers the same to
//! everyone and says nothing of shares or of this server.

use axum::{
    http::{HeaderName, HeaderValue, header},
    response::{Html, IntoResponse},
};

const PAGE: &str = include_str!("share_page.html");

/// The page shares its origin with the web app, so it runs its own script alone,
/// by its hash, and loads nothing.
const POLICY: &str = "default-src 'none'; script-src 'sha256-rR3Fq67QTmHtqrk6zpWqjZkM4EDWDkEK30cZzPtl5ig='; style-src 'sha256-vYLFnIDlcf1sLQADZKqJeFbehvWQ7xsvXO851hxl8zE='; img-src data:; connect-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'";

pub(super) async fn page() -> impl IntoResponse {
    let headers = [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // A proxy that puts something in the page would break its policy.
        (header::CACHE_CONTROL, "no-store, no-transform"),
        (HeaderName::from_static("x-robots-tag"), "noindex"),
    ];
    (
        headers.map(|(name, value)| (name, HeaderValue::from_static(value))),
        Html(PAGE),
    )
}
