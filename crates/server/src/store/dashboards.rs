//! Persistent interactive dashboards saved by chat sessions. A row holds what the
//! left panel lists; what is drawn lives in the dashboard's folder
//! ([`DashboardFolders`]). The row keeps the last valid OpenUI source too, for a
//! folder that is missing or broken.

use super::{
    Store,
    dashboard_folders::{DashboardFolders, entry},
    format_time,
};
use crate::{
    account::user::UserKey,
    protocol::{Dashboard, DashboardFormat, FILE_PART, FilePart},
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{Row, postgres::PgRow, types::Json};
use std::{
    cmp::Reverse,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// Maximum saved dashboards per user.
pub const MAX_DASHBOARDS: i64 = 50;
pub const MAX_TITLE_CHARS: usize = 80;
pub const MAX_DESCRIPTION_CHARS: usize = 200;
pub const MAX_SOURCE_BYTES: usize = 64_000;
/// The largest `index.html` a save carries. Files edited in the folder have no such limit.
pub const MAX_HTML_BYTES: usize = 1024 * 1024;

/// A read-only query an HTML dashboard may ask for by `name`, always with these arguments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DashboardQuery {
    pub name: String,
    pub tool: String,
    #[serde(default)]
    pub arguments: Map<String, Value>,
}

/// One stored dashboard, with what its folder holds.
#[derive(Debug, Clone, PartialEq)]
pub struct DashboardRow {
    pub id: String,
    pub user_id: String,
    pub chat_id: Option<Uuid>,
    pub title: String,
    pub description: String,
    pub format: DashboardFormat,
    /// The OpenUI source, or a notice in OpenUI for apps that cannot show the page.
    pub source: String,
    pub queries: Vec<DashboardQuery>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Where its files are, when the server keeps dashboards in folders.
    pub folder: Option<PathBuf>,
    /// Why the file in its folder is not what is shown.
    pub problem: Option<String>,
}

impl DashboardRow {
    pub fn to_proto(self) -> Dashboard {
        Dashboard {
            id: self.id,
            title: self.title,
            description: self.description,
            source: self.source,
            format: self.format,
            chat_id: self.chat_id.map(|id| id.to_string()),
            created_at: format_time(self.created_at),
            updated_at: format_time(self.updated_at),
        }
    }
}

/// Parameters for creating or updating a dashboard.
#[derive(Debug, Default)]
pub struct SaveDashboard<'a> {
    pub id: Option<&'a str>,
    pub chat_id: Option<Uuid>,
    pub title: &'a str,
    /// Left out, an update keeps the one it has.
    pub description: Option<&'a str>,
    /// Left out, an update keeps its format and a new dashboard is OpenUI.
    pub format: Option<DashboardFormat>,
    /// Left out, an update takes the file in the folder as it is now.
    pub source: Option<&'a str>,
    /// Left out, an update keeps the ones it has.
    pub queries: Option<Vec<DashboardQuery>>,
}

fn from_row(row: PgRow) -> DashboardRow {
    let Json(queries) = row.get("queries");

    DashboardRow {
        id: row.get("id"),
        user_id: row.get("user_id"),
        chat_id: row.get("chat_id"),
        title: row.get("title"),
        description: row.get("description"),
        format: row
            .get::<String, _>("format")
            .parse()
            .unwrap_or(DashboardFormat::Unknown),
        source: row.get("source"),
        queries,
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
        folder: None,
        problem: None,
    }
}

/// Checks OpenUI Lang `source`, so a broken one never replaces a dashboard that draws.
pub(crate) fn check_openui(source: &str) -> std::result::Result<(), String> {
    if source.trim().is_empty() {
        return Err("source cannot be empty".to_owned());
    }

    if source.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "source exceeds {MAX_SOURCE_BYTES} bytes ({} bytes)",
            source.len()
        ));
    }

    let parsed = thingy_openui::parse(source);
    let mut problems = Vec::new();

    if parsed.root.is_none() && parsed.root_expression.is_none() {
        problems.push("block has no valid root component (start with `root = Stack(...)`)".into());
    }

    if parsed.meta.incomplete {
        problems.push("source is incomplete (unclosed string, bracket or parenthesis)".into());
    }

    for name in &parsed.meta.unresolved {
        problems.push(format!("unresolved reference `{name}`"));
    }

    for error in &parsed.meta.errors {
        problems.push(error.message.clone());
    }

    match problems.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "Invalid OpenUI source; fix it and save again:\n- {}",
            problems.join("\n- ")
        )),
    }
}

/// Checks the page `html` a save carries or finds in the folder.
fn check_html(html: &str) -> std::result::Result<(), String> {
    match html.len() {
        _ if html.trim().is_empty() => Err("index.html cannot be empty".to_owned()),
        size if size > MAX_HTML_BYTES => Err(format!(
            "index.html exceeds {MAX_HTML_BYTES} bytes ({size} bytes); put its data, scripts or \
             pictures in files of their own in the folder"
        )),
        _ => Ok(()),
    }
}

