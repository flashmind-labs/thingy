//! Sharing a chat with another server: the requests of the sender's apps.

use super::Reply;
use crate::{api::router::Cx, protocol::*};

pub(super) async fn preview_share(
    cx: Cx,
    PreviewShare { session_id }: PreviewShare,
) -> Reply<SharedCopy> {
    cx.app.shares().preview(&cx.user, session_id).await
}

pub(super) async fn make_share(
    cx: Cx,
    MakeShare { session_id, person }: MakeShare,
) -> Reply<MadeShare> {
    cx.app.shares().make(&cx.user, session_id, person).await
}

pub(super) async fn list_shares(cx: Cx, _: ListShares) -> Reply<Vec<MadeShare>> {
    cx.app.shares().list(&cx.user).await
}

pub(super) async fn cancel_share(cx: Cx, CancelShare { id }: CancelShare) -> Reply<()> {
    cx.app.shares().cancel(&cx.user, id).await
}
