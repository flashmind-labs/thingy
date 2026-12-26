//! The devices the server links to the account: starting an account here,
//! joining another by its code and showing a code a phone joins with.

use crate::{
    center::view_cache::{View, ViewCache, cache_view},
    error::{DesktopError, Result},
    thingy::state::LinkState,
    thingy::{Service, Thingy, qr_svg},
};
use serde::Serialize;
use std::{sync::Arc, time::SystemTime};
use tauri::{AppHandle, State};
use thingy_proto::{
    DeviceInvite, DeviceKind as AccountDeviceKind, InviteDevice, JoinAccount, JoinPreview,
    LinkDevice, LinkedDevice, ListDevices, PeekInvite, RemoveDevice,
    link::{LinkOffer, format_join_code, join_code, pairing_uri},
};

/// A join code for a phone to scan or type.
#[derive(Serialize)]
pub struct PhoneInvite {
    code: String,
    qr_svg: String,
    expires_in: u64,
}

/// Starts an account on this Mac instead of linking it to a phone. The
/// server makes it on the first connection.
#[tauri::command]
pub async fn use_here(app: AppHandle, thingy: Service<'_>) -> Result<()> {
    start_here(&app, &thingy).await
}

async fn start_here(app: &AppHandle, thingy: &Thingy) -> Result<()> {
    // A Mac signed out has an account: signing in is the same key again.
    if thingy.signed_out() {
        return super::signout::resume(app, thingy).await;
    }

    if thingy.link_state() != LinkState::Unlinked {
        return Ok(());
    }

    thingy.set_link_state(LinkState::Linked);

    if let Err(e) = thingy.call(ListDevices {}).await {
        thingy.set_link_state(LinkState::Unlinked);
        return Err(e);
    }

    crate::tray::became_linked(app);
    Ok(())
}

/// A device on the account, as Settings lists it.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DeviceView {
    Phone(DeviceInfo),
    Desktop(DeviceInfo),
}

#[derive(Serialize)]
pub struct DeviceInfo {
    id: String,
    name: String,
    primary: bool,
    this_device: bool,
}

impl From<LinkedDevice> for DeviceView {
    fn from(device: LinkedDevice) -> Self {
        let info = DeviceInfo {
            id: device.id,
            name: device.name,
            primary: device.primary,
            this_device: device.this_device,
        };

        match device.kind {
            AccountDeviceKind::Phone {} => Self::Phone(info),
            AccountDeviceKind::Desktop {} => Self::Desktop(info),
        }
    }
}

/// Whether the server answered a list of its devices.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ServerReach {
    /// There is no server, or this Mac is signed out of it.
    None,
    Answered,
    Unreachable,
}

/// The devices Settings lists, and whether the server they came from answered.
#[derive(Serialize)]
pub struct Devices {
    devices: Vec<DeviceView>,
    server: ServerReach,
}

/// The devices the server links, when there is a server.
#[tauri::command]
pub async fn list_devices(thingy: Service<'_>) -> Result<Devices> {
    if !thingy.has_server() {
        return Ok(Devices {
            devices: Vec::new(),
            server: ServerReach::None,
        });
    }

    Ok(match thingy.call(ListDevices {}).await {
        Ok(linked) => Devices {
            devices: linked.into_iter().map(DeviceView::from).collect(),
            server: ServerReach::Answered,
        },
        Err(e) => {
            log::debug!("the server's devices are not listed: {e}");
            Devices {
                devices: Vec::new(),
                server: ServerReach::Unreachable,
            }
        }
    })
}

/// A code that moves the phone that scans it, with its chats, into this
/// Mac's account.
#[tauri::command]
pub async fn invite_phone(thingy: Service<'_>) -> Result<PhoneInvite> {
    let name = crate::thingy::identity::computer_name();
    let DeviceInvite {
        code,
        uri: _,
        expires_at,
    } = thingy.call(InviteDevice { name }).await?;
    let uri = pairing_uri(thingy.server_id().await?, &code);
    let expires_in = expires_at
        .duration_since(SystemTime::now())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(PhoneInvite {
        code: format_join_code(&code),
        qr_svg: qr_svg(&uri)?,
        expires_in,
    })
}

/// Unlinks a device from the account.
#[tauri::command]
pub async fn remove_device(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(RemoveDevice { id }).await
}

/// Approves a new device's signed `LinkOffer` (`thingy-link:...`) so it joins
/// this account. Returns the newly linked device's name.
#[tauri::command]
pub async fn approve_device_link(thingy: Service<'_>, value: String) -> Result<String> {
    let offer = LinkOffer::parse(&value)
        .map_err(|e| DesktopError::BadRequest(e.to_string()))?;
    let linked = thingy.call(LinkDevice { offer }).await?;
    Ok(linked.name)
}

/// Moves this Mac's account into the one that showed `code`, starting one
/// here first when it has none. Returns the name of the device that showed
/// the code.
#[tauri::command]
pub async fn join_account(
    app: AppHandle,
    thingy: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
    code: String,
) -> Result<String> {
    let code = join_code(&code)
        .ok_or_else(|| DesktopError::BadRequest("that is not a join code".into()))?;
    start_here(&app, &thingy).await?;
    let JoinPreview { name, .. } = thingy.call(PeekInvite { code: code.clone() }).await?;
    thingy.call(JoinAccount { code }).await?;
    cache_view(&views, View::MemoryProgress, &());
    // The server closes this connection; the next call signs in again, now
    // into the account joined, and the copy of the chats starts over.
    crate::tray::became_linked(&app);
    Ok(name)
}
