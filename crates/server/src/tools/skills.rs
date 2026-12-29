//! `skill`: loads, creates and updates the user's skills.

pub(crate) mod install_skill;
pub(crate) mod skill_folder;

use super::memory::{arg, opt_arg, reply};
use crate::{
    account::user::UserKey,
    memory::skills,
    store::{NewSkill, SkillPatch, Store},
};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::{fmt::Write, path::PathBuf};

pub(crate) const NAME: &str = "skill";

/// What a `skill` call does, by its `action`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::IntoStaticStr,
    strum::AsRefStr,
    strum::Display,
)]
#[strum(serialize_all = "snake_case")]
enum Action {
    List,
    View,
    Create,
    Update,
}

pub(crate) struct SkillTool {
    pub store: Store,
    pub owner: UserKey,
    /// Where skills installed as folders are.
    pub folders: PathBuf,
}

#[async_trait]
impl Tool for SkillTool {
    fn name(&self) -> &str {
        NAME
    }
    fn description(&self) -> &str {
        "Skills: built-in Thingy guides and how the user likes recurring tasks done. `view` loads \
         any skill the context lists or your instructions name: load it before starting a task it \
         covers. `list` says when each of the user's skills applies, for those the context only \
         names. `create` saves a new user skill when the user asks to keep a way of doing something: a short \
         name, a one-line description of when it applies, and the steps as the body. `update` \
         rewrites an existing user skill by name with the full new body. Built-in skills are \
         read-only."
    }
    fn parameters(&self) -> Value {
        let properties = json!({
            "action": {"type": "string", "enum": ["list", "view", "create", "update"]},
            "name": {"type": "string", "description": "view, create, update: the skill's name as listed, or a new one's."},
            "description": {"type": "string", "description": format!("create, update: when it applies, at most {} characters.", skills::DESCRIPTION_MAX)},
            "body": {"type": "string", "description": "create, update: the steps and preferences, in Markdown."}
        });

        json!({"type": "object", "properties": properties, "required": ["action"], "additionalProperties": false})
    }
    fn humanize(&self, args: &Value) -> String {
        let verb = match action(args) {
            Ok(Action::List) => return "Listing the skills".to_owned(),
            Ok(Action::Create) => "Saving",
            Ok(Action::Update) => "Updating",
            _ => "Loading",
        };

        match args.get("name").and_then(Value::as_str).map(str::trim) {
            Some(name) if !name.is_empty() => format!("{verb} the {name} skill"),
            _ => format!("{verb} a skill"),
        }
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let action = match action(&ctx.args) {
            Ok(action) => action,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };

        if action == Action::List {
            return self.list(&ctx).await;
        }

        let name = arg(&ctx.args, "name")?.trim();

        if let Some(result) = handle_builtin(&ctx, action, name) {
            return Ok(result);
        }

        match action {
            Action::List => self.list(&ctx).await,
            Action::View => self.view(&ctx, name).await,
            Action::Create => self.create(&ctx, name).await,
            Action::Update => self.update(&ctx, name).await,
        }
    }
}

/// Answers a `skill` call targeting a built-in Thingy skill without touching Postgres.
fn handle_builtin(ctx: &ToolContext<'_>, action: Action, name: &str) -> Option<ToolResult> {
    let builtin = skills::builtin(name)?;

    Some(match action {
        Action::List => return None,
        Action::View => ToolResult::success(
            ctx.tool_call_id,
            format!(
                "# {}\n\n{}\n\n{}",
                builtin.name, builtin.description, builtin.body
            ),
        ),
        Action::Create => ToolResult::failure(
            ctx.tool_call_id,
            format!(
                "Not saved: \"{}\" is a built-in Thingy skill and cannot be replaced.",
                builtin.name
            ),
        ),
        Action::Update => ToolResult::failure(
            ctx.tool_call_id,
            format!(
                "Not updated: \"{}\" is a built-in Thingy skill and cannot be modified.",
                builtin.name
            ),
        ),
    })
}

