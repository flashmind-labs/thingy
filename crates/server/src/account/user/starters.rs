//! Starters are kept 24 hours, or until the user sends one of them.

use super::User;
use crate::{
    lock,
    memory::starters::{
        Cached, FALLBACK_FRESH, FRESH, Generator, STARTER_REFRESH_WINDOW, STARTER_REFRESHES,
        StarterContext, TIMEOUT, fallback,
    },
    protocol::{PromptSuggestion, PromptSuggestions},
    routines::events::LimitedRun,
};
use std::time::Instant;

impl User {
    /// Drops the cached starters when `message` is one of them.
    pub fn forget_used_starter(&self, message: &str) {
        let mut cache = lock(&self.starters);
        let used = cache.as_ref().is_some_and(|cached| {
            cached
                .suggestions
                .suggestions
                .iter()
                .any(|starter| starter.prompt.trim() == message.trim())
        });

        if used {
            *cache = None;
        }
    }

    /// Counts a request for new starters; false past `STARTER_REFRESHES` per window. The count
    /// is in the store, so a restart keeps it.
    pub async fn may_refresh_starters(&self) -> bool {
        self.store
            .take_limited_run(
                self.id(),
                LimitedRun::StarterRefresh,
                STARTER_REFRESHES,
                STARTER_REFRESH_WINDOW,
            )
            .await
            .unwrap_or_else(|error| {
                log::warn!("unable to count a starters refresh: {error:#}; user={self}");
                false
            })
    }

    /// The cached starters, if still fresh.
    pub fn cached_starters(&self) -> Option<PromptSuggestions> {
        let cache = lock(&self.starters);
        let entry = cache.as_ref().filter(|c| c.expires > Instant::now())?;
        Some(entry.suggestions.clone())
    }

    /// The personal starters last made, fresh or not.
    pub fn shown_starters(&self) -> Vec<PromptSuggestion> {
        let cache = lock(&self.starters);
        cache
            .as_ref()
            .filter(|c| c.suggestions.personal)
            .map(|c| c.suggestions.suggestions.clone())
            .unwrap_or_default()
    }

    /// Asks the model, falling back on any failure, and caches the result.
    pub async fn generate_starters(
        &self,
        generator: Generator<'_>,
        context: impl Future<Output = StarterContext>,
    ) -> PromptSuggestions {
        let attempt = async {
            let context = context.await;
            generator.ask(&context).await
        };
        let (suggestions, personal) = match tokio::time::timeout(TIMEOUT, attempt).await {
            Ok(Ok(starters)) => (starters, true),
            Ok(Err(error)) => {
                log::info!("prompt suggestions fell back: {error}");
                (fallback(), false)
            }
            Err(_) => {
                log::info!("prompt suggestions fell back: timed out");
                (fallback(), false)
            }
        };
        let fresh = if personal { FRESH } else { FALLBACK_FRESH };
        let suggestions = PromptSuggestions {
            suggestions,
            personal,
        };
        *lock(&self.starters) = Some(Cached {
            expires: Instant::now() + fresh,
            suggestions: suggestions.clone(),
        });
        suggestions
    }
}
