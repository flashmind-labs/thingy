//! Skills: listing, editing, deleting and undoing a change to one.

use crate::{chat::markdown, error::Result, thingy::Service};
use serde::{Deserialize, Serialize};
use thingy_proto::{DeleteSkill, ListSkills, Skill, UndoSkill, UpdateSkill};

/// A skill as the bar shows it: the server's fields, and the body drawn as HTML.
#[derive(Serialize)]
pub struct SkillView {
    #[serde(flatten)]
    skill: Skill,
    html: String,
}

impl From<Skill> for SkillView {
    fn from(skill: Skill) -> Self {
        let html = markdown::to_html(&skill.body);
        Self { skill, html }
    }
}

/// The changes the skill editor sends; a field left out stays as it is.
#[derive(Deserialize)]
pub struct SkillChange {
    name: Option<String>,
    description: Option<String>,
    body: Option<String>,
    enabled: Option<bool>,
}

#[tauri::command]
pub async fn list_skills(thingy: Service<'_>) -> Result<Vec<SkillView>> {
    let skills = thingy.call(ListSkills {}).await?;
    Ok(skills.into_iter().map(SkillView::from).collect())
}

#[tauri::command]
pub async fn update_skill(
    thingy: Service<'_>,
    id: String,
    change: SkillChange,
) -> Result<SkillView> {
    let skill = thingy
        .call(UpdateSkill {
            id,
            name: change.name,
            description: change.description,
            body: change.body,
            enabled: change.enabled,
        })
        .await?;
    Ok(skill.into())
}

#[tauri::command]
pub async fn delete_skill(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(DeleteSkill { id }).await
}

/// Puts back the version before the skill's last change.
#[tauri::command]
pub async fn undo_skill(thingy: Service<'_>, id: String) -> Result<SkillView> {
    Ok(thingy.call(UndoSkill { id }).await?.into())
}