/// What a call with `args` changes, as a card says it; `None` for one that only reads.
pub(super) fn change(args: &Value) -> Option<&'static str> {
    match action(args).ok()? {
        Action::Create => Some("save a skill"),
        Action::Update => Some("change a skill"),
        Action::List | Action::View => None,
    }
}

/// The `action` of a call; a call without one views, as `skill_view` did.
fn action(args: &Value) -> Result<Action> {
    let Some(name) = opt_arg(args, "action") else {
        return Ok(Action::View);
    };
    name.parse()
        .map_err(|_| anyhow!("unknown action {name:?}; use list, view, create or update"))
}

impl SkillTool {
    async fn list(&self, ctx: &ToolContext<'_>) -> Result<ToolResult> {
        let owned = self.store.visible_skills(&self.owner).await?;
        reply(
            ctx,
            skills::list(&owned).unwrap_or_else(|| "The user has no skills yet.".to_owned()),
        )
    }

    async fn view(&self, ctx: &ToolContext<'_>, name: &str) -> Result<ToolResult> {
        match self.store.use_skill(&self.owner, name).await? {
            Some(skill) => {
                let folder = skill_folder::installed(&self.folders, skill.id);
                // A folder's own file holds its steps, however long they are.
                let steps = skill_folder::steps(&folder).await;
                let body = steps.as_deref().unwrap_or(&skill.body);
                let mut text = if skill.description.trim().is_empty() {
                    format!("# {}\n\n{body}", skill.name)
                } else {
                    format!("# {}\n\n{}\n\n{body}", skill.name, skill.description)
                };

                if folder.is_dir() {
                    let _ = write!(
                        text,
                        "\n\nThis skill's files are in {} on the server. Its paths are relative \
                         to that folder: read them and run its scripts there with run_command \
                         on the server.",
                        folder.display()
                    );
                }

                reply(ctx, text)
            }
            None => Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("No skill called \"{name}\"."),
            )),
        }
    }

    async fn create(&self, ctx: &ToolContext<'_>, name: &str) -> Result<ToolResult> {
        let description = opt_arg(&ctx.args, "description").unwrap_or_default().trim();
        let body = opt_arg(&ctx.args, "body").unwrap_or_default().trim();

        if !skills::valid(name, description, body) {
            return Ok(ToolResult::failure(ctx.tool_call_id, limits()));
        }

        let skill = NewSkill {
            name,
            description,
            body,
            by_user: true,
        };

        match self.store.create_skill(&self.owner, skill).await? {
            Some(id) => reply(ctx, format!("Created skill \"{name}\" ({id}).")),
            None => Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("Not saved: a skill called \"{name}\" exists; update it instead."),
            )),
        }
    }

    async fn update(&self, ctx: &ToolContext<'_>, name: &str) -> Result<ToolResult> {
        let skills = self.store.visible_skills(&self.owner).await?;
        let Some(skill) = skills
            .iter()
            .find(|skill| skill.name.eq_ignore_ascii_case(name))
        else {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("No skill called \"{name}\"."),
            ));
        };
        let description = opt_arg(&ctx.args, "description").map(str::trim);
        let body = opt_arg(&ctx.args, "body").map(str::trim);
        if !skills::valid(
            &skill.name,
            description.unwrap_or(&skill.description),
            body.unwrap_or(&skill.body),
        ) {
            return Ok(ToolResult::failure(ctx.tool_call_id, limits()));
        }
        let patch = SkillPatch {
            description,
            body,
            ..SkillPatch::default()
        };

        match self
            .store
            .learn_skill_change(&self.owner, skill.id, patch)
            .await?
        {
            Some(changed) => reply(ctx, format!("Updated skill \"{}\".", changed.name)),
            None => Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("No skill called \"{name}\"."),
            )),
        }
    }
}

fn limits() -> String {
    format!(
        "Not saved: a skill needs a name of at most {} characters, a description of at most {} \
         and a body of at most {} bytes, none of them empty.",
        skills::NAME_MAX,
        skills::DESCRIPTION_MAX,
        skills::BODY_MAX
    )
}