fn check_labels(title: &str, description: &str) -> Result<()> {
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
        bail!("title must be between 1 and {MAX_TITLE_CHARS} characters");
    }

    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        bail!("description must be at most {MAX_DESCRIPTION_CHARS} characters");
    }

    Ok(())
}

/// What an app that only draws OpenUI shows for the page `title`.
fn page_notice(title: &str) -> String {
    let title = Value::from(title);
    format!(
        "root = Stack([Heading({title}, \"This dashboard is a web page. Open it in the latest \
         Thingy on your computer.\")])"
    )
}

const SELECT_COLS: &str = "id, user_id, chat_id, title, description, format, source, queries, \
                           created_at, updated_at";

impl Store {
    /// Keeps dashboards in folders under `root` from now on, and moves there the ones only
    /// the database has. A file already in a folder is left as it is. Returns how many moved.
    pub async fn keep_dashboards_in(&self, root: &Path) -> Result<usize> {
        let folders = DashboardFolders::open(root).await?;
        let rows = sqlx::query(&format!(
            "SELECT {SELECT_COLS} FROM dashboards WHERE format = $1"
        ))
        .bind(DashboardFormat::Openui.to_string())
        .fetch_all(&self.pool)
        .await?;
        let name = entry(DashboardFormat::Openui);
        let mut moved = 0;

        for row in rows.into_iter().map(from_row) {
            let Some(folder) = folders.folder(&row.id) else {
                continue;
            };

            if tokio::fs::try_exists(folder.join(name))
                .await
                .unwrap_or(false)
            {
                continue;
            }

            // The database still has it, so one that cannot move is shown from there.
            match folders
                .write(&row.id, name, &row.source, row.updated_at)
                .await
            {
                Ok(()) => moved += 1,
                Err(error) => {
                    log::warn!("dashboards: {} stays in the database: {error:#}", row.id);
                }
            }
        }

        // Set once, at startup; a second call would only name the same folder.
        let _ = self.dashboard_folders.set(folders);
        Ok(moved)
    }

    /// `row` with what its folder holds now.
    async fn with_folder(&self, mut row: DashboardRow) -> DashboardRow {
        let Some(folders) = self.dashboard_folders.get() else {
            return row;
        };
        row.folder = folders.folder(&row.id);
        let saved_at = row.updated_at;

        if let Some(changed) = folders.changed(&row.id).await {
            row.updated_at = row.updated_at.max(changed);
        }

        // A save leaves the same source in both, so only a file edited since has another. An
        // older one is from before a save made while the server had no folder.
        if row.format != DashboardFormat::Openui || row.updated_at == saved_at {
            return row;
        }

        match folders
            .read(&row.id, entry(row.format), MAX_SOURCE_BYTES)
            .await
        {
            Ok(Some(source)) if source.trim() == row.source => {}
            Ok(Some(source)) => match check_openui(&source) {
                Ok(()) => row.source = source.trim().to_owned(),
                Err(problem) => row.problem = Some(problem),
            },
            Ok(None) => {}
            Err(error) => row.problem = Some(format!("{error:#}")),
        }

        row
    }

