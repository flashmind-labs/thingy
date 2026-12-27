//! User profile, people profiles, and timezone management for the Profile page.

use crate::{
    error::Result,
    thingy::{Service, location},
};
use serde::Serialize;
use tauri::AppHandle;
use thingy_desktop_core::thingy::Thingy;
use thingy_proto::{
    CurateUserProfile, DeletePersonProfile, DeleteProfileEntry, GetUserProfile, PersonProfile,
    PersonRelation, ProfileEntry, ProfileSection, SetTimezone, UpsertPersonProfile,
    UpsertProfileEntry, UserProfile,
};
use uuid::Uuid;

/// User profile combined with local desktop timezone settings.
#[derive(Serialize)]
pub struct DesktopUserProfile {
    #[serde(flatten)]
    pub profile: UserProfile,
    pub system_timezone: Option<String>,
    pub timezone_manual: bool,
    /// Whether this phone shares its location; `None` on a computer.
    pub location_sharing: Option<bool>,
}

fn wrap(thingy: &Thingy, profile: UserProfile) -> DesktopUserProfile {
    DesktopUserProfile {
        profile,
        system_timezone: Thingy::system_timezone(),
        timezone_manual: thingy.timezone_manual(),
        location_sharing: location::SUPPORTED.then(|| thingy.shares_location()),
    }
}

#[tauri::command]
pub async fn get_user_profile(thingy: Service<'_>) -> Result<DesktopUserProfile> {
    let profile = thingy.call(GetUserProfile {}).await?;
    Ok(wrap(&thingy, profile))
}

/// Sets a manual timezone override when `timezone` is `Some`, or returns to automatic OS timezone
/// syncing when `None`.
#[tauri::command]
pub async fn set_user_timezone(
    thingy: Service<'_>,
    timezone: Option<String>,
) -> Result<DesktopUserProfile> {
    match timezone {
        Some(tz) => {
            thingy.call(SetTimezone { timezone: tz }).await?;
            thingy.set_timezone_manual(true);
        }
        None => {
            thingy.set_timezone_manual(false);
            if let Some(system_tz) = Thingy::system_timezone() {
                thingy
                    .call(SetTimezone {
                        timezone: system_tz,
                    })
                    .await?;
            }
        }
    }

    let profile = thingy.call(GetUserProfile {}).await?;
    Ok(wrap(&thingy, profile))
}

/// Whether this phone shares its location; `None` on a computer.
#[tauri::command]
pub fn location_sharing(thingy: Service<'_>) -> Option<bool> {
    location::SUPPORTED.then(|| thingy.shares_location())
}

/// Shares this phone's location with the assistant, or stops.
#[tauri::command]
pub async fn set_location_sharing(
    app: AppHandle,
    thingy: Service<'_>,
    on: bool,
) -> Result<DesktopUserProfile> {
    location::set(&app, &thingy, on).await?;

    let profile = thingy.call(GetUserProfile {}).await?;
    Ok(wrap(&thingy, profile))
}

#[tauri::command]
pub async fn upsert_profile_entry(
    thingy: Service<'_>,
    id: Option<String>,
    section: ProfileSection,
    text: String,
    detail: Option<String>,
) -> Result<ProfileEntry> {
    thingy
        .call(UpsertProfileEntry {
            id,
            section,
            text,
            detail,
        })
        .await
}

#[tauri::command]
pub async fn delete_profile_entry(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(DeleteProfileEntry { id }).await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn upsert_person_profile(
    thingy: Service<'_>,
    id: Option<String>,
    entity_id: Option<Uuid>,
    name: String,
    relation: String,
    summary: String,
    aliases: Vec<String>,
    facts: Vec<String>,
    relations: Vec<PersonRelation>,
) -> Result<PersonProfile> {
    thingy
        .call(UpsertPersonProfile {
            id,
            entity_id,
            name,
            relation,
            summary,
            aliases,
            facts,
            relations,
        })
        .await
}

#[tauri::command]
pub async fn delete_person_profile(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(DeletePersonProfile { id }).await
}

#[tauri::command]
pub async fn curate_user_profile(thingy: Service<'_>) -> Result<DesktopUserProfile> {
    let profile = thingy.call(CurateUserProfile {}).await?;
    Ok(wrap(&thingy, profile))
}
