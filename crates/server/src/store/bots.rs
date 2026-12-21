//! User-defined custom bots: personas, scoped tools, and chat associations.

use super::{Store, format_time, pg_text};
use crate::{account::user::UserKey, protocol::Bot};
use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow};
use std::collections::BTreeSet;
use strum::{AsRefStr, EnumString};
use uuid::Uuid;

/// Maximum bots per user.
pub(crate) const MAX_BOTS: i64 = 50;
const MAX_NAME_CHARS: usize = 80;
const MAX_DESCRIPTION_CHARS: usize = 300;
const MAX_INSTRUCTIONS_CHARS: usize = 8000;

/// Allowed preset avatar accent tokens.
pub(crate) const AVATAR_COLORS: &[&str] = &["sky", "mint", "pink", "yellow", "hot", "link"];

/// Built-in capability groups a bot can enable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, AsRefStr, EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum BotTool {
    Memory,
    Web,
    Files,
    Shell,
    Routines,
    Webhooks,
    Charts,
    Screen,
}

impl BotTool {
    pub const ALL: &[Self] = &[
        Self::Memory,
        Self::Web,
        Self::Files,
        Self::Shell,
        Self::Routines,
        Self::Webhooks,
        Self::Charts,
        Self::Screen,
    ];

    pub const DEFAULTS: &[Self] = &[Self::Memory, Self::Web];
}

/// One stored bot row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub avatar_color: String,
    pub model: Option<String>,
    pub apps: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub builtin_tools: Vec<String>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl BotRow {
    pub fn to_proto(self) -> Bot {
        Bot {
            id: self.id,
            name: self.name,
            description: self.description,
            instructions: self.instructions,
            avatar_color: self.avatar_color,
            model: self.model,
            apps: self.apps,
            mcp_servers: self.mcp_servers,
            builtin_tools: self.builtin_tools,
            enabled: self.enabled,
            created_at: format_time(self.created_at),
            updated_at: format_time(self.updated_at),
        }
    }

    pub fn has_builtin(&self, tool: BotTool) -> bool {
        let wanted = tool.as_ref();
        self.builtin_tools.iter().any(|entry| entry == wanted)
    }
}

/// Parameters for creating a bot.
#[derive(Debug, Clone)]
pub struct NewBot<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub instructions: &'a str,
    pub avatar_color: Option<&'a str>,
    pub model: Option<&'a str>,
    pub apps: &'a [String],
    pub mcp_servers: &'a [String],
    pub builtin_tools: &'a [String],
}

/// Fields that can be updated on an existing bot.
#[derive(Debug, Clone, Default)]
pub struct UpdateBot<'a> {
    pub name: Option<&'a str>,
    pub description: Option<&'a str>,
    pub instructions: Option<&'a str>,
    pub avatar_color: Option<&'a str>,
    pub model: Option<Option<&'a str>>,
    pub apps: Option<&'a [String]>,
    pub mcp_servers: Option<&'a [String]>,
    pub builtin_tools: Option<&'a [String]>,
    pub enabled: Option<bool>,
}

const SELECT_COLUMNS: &str = "id, user_id, name, description, instructions, avatar_color, model, \
    apps, mcp_servers, builtin_tools, enabled, created_at, updated_at";

fn decode_row(row: PgRow) -> Result<BotRow> {
    Ok(BotRow {
        id: row.try_get("id")?,
        user_id: row.try_get("user_id")?,
        name: row.try_get("name")?,
        description: row.try_get("description")?,
        instructions: row.try_get("instructions")?,
        avatar_color: row.try_get("avatar_color")?,
        model: row.try_get("model")?,
        apps: row.try_get("apps")?,
        mcp_servers: row.try_get("mcp_servers")?,
        builtin_tools: row.try_get("builtin_tools")?,
        enabled: row.try_get("enabled")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn check_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();

    if trimmed.is_empty() || trimmed.chars().count() > MAX_NAME_CHARS {
        bail!("bot name must be 1-{MAX_NAME_CHARS} characters");
    }

    Ok(trimmed.to_owned())
}

fn check_description(raw: &str) -> Result<String> {
    let trimmed = raw.trim();

    if trimmed.chars().count() > MAX_DESCRIPTION_CHARS {
        bail!("bot description must be at most {MAX_DESCRIPTION_CHARS} characters");
    }

    Ok(trimmed.to_owned())
}

fn check_instructions(raw: &str) -> Result<String> {
    let trimmed = raw.trim();

    if trimmed.chars().count() > MAX_INSTRUCTIONS_CHARS {
        bail!("bot instructions must be at most {MAX_INSTRUCTIONS_CHARS} characters");
    }

    Ok(trimmed.to_owned())
}

fn normalize_color(raw: Option<&str>) -> Result<String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok("sky".to_owned());
    };
    let lower = raw.to_ascii_lowercase();

    if !AVATAR_COLORS.contains(&lower.as_str()) {
        bail!("unknown avatar color '{raw}'");
    }

    Ok(lower)
}