    /// Lists a user's saved dashboards, most recently updated first.
    pub(crate) async fn list_dashboards(&self, user: &UserKey) -> Result<Vec<DashboardRow>> {
        let rows = sqlx::query(&format!(
            "SELECT {SELECT_COLS} FROM dashboards
             WHERE user_id = $1
             ORDER BY updated_at DESC, created_at DESC"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        let mut dashboards = Vec::with_capacity(rows.len());

        for row in rows {
            dashboards.push(self.with_folder(from_row(row)).await);
        }

        dashboards.sort_by_key(|row| Reverse(row.updated_at));
        Ok(dashboards)
    }

    /// Fetches one dashboard owned by `user`.
    pub(crate) async fn get_dashboard(
        &self,
        user: &UserKey,
        id: &str,
    ) -> Result<Option<DashboardRow>> {
        match self.dashboard_row(user, id).await? {
            Some(row) => Ok(Some(self.with_folder(row).await)),
            None => Ok(None),
        }
    }

    /// Dashboard `id` as the database has it.
    async fn dashboard_row(&self, user: &UserKey, id: &str) -> Result<Option<DashboardRow>> {
        let row = sqlx::query(&format!(
            "SELECT {SELECT_COLS} FROM dashboards WHERE user_id = $1 AND id = $2"
        ))
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(from_row))
    }

    /// Up to [`FILE_PART`] bytes of a file in the folder of the HTML dashboard `id`.
    pub(crate) async fn dashboard_file(
        &self,
        user: &UserKey,
        id: &str,
        path: &str,
        offset: u64,
    ) -> Result<Option<FilePart>> {
        let page = self
            .dashboard_row(user, id)
            .await?
            .filter(|row| row.format == DashboardFormat::Html);

        match (page, self.dashboard_folders.get()) {
            (Some(row), Some(folders)) => folders.part(&row.id, path, offset, FILE_PART).await,
            _ => Ok(None),
        }
    }

    /// Creates a new dashboard or updates an existing one owned by `user`.
    pub(crate) async fn save_dashboard(
        &self,
        user: &UserKey,
        save: SaveDashboard<'_>,
    ) -> Result<DashboardRow> {
        let existing = match save.id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(id) => Some(
                self.dashboard_row(user, id)
                    .await?
                    .with_context(|| format!("no dashboard with id \"{id}\""))?,
            ),
            None => None,
        };
        let title = save.title.trim();
        let kept = existing.as_ref().map(|row| row.description.as_str());
        let description = save.description.or(kept).unwrap_or_default().trim();
        check_labels(title, description)?;

        let format = save
            .format
            .or(existing.as_ref().map(|row| row.format))
            .unwrap_or_default();
        let id = match &existing {
            Some(row) => row.id.clone(),
            None => {
                self.check_dashboard_room(user).await?;
                Uuid::new_v4().to_string()
            }
        };
        let source = self.keep_source(&id, format, save.source).await?;
        let source = match format {
            DashboardFormat::Html => page_notice(title),
            DashboardFormat::Openui | DashboardFormat::Unknown => source,
        };
        let queries = save
            .queries
            .or(existing.as_ref().map(|row| row.queries.clone()))
            .unwrap_or_default();

        // One statement for both: an id of the user's own is updated, a new one inserted.
        let row = sqlx::query(&format!(
            "INSERT INTO dashboards (id, user_id, chat_id, title, description, format, source, queries)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (id) DO UPDATE
             SET title = EXCLUDED.title,
                 description = EXCLUDED.description,
                 format = EXCLUDED.format,
                 source = EXCLUDED.source,
                 queries = EXCLUDED.queries,
                 chat_id = COALESCE(EXCLUDED.chat_id, dashboards.chat_id),
                 updated_at = now()
             WHERE dashboards.user_id = EXCLUDED.user_id
             RETURNING {SELECT_COLS}"
        ))
        .bind(&id)
        .bind(user.as_ref())
        .bind(save.chat_id)
        .bind(title)
        .bind(description)
        .bind(format.to_string())
        .bind(source)
        .bind(Json(queries))
        .fetch_one(&self.pool)
        .await;

        match row {
            Ok(row) => Ok(self.with_folder(from_row(row)).await),
            Err(error) => {
                if existing.is_none()
                    && let Some(folders) = self.dashboard_folders.get()
                {
                    let _ = folders.remove(&id).await;
                }
                Err(error.into())
            }
        }
    }

    async fn check_dashboard_room(&self, user: &UserKey) -> Result<()> {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM dashboards WHERE user_id = $1")
            .bind(user.as_ref())
            .fetch_one(&self.pool)
            .await?;

        if count >= MAX_DASHBOARDS {
            bail!("you can keep at most {MAX_DASHBOARDS} dashboards; delete one first");
        }

        Ok(())
    }

    /// Checks `source`, or without one the file in the folder of `id`, and keeps it there.
    /// Returns what the dashboard is now drawn from.
    async fn keep_source(
        &self,
        id: &str,
        format: DashboardFormat,
        source: Option<&str>,
    ) -> Result<String> {
        let name = entry(format);
        let check = match format {
            DashboardFormat::Html => check_html,
            DashboardFormat::Openui => check_openui,
            DashboardFormat::Unknown => bail!("this dashboard's format is not known here"),
        };
        let folders = self.dashboard_folders.get();

        if let Some(source) = source {
            let source = source.trim();
            check(source).map_err(anyhow::Error::msg)?;

            match (folders, format) {
                (Some(folders), _) => folders.write(id, name, source, Utc::now()).await?,
                (None, DashboardFormat::Openui) => {}
                (None, _) => bail!("this server has no folder to keep a page in; use OpenUI"),
            }

            return Ok(source.to_owned());
        }

        let missing = || format!("give `source`: there is no {name} in its folder");
        let folders = folders.with_context(missing)?;

        // A page is served from the folder, so it only has to be there.
        if format == DashboardFormat::Html {
            let page = folders.part(id, name, 0, 0).await?.with_context(missing)?;

            if page.size == 0 {
                bail!("{name} is empty");
            }

            return Ok(String::new());
        }

        let found = folders
            .read(id, name, MAX_SOURCE_BYTES)
            .await?
            .with_context(missing)?;
        check(&found).map_err(anyhow::Error::msg)?;

        Ok(found.trim().to_owned())
    }

    /// Deletes one dashboard owned by `user`, and its folder.
    pub(crate) async fn delete_dashboard(&self, user: &UserKey, id: &str) -> Result<bool> {
        let affected = sqlx::query("DELETE FROM dashboards WHERE user_id = $1 AND id = $2")
            .bind(user.as_ref())
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();

        if affected > 0
            && let Some(folders) = self.dashboard_folders.get()
            && let Err(error) = folders.remove(id).await
        {
            log::warn!("dashboards: {error:#}");
        }

        Ok(affected > 0)
    }
}

#[cfg(test)]
#[path = "../tests/store_dashboards.rs"]
mod tests;
