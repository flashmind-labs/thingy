//! The documents a user's assistant indexed: their bytes, pages and a vector per model.

use super::{Store, format_time, pg_text};
use crate::account::user::UserKey;
use anyhow::Result;
use chrono::{DateTime, Utc};
use pgvector::Vector;
use sqlx::Row;
use uuid::Uuid;

/// A document to keep, with the text of each of its pages in order.
pub struct NewDocument<'a> {
    pub name: &'a str,
    pub mime: &'a str,
    pub data: &'a [u8],
    pub pages: &'a [String],
}

/// A kept document, without its bytes.
#[derive(Debug, PartialEq, Eq)]
pub struct DocumentRow {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub pages: i64,
    pub created_at: String,
}

/// A page of a document.
#[derive(Debug, PartialEq, Eq)]
pub struct FoundPage {
    pub document: String,
    pub name: String,
    pub mime: String,
    /// Counted from 1.
    pub page: i32,
    pub text: String,
}

impl Store {
    /// Keeps `document` with its pages, all or none, and returns its id.
    pub(crate) async fn add_document(
        &self,
        user: &UserKey,
        document: NewDocument<'_>,
    ) -> Result<String> {
        let id = Uuid::new_v4().simple().to_string();
        let numbers: Vec<i32> = (1..).take(document.pages.len()).collect();
        let texts: Vec<String> = document
            .pages
            .iter()
            .map(|text| pg_text(text).into_owned())
            .collect();
        let mut tx = self.pool.begin().await?;

        sqlx::query(
            "INSERT INTO documents (id, user_id, name, mime, data) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(&id)
        .bind(user.as_ref())
        .bind(pg_text(document.name))
        .bind(document.mime)
        .bind(document.data)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO document_pages (document_id, page, text)
             SELECT $1, * FROM UNNEST($2::int[], $3::text[])",
        )
        .bind(&id)
        .bind(numbers)
        .bind(texts)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(id)
    }

    /// The id and size of the newest file named `name` that the user sent in `chat`.
    pub(crate) async fn attached_file(
        &self,
        user: &UserKey,
        chat: Uuid,
        name: &str,
    ) -> Result<Option<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT id, size::bigint FROM files
             WHERE user_id = $1 AND chat_id = $2 AND name = $3 AND attached
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(user.as_ref())
        .bind(chat)
        .bind(name)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// `user`'s documents, newest first.
    pub(crate) async fn documents(&self, user: &UserKey) -> Result<Vec<DocumentRow>> {
        let rows = sqlx::query(
            "SELECT d.id, d.name, d.mime, d.created_at,
                    (SELECT count(*) FROM document_pages p WHERE p.document_id = d.id)
             FROM documents d WHERE d.user_id = $1 ORDER BY d.created_at DESC",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(DocumentRow {
                    id: row.try_get(0)?,
                    name: row.try_get(1)?,
                    mime: row.try_get(2)?,
                    created_at: format_time(row.try_get::<DateTime<Utc>, _>(3)?),
                    pages: row.try_get(4)?,
                })
            })
            .collect()
    }

    /// The bytes of `user`'s document `id`.
    pub(crate) async fn document_data(&self, user: &UserKey, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(
            sqlx::query_scalar("SELECT data FROM documents WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Page `page` of `user`'s document `id`.
    pub(crate) async fn document_page(
        &self,
        user: &UserKey,
        id: &str,
        page: i32,
    ) -> Result<Option<FoundPage>> {
        let row = sqlx::query(
            "SELECT d.id, d.name, d.mime, p.page, p.text
             FROM documents d JOIN document_pages p ON p.document_id = d.id
             WHERE d.user_id = $1 AND d.id = $2 AND p.page = $3",
        )
        .bind(user.as_ref())
        .bind(id)
        .bind(page)
        .fetch_optional(&self.pool)
        .await?;
        row.map(found).transpose()
    }

    /// The pages of `user`'s documents with no vector of `model` yet.
    pub(crate) async fn unembedded_pages(
        &self,
        user: &UserKey,
        model: &str,
    ) -> Result<Vec<FoundPage>> {
        let rows = sqlx::query(
            "SELECT d.id, d.name, d.mime, p.page, p.text
             FROM documents d JOIN document_pages p ON p.document_id = d.id
             WHERE d.user_id = $1 AND NOT EXISTS (
                 SELECT 1 FROM document_vectors v
                 WHERE v.document_id = p.document_id AND v.page = p.page AND v.model = $2)
             ORDER BY d.id, p.page",
        )
        .bind(user.as_ref())
        .bind(model)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(found).collect()
    }

    /// Keeps a page's vector for `model`, and `text` when it was read off the page.
    pub(crate) async fn put_page_vector(
        &self,
        page: &FoundPage,
        model: &str,
        embedding: Vec<f32>,
    ) -> Result<()> {
        sqlx::query("UPDATE document_pages SET text = $3 WHERE document_id = $1 AND page = $2")
            .bind(&page.document)
            .bind(page.page)
            .bind(pg_text(&page.text))
            .execute(&self.pool)
            .await?;
        // A document forgotten meanwhile has no page to hang the vector on.
        sqlx::query(
            "INSERT INTO document_vectors (document_id, page, model, embedding)
             SELECT document_id, page, $3, $4 FROM document_pages
             WHERE document_id = $1 AND page = $2
             ON CONFLICT (document_id, page, model) DO UPDATE SET embedding = EXCLUDED.embedding",
        )
        .bind(&page.document)
        .bind(page.page)
        .bind(model)
        .bind(Vector::from(embedding))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The `limit` pages closest to `query` among `user`'s documents, or in `document`.
    pub(crate) async fn closest_pages(
        &self,
        user: &UserKey,
        model: &str,
        query: Vec<f32>,
        document: Option<&str>,
        limit: i64,
    ) -> Result<Vec<FoundPage>> {
        let rows = sqlx::query(
            "SELECT d.id, d.name, d.mime, p.page, p.text
             FROM documents d
             JOIN document_vectors v ON v.document_id = d.id AND v.model = $2
             JOIN document_pages p ON p.document_id = v.document_id AND p.page = v.page
             WHERE d.user_id = $1 AND ($4::text IS NULL OR d.id = $4)
             ORDER BY v.embedding <-> $3 LIMIT $5",
        )
        .bind(user.as_ref())
        .bind(model)
        .bind(Vector::from(query))
        .bind(document)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(found).collect()
    }

    /// Drops `user`'s document `id` and everything made from it.
    pub(crate) async fn forget_document(&self, user: &UserKey, id: &str) -> Result<bool> {
        let done = sqlx::query("DELETE FROM documents WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user.as_ref())
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }
}

fn found(row: sqlx::postgres::PgRow) -> Result<FoundPage> {
    Ok(FoundPage {
        document: row.try_get(0)?,
        name: row.try_get(1)?,
        mime: row.try_get(2)?,
        page: row.try_get(3)?,
        text: row.try_get(4)?,
    })
}
