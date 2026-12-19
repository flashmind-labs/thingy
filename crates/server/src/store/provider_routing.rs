//! How model calls are routed among OpenRouter's providers: the providers
//! the server learned to skip for a model.

use super::Store;
use anyhow::Result;

/// A provider the server skips for one model, and since when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedIgnore {
    /// The OpenRouter model id, such as `vendor/model`.
    pub model: String,
    pub provider: String,
}

impl Store {
    /// Every provider the server learned to skip, by model.
    pub(crate) async fn learned_ignores(&self) -> Result<Vec<LearnedIgnore>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT model, provider FROM learned_provider_ignores ORDER BY model, learned_at",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|(model, provider)| LearnedIgnore { model, provider })
            .collect())
    }

    /// Skips `provider` for `model` from now on; `false` when it already was.
    pub(crate) async fn add_learned_ignore(&self, ignore: &LearnedIgnore) -> Result<bool> {
        let added = sqlx::query(
            "INSERT INTO learned_provider_ignores (model, provider) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
        )
        .bind(&ignore.model)
        .bind(&ignore.provider)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(added > 0)
    }

    /// Lets `model` use `provider` again; `false` when it was not skipped.
    pub(crate) async fn remove_learned_ignore(&self, ignore: &LearnedIgnore) -> Result<bool> {
        let removed =
            sqlx::query("DELETE FROM learned_provider_ignores WHERE model = $1 AND provider = $2")
                .bind(&ignore.model)
                .bind(&ignore.provider)
                .execute(&self.pool)
                .await?
                .rows_affected();
        Ok(removed > 0)
    }
}
