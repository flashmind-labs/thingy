//! A key nobody linked: it may only join with a code, as a device of the account that showed
//! it or as a person with an account of their own.

use crate::{
    api::retired::no_website_sign_in,
    app::App,
    protocol::{
        ApiError, DeviceKind, JoinAccount, JoinPreview, Op, PeekInvite, Platform, http, link,
    },
    store::NewKey,
};
use iroh::EndpointId;
use serde::{Serialize, de::DeserializeOwned};
use std::sync::Arc;

/// Answers a guest's request `op`; any other than joining is refused.
pub(crate) async fn call(
    app: &Arc<App>,
    key: EndpointId,
    platform: Option<Platform>,
    op: Op,
    body: &[u8],
) -> Result<Vec<u8>, ApiError> {
    match op {
        Op::PeekInvite => {
            let PeekInvite { code } = decode(body)?;
            encode(&peek(app, &code).await?)
        }
        // Apps released with website sign-in still ask.
        Op::StartLogin | Op::CompleteLogin => Err(no_website_sign_in()),
        Op::JoinAccount => {
            let JoinAccount { code } = decode(body)?;
            join(app, key, platform, &code).await?;
            encode(&())
        }
        _ => Err(ApiError::Unauthorized {}),
    }
}

fn decode<R: DeserializeOwned>(body: &[u8]) -> Result<R, ApiError> {
    http::decode(body).map_err(|e| ApiError::bad_request(e.to_string()))
}

fn encode<T: Serialize>(reply: &T) -> Result<Vec<u8>, ApiError> {
    http::encode(reply).map_err(|_| ApiError::Internal {})
}

async fn peek(app: &App, code: &str) -> Result<JoinPreview, ApiError> {
    let code = link::join_code(code).ok_or_else(|| ApiError::bad_request("not a join code"))?;

    if let Some(inviter) = app.store.peek_invite(&code).await.map_err(internal)? {
        return Ok(JoinPreview {
            name: inviter.name,
            kind: inviter.kind,
            member: None,
        });
    }

    let member = app
        .store
        .peek_member_invite(&code)
        .await
        .map_err(internal)?
        .ok_or(ApiError::NotFound {})?;
    Ok(JoinPreview {
        name: app.instance().name().to_owned(),
        kind: DeviceKind::default(),
        member: Some(member),
    })
}

async fn join(
    app: &Arc<App>,
    key: EndpointId,
    platform: Option<Platform>,
    code: &str,
) -> Result<(), ApiError> {
    let code = link::join_code(code).ok_or_else(|| ApiError::bad_request("not a join code"))?;
    let linked = app
        .store
        .redeem_invite(&code, new_key(key, platform))
        .await
        .map_err(internal)?;

    let Some(target) = linked else {
        let joined = app.join_as_member(&code, &new_key(key, platform)).await;
        return match joined.map_err(internal)? {
            true => Ok(()),
            false => Err(ApiError::NotFound {}),
        };
    };
    log::info!("a new device joined an account; user={target} key={key}");

    if let Some(user) = app.user(&target) {
        user.changed("");
    }

    Ok(())
}

/// `key` as a new device of an account, named by its app.
pub(crate) fn new_key(key: EndpointId, platform: Option<Platform>) -> NewKey<'static> {
    let (name, kind) = match platform {
        Some(Platform::Macos {}) => ("Mac", DeviceKind::Desktop {}),
        Some(Platform::Ios {}) => ("iPhone", DeviceKind::Phone {}),
        Some(Platform::Android {}) | None => ("Phone", DeviceKind::Phone {}),
    };
    NewKey {
        endpoint: key,
        name,
        kind,
    }
}

fn internal(e: anyhow::Error) -> ApiError {
    log::warn!("guest call failed: {e:#}");
    ApiError::Internal {}
}
