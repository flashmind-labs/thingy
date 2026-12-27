//! Publishing the server on the owner's Cloudflare domain.

use super::{Reply, router::Cx};
use crate::protocol::{
    CloudflarePublished, CloudflareState, FinishCloudflareSignIn, GetCloudflare, ProviderAuthStart,
    PublishOnCloudflare, RemoveCloudflare, RestartCloudflare, SetCloudflareAssistant,
    SignOutCloudflare, StartCloudflareSignIn, StopCloudflare,
};

pub(super) async fn get_cloudflare(cx: Cx, _: GetCloudflare) -> Reply<CloudflareState> {
    Ok(cx.app.cloudflare_state(&cx.user).await?)
}

pub(super) async fn start_cloudflare_sign_in(
    cx: Cx,
    StartCloudflareSignIn { redirect_uri }: StartCloudflareSignIn,
) -> Reply<ProviderAuthStart> {
    cx.app
        .start_cloudflare_sign_in(&cx.user, &redirect_uri)
        .await
}

pub(super) async fn finish_cloudflare_sign_in(
    cx: Cx,
    FinishCloudflareSignIn {
        code,
        state,
        issuer,
    }: FinishCloudflareSignIn,
) -> Reply<CloudflareState> {
    cx.app
        .finish_cloudflare_sign_in(&cx.user, &code, &state, issuer.as_deref())
        .await
}

pub(super) async fn publish_on_cloudflare(
    cx: Cx,
    request: PublishOnCloudflare,
) -> Reply<CloudflarePublished> {
    cx.app.publish_on_cloudflare(&cx.user, request).await
}

pub(super) async fn stop_cloudflare(cx: Cx, _: StopCloudflare) -> Reply<CloudflareState> {
    cx.app.stop_cloudflare(&cx.user).await
}

pub(super) async fn remove_cloudflare(
    cx: Cx,
    RemoveCloudflare { forget }: RemoveCloudflare,
) -> Reply<CloudflareState> {
    cx.app.remove_cloudflare(&cx.user, forget).await
}

pub(super) async fn restart_cloudflare(cx: Cx, _: RestartCloudflare) -> Reply<CloudflareState> {
    cx.app.restart_cloudflare(&cx.user).await
}

pub(super) async fn sign_out_cloudflare(cx: Cx, _: SignOutCloudflare) -> Reply<CloudflareState> {
    cx.app.sign_out_cloudflare(&cx.user).await
}

pub(super) async fn set_cloudflare_assistant(
    cx: Cx,
    SetCloudflareAssistant { on }: SetCloudflareAssistant,
) -> Reply<CloudflareState> {
    cx.app.set_cloudflare_assistant(&cx.user, on).await
}
