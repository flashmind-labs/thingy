//! Skills: listing, editing and undoing a change to one.

use crate::{chat::markdown, error::Result, thingy::Thingy};
use serde::{Deserialize, Serialize};
use thingy_proto::{ListSkills, Skill, UndoSkill, UpdateSkill};

/// A skill as the windows show it: the server's fields, and the body drawn
/// as HTML.
#[derive(Serialize)]
pub struct SkillView {
    #[serde(flatten)]
    pub skill: Skill,
    pub html: String,
}

impl From<Skill> for SkillView {
    fn from(skill: Skill) -> Self {
        let html = markdown::to_html(&skill.body);
        Self { skill, html }
    }
}

/// The changes the skill editor sends; a field left out stays as it is.
#[derive(Debug, Default, Deserialize)]
pub struct SkillChange {
    pub name: Option<String>,
    pub description: Option<String>,
    pub body: Option<String>,
    pub enabled: Option<bool>,
}

impl Thingy {
    pub async fn list_skills(&self) -> Result<Vec<SkillView>> {
        let skills = self.call(ListSkills {}).await?;
        Ok(skills.into_iter().map(SkillView::from).collect())
    }

    pub async fn update_skill(&self, id: String, change: SkillChange) -> Result<SkillView> {
        let skill = self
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

    /// Puts back the version before the skill's last change.
    pub async fn undo_skill(&self, id: String) -> Result<SkillView> {
        Ok(self.call(UndoSkill { id }).await?.into())
    }
}
