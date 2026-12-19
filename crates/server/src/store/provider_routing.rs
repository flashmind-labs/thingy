//! How a user's model calls are routed among OpenRouter's providers, as
//! they saved it per model.

use super::Store;
use crate::protocol::ProviderRouting;
use anyhow::Result;
use serde_json::Value;

impl Store {
    /// The routing `user` saved for `model`, if any.
    pub(crate) async fn provider_routing(
        &self,
        user: &str,
        model: &str,
    ) -> Result<Option<ProviderRouting>> {
        let routing: Option<Value> = sqlx::query_scalar(
            "SELECT routing FROM provider_routing WHERE user_id = $1 AND model = $2",
        )
        .bind(user)
        .bind(model)
        .fetch_optional(&self.pool)
        .await?;
        Ok(routing.map(serde_json::from_value).transpose()?)
    }

    /// Saves `user`'s routing for `model`, or with none drops it.
    pub(crate) async fn set_provider_routing(
        &self,
        user: &str,
        model: &str,
        routing: Option<&ProviderRouting>,
    ) -> Result<()> {
        match routing {
            Some(routing) => {
                sqlx::query(
                    "INSERT INTO provider_routing (user_id, model, routing) VALUES ($1, $2, $3)
                     ON CONFLICT (user_id, model) DO UPDATE SET
                         routing = excluded.routing, updated_at = now()",
                )
                .bind(user)
                .bind(model)
                .bind(serde_json::to_value(routing)?)
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM provider_routing WHERE user_id = $1 AND model = $2")
                    .bind(user)
                    .bind(model)
                    .execute(&self.pool)
                    .await?;
            }
        }

        Ok(())
    }
}
