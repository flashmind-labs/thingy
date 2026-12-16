//! Posts a report zip to the server, signed by the device key.

use iroh::SecretKey;
use reqwest::header::CONTENT_TYPE;
use std::env::{self, VarError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thingy_proto::ApiError;
use thingy_proto::report::{
    KEY_HEADER, PATH, Receipt, SIGNATURE_HEADER, TIME_HEADER, signed_message,
};
use thiserror::Error;
use url::{ParseError, Url};

#[derive(Debug, Error)]
pub enum SendError {
    /// The server's `ApiError` text.
    #[error("{0}")]
    Refused(String),
    #[error("could not reach Thingy: {0}")]
    Net(#[from] reqwest::Error),
    /// A reply that is not Thingy's: nothing answers reports at that address yet.
    #[error("Problem reports are not available yet.")]
    Unavailable,
    #[error("THINGY_REPORT_URL is not a URL: {0}")]
    Url(String),
    /// Neither `THINGY_REPORT_URL` nor an http server address is set.
    #[error("Set THINGY_REPORT_URL to the server that takes problem reports.")]
    NoServer,
}

/// How long a report may take to post, the server's answer included.
const SEND_LIMIT: Duration = Duration::from_secs(60);

/// Where reports go: `THINGY_REPORT_URL` when set, else the server
/// `THINGY_SERVER_URL` names, as the app was started or else as it was built.
/// `NoServer` when none is set.
pub fn server_url() -> Result<Url, SendError> {
    let url = match env::var("THINGY_REPORT_URL") {
        Ok(url) => url,
        Err(VarError::NotPresent) => {
            let started_with = env::var("THINGY_SERVER_URL").ok();
            named_server(started_with, option_env!("THINGY_SERVER_URL"))
                .ok_or(SendError::NoServer)?
        }
        Err(e) => return Err(SendError::Url(e.to_string())),
    };
    Url::parse(&url).map_err(|e: ParseError| SendError::Url(e.to_string()))
}

/// The server the app uses, when a report can be posted to it: the address
/// it was started with before the one built in. None when neither is set,
/// and for a server reached by its iroh endpoint id (`iroh:...`), which has
/// no URL to post to.
fn named_server(started_with: Option<String>, built_with: Option<&str>) -> Option<String> {
    started_with
        .filter(|url| !url.trim().is_empty())
        .or_else(|| built_with.map(str::to_owned))
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
}

/// Posts `body` to `base` + `/v1/reports`, signed by `key`.
pub async fn send(base: &Url, body: Vec<u8>, key: &SecretKey) -> Result<Receipt, SendError> {
    // A clock before 1970 signs time 0, which the server refuses as off.
    let at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    let signature = key.sign(&signed_message(&body, at_ms));
    let url = format!("{}{PATH}", base.as_str().trim_end_matches('/'));
    let reply = thingy_proto::https::client()
        .timeout(SEND_LIMIT)
        .build()?
        .post(url)
        .header(CONTENT_TYPE, "application/zip")
        .header(KEY_HEADER, key.public().to_string())
        .header(TIME_HEADER, at_ms.to_string())
        .header(SIGNATURE_HEADER, hex::encode(signature.to_bytes()))
        .body(body)
        .send()
        .await?;
    let status = reply.status();
    let bytes = reply.bytes().await?;

    if status.is_success() {
        return rmp_serde::from_slice(&bytes).map_err(|_| SendError::Unavailable);
    }

    match rmp_serde::from_slice::<ApiError>(&bytes) {
        Ok(ApiError::BadRequest { message } | ApiError::Conflict { message }) => {
            Err(SendError::Refused(message))
        }
        Ok(other) => Err(SendError::Refused(other.to_string())),
        Err(_) => Err(SendError::Unavailable),
    }
}

#[cfg(test)]
#[path = "tests/send.rs"]
mod tests;
