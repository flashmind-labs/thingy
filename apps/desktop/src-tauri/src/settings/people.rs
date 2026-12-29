//! The people on the server in Settings: inviting and removing them, and what the admin
//! shares with them.

use crate::{
    error::{Result, unknown_op},
    thingy::{Service, qr_svg},
};
use serde::Serialize;
use thingy_desktop_core::{address::invitation_link, thingy::epoch_ms};
use thingy_proto::{
    CancelMemberInvite, DeleteMemberData, GetServerPeople, InviteMember, RemoveMember,
    ServerPeople, SetSharedUse, SharedUse, SharedUseState,
    link::{format_join_code, pairing_uri},
};

/// A person on the server. Times are epoch milliseconds.
#[derive(Serialize)]
pub struct MemberView {
    id: String,
    name: String,
    joined_at: u64,
    removed: bool,
    cost_usd: f64,
}

#[derive(Serialize)]
pub struct PendingView {
    id: String,
    name: String,
    expires_at: u64,
}

#[derive(Serialize)]
pub struct PeopleView {
    admin: bool,
    members: Vec<MemberView>,
    invites: Vec<PendingView>,
    uses: Vec<SharedUseState>,
}

impl From<ServerPeople> for PeopleView {
    fn from(people: ServerPeople) -> Self {
        Self {
            admin: people.admin,
            members: people
                .members
                .into_iter()
                .map(|member| MemberView {
                    id: member.id,
                    name: member.name,
                    joined_at: epoch_ms(member.joined_at),
                    removed: member.removed,
                    cost_usd: member.cost_usd,
                })
                .collect(),
            invites: people
                .invites
                .into_iter()
                .map(|invite| PendingView {
                    id: invite.id,
                    name: invite.name,
                    expires_at: epoch_ms(invite.expires_at),
                })
                .collect(),
            uses: people.uses,
        }
    }
}

/// A new invitation as a link to send, a code to type and a QR code to scan.
#[derive(Serialize)]
pub struct InvitationView {
    link: String,
    code: String,
    qr_svg: String,
}

/// Who is on the server; `None` on servers from before people.
#[tauri::command]
pub async fn list_people(thingy: Service<'_>) -> Result<Option<PeopleView>> {
    match thingy.call(GetServerPeople {}).await {
        Ok(people) => Ok(Some(people.into())),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn invite_person(thingy: Service<'_>, name: String) -> Result<InvitationView> {
    let invite = thingy.call(InviteMember { name }).await?;
    let server = thingy.server_id().await?;

    Ok(InvitationView {
        link: invitation_link(server, &invite.code),
        qr_svg: qr_svg(&pairing_uri(server, &invite.code))?,
        code: format_join_code(&invite.code),
    })
}

#[tauri::command]
pub async fn cancel_person_invite(thingy: Service<'_>, id: String) -> Result<PeopleView> {
    Ok(thingy.call(CancelMemberInvite { id }).await?.into())
}

#[tauri::command]
pub async fn remove_person(thingy: Service<'_>, id: String) -> Result<PeopleView> {
    Ok(thingy.call(RemoveMember { id }).await?.into())
}

#[tauri::command]
pub async fn delete_person_data(thingy: Service<'_>, id: String) -> Result<PeopleView> {
    Ok(thingy.call(DeleteMemberData { id }).await?.into())
}

#[tauri::command]
pub async fn share_use(
    thingy: Service<'_>,
    shared_use: SharedUse,
    shared: bool,
) -> Result<PeopleView> {
    Ok(thingy
        .call(SetSharedUse { shared_use, shared })
        .await?
        .into())
}
