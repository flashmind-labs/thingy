//! The people on the server and what the admin shares with them.

use super::{Reply, router::Cx};
use crate::protocol::{
    CancelMemberInvite, DeleteMemberData, GetServerPeople, InviteMember, MemberInvite,
    RemoveMember, ServerPeople, SetSharedUse,
};

pub(super) async fn get_server_people(cx: Cx, _: GetServerPeople) -> Reply<ServerPeople> {
    Ok(cx.app.people(&cx.user).await?)
}

pub(super) async fn invite_member(cx: Cx, req: InviteMember) -> Reply<MemberInvite> {
    cx.app.invite_member(&cx.user, &req.name).await
}

pub(super) async fn cancel_member_invite(cx: Cx, req: CancelMemberInvite) -> Reply<ServerPeople> {
    cx.app.cancel_member_invite(&cx.user, &req.id).await
}

pub(super) async fn remove_member(cx: Cx, req: RemoveMember) -> Reply<ServerPeople> {
    cx.app.remove_member(&cx.user, &req.id).await
}

pub(super) async fn delete_member_data(cx: Cx, req: DeleteMemberData) -> Reply<ServerPeople> {
    cx.app.delete_member_data(&cx.user, &req.id).await
}

pub(super) async fn set_shared_use(cx: Cx, req: SetSharedUse) -> Reply<ServerPeople> {
    cx.app
        .set_shared_use(&cx.user, req.shared_use, req.shared)
        .await
}