fn normalize_slugs(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|item| item.trim().to_ascii_lowercase())
        .filter(|item| !item.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn normalize_builtin_tools(items: &[String]) -> Result<Vec<String>> {
    let mut set = BTreeSet::new();

    for item in items {
        let trimmed = item.trim().to_ascii_lowercase();

        if trimmed.is_empty() {
            continue;
        }

        let parsed: BotTool = trimmed
            .parse()
            .map_err(|_| anyhow::anyhow!("unknown built-in tool group '{trimmed}'"))?;
        set.insert(parsed.as_ref().to_owned());
    }

    Ok(set.into_iter().collect())
}

impl Store {
    /// Lists all bots owned by `user`, ordered by name.
    pub(crate) async fn list_bots(&self, user: &UserKey) -> Result<Vec<BotRow>> {
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM bots WHERE user_id = $1 ORDER BY lower(name), created_at"
        );
        let rows = sqlx::query(&sql)
            .bind(user.as_ref())
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter().map(decode_row).collect()
    }

    /// Fetches one bot owned by `user` by id.
    pub(crate) async fn get_bot(&self, user: &UserKey, id: &str) -> Result<Option<BotRow>> {
        let sql = format!("SELECT {SELECT_COLUMNS} FROM bots WHERE user_id = $1 AND id = $2");
        let row = sqlx::query(&sql)
            .bind(user.as_ref())
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        row.map(decode_row).transpose()
    }

    /// Looks up a bot owned by `user` by id or case-insensitive name.
    pub(crate) async fn find_bot(&self, user: &UserKey, query: &str) -> Result<Option<BotRow>> {
        let trimmed = query.trim();

        if trimmed.is_empty() {
            return Ok(None);
        }

        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM bots
             WHERE user_id = $1 AND (id = $2 OR lower(name) = lower($2))
             LIMIT 1"
        );
        let row = sqlx::query(&sql)
            .bind(user.as_ref())
            .bind(trimmed)
            .fetch_optional(&self.pool)
            .await?;
        row.map(decode_row).transpose()
    }

    /// Returns the bot attached to session `chat` if any and still present.
    pub(crate) async fn chat_bot(&self, user: &UserKey, chat: Uuid) -> Result<Option<BotRow>> {
        let sql = "SELECT b.id, b.user_id, b.name, b.description, b.instructions, b.avatar_color, \
                          b.model, b.apps, b.mcp_servers, b.builtin_tools, b.enabled, \
                          b.created_at, b.updated_at \
                   FROM chats c \
                   JOIN chat_members m ON m.chat_id = c.id AND m.user_id = $1 \
                   JOIN bots b ON b.id = c.bot_id AND b.user_id = $1 \
                   WHERE c.id = $2";
        let row = sqlx::query(sql)
            .bind(user.as_ref())
            .bind(chat)
            .fetch_optional(&self.pool)
            .await?;
        row.map(decode_row).transpose()
    }

    /// Creates a new custom bot for `user`.
    pub(crate) async fn create_bot(&self, user: &UserKey, new: NewBot<'_>) -> Result<BotRow> {
        let name = check_name(new.name)?;
        let description = check_description(new.description)?;
        let instructions = check_instructions(new.instructions)?;
        let avatar_color = normalize_color(new.avatar_color)?;
        let model = new
            .model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let apps = normalize_slugs(new.apps);
        let mcp_servers = normalize_slugs(new.mcp_servers);
        let builtin_tools = normalize_builtin_tools(new.builtin_tools)?;

        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM bots WHERE user_id = $1")
            .bind(user.as_ref())
            .fetch_one(&self.pool)
            .await?;

        if count >= MAX_BOTS {
            bail!("at most {MAX_BOTS} bots can be created");
        }

        let dup: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM bots WHERE user_id = $1 AND lower(name) = lower($2))",
        )
        .bind(user.as_ref())
        .bind(&name)
        .fetch_one(&self.pool)
        .await?;

        if dup {
            bail!("a bot named '{name}' already exists");
        }

        let id = Uuid::new_v4().to_string();
        let sql = format!(
            "INSERT INTO bots (id, user_id, name, description, instructions, avatar_color, model, \
                 apps, mcp_servers, builtin_tools) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             RETURNING {SELECT_COLUMNS}"
        );
        let row = sqlx::query(&sql)
            .bind(&id)
            .bind(user.as_ref())
            .bind(pg_text(&name))
            .bind(pg_text(&description))
            .bind(pg_text(&instructions))
            .bind(&avatar_color)
            .bind(model.as_deref())
            .bind(&apps)
            .bind(&mcp_servers)
            .bind(&builtin_tools)
            .fetch_one(&self.pool)
            .await?;
        decode_row(row)
    }

    /// Updates mutable fields on a bot owned by `user`.
    pub(crate) async fn update_bot(
        &self,
        user: &UserKey,
        id: &str,
        patch: UpdateBot<'_>,
    ) -> Result<Option<BotRow>> {
        let Some(existing) = self.get_bot(user, id).await? else {
            return Ok(None);
        };

        let name = match patch.name {
            Some(raw) => {
                let checked = check_name(raw)?;

                if !checked.eq_ignore_ascii_case(&existing.name) {
                    let dup: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM bots WHERE user_id = $1 AND id <> $2 AND lower(name) = lower($3))",
                    )
                    .bind(user.as_ref())
                    .bind(id)
                    .bind(&checked)
                    .fetch_one(&self.pool)
                    .await?;

                    if dup {
                        bail!("a bot named '{checked}' already exists");
                    }
                }

                checked
            }
            None => existing.name,
        };
        let description = match patch.description {
            Some(raw) => check_description(raw)?,
            None => existing.description,
        };
        let instructions = match patch.instructions {
            Some(raw) => check_instructions(raw)?,
            None => existing.instructions,
        };
        let avatar_color = match patch.avatar_color {
            Some(raw) => normalize_color(Some(raw))?,
            None => existing.avatar_color,
        };
        let model = match patch.model {
            Some(value) => value
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            None => existing.model,
        };
        let apps = match patch.apps {
            Some(items) => normalize_slugs(items),
            None => existing.apps,
        };
        let mcp_servers = match patch.mcp_servers {
            Some(items) => normalize_slugs(items),
            None => existing.mcp_servers,
        };
        let builtin_tools = match patch.builtin_tools {
            Some(items) => normalize_builtin_tools(items)?,
            None => existing.builtin_tools,
        };
        let enabled = patch.enabled.unwrap_or(existing.enabled);

        let sql = format!(
            "UPDATE bots \
             SET name = $3, description = $4, instructions = $5, avatar_color = $6, \
                 model = $7, apps = $8, mcp_servers = $9, builtin_tools = $10, \
                 enabled = $11, updated_at = now() \
             WHERE user_id = $1 AND id = $2 \
             RETURNING {SELECT_COLUMNS}"
        );
        let row = sqlx::query(&sql)
            .bind(user.as_ref())
            .bind(id)
            .bind(pg_text(&name))
            .bind(pg_text(&description))
            .bind(pg_text(&instructions))
            .bind(&avatar_color)
            .bind(model.as_deref())
            .bind(&apps)
            .bind(&mcp_servers)
            .bind(&builtin_tools)
            .bind(enabled)
            .fetch_optional(&self.pool)
            .await?;
        row.map(decode_row).transpose()
    }

    /// Deletes a bot owned by `user`. Linked chats remain as regular chats (`bot_id` becomes NULL).
    pub(crate) async fn delete_bot(&self, user: &UserKey, id: &str) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let affected_chats: Vec<Uuid> = sqlx::query_scalar(
            "SELECT c.id FROM chats c
             JOIN chat_members m ON m.chat_id = c.id AND m.user_id = $1
             WHERE c.bot_id = $2",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;

        let deleted = sqlx::query("DELETE FROM bots WHERE user_id = $1 AND id = $2")
            .bind(user.as_ref())
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();

        let mut bumped = Vec::new();

        if deleted > 0 {
            for chat in affected_chats {
                bumped.extend(
                    super::updates::log_chat(
                        &mut tx,
                        chat,
                        super::updates::UpdateOp::Chat,
                        super::updates::Readers::User(user.as_ref()),
                    )
                    .await?,
                );
            }
        }

        tx.commit().await?;
        self.announce(&bumped);
        Ok(deleted > 0)
    }
}

#[cfg(test)]
#[path = "../tests/store_bots.rs"]
mod tests;
