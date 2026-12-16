//! Skills: listing, editing, deleting and undoing a change to one.

use crate::{error::Result, thingy::Service};
use thingy_proto::DeleteSkill;

use thingy_desktop_core::settings::skills::{SkillChange, SkillView};

#[tauri::command]
pub async fn list_skills(thingy: Service<'_>) -> Result<Vec<SkillView>> {
    thingy.list_skills().await
}

#[tauri::command]
pub async fn update_skill(
    thingy: Service<'_>,
    id: String,
    change: SkillChange,
) -> Result<SkillView> {
    thingy.update_skill(id, change).await
}

#[tauri::command]
pub async fn delete_skill(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(DeleteSkill { id }).await
}

/// Puts back the version before the skill's last change.
#[tauri::command]
pub async fn undo_skill(thingy: Service<'_>, id: String) -> Result<SkillView> {
    thingy.undo_skill(id).await
}
