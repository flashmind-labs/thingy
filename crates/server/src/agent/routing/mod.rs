//! Routing among OpenRouter's providers, for every model call: the
//! providers the server learned to skip, and the guard against a provider
//! that leaks raw tool-call markup into a reply.

mod guard;
pub mod leaks;

pub use guard::Routed;

use crate::store::{LearnedIgnore, Store};
use anyhow::Result;
use flashmind::types::ProviderPreferences;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, RwLock},
};

/// The providers each model skips because they leaked markup, kept in the
/// database and mirrored here so every call reads them without waiting.
#[derive(Clone)]
pub struct LearnedIgnores {
    store: Store,
    /// By OpenRouter model id.
    by_model: Arc<RwLock<BTreeMap<String, BTreeSet<String>>>>,
}

impl LearnedIgnores {
    pub async fn load(store: Store) -> Result<Self> {
        let mut by_model: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

        for ignore in store.learned_ignores().await? {
            by_model
                .entry(ignore.model)
                .or_default()
                .insert(ignore.provider);
        }

        Ok(Self {
            store,
            by_model: Arc::new(RwLock::new(by_model)),
        })
    }

    /// The providers `model` skips.
    pub fn of(&self, model: &str) -> Vec<String> {
        self.read()
            .get(model)
            .map(|providers| providers.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Skips `provider` for `model` from now on.
    pub async fn learn(&self, model: &str, provider: &str) -> Result<()> {
        let ignore = LearnedIgnore {
            model: model.to_owned(),
            provider: provider.to_owned(),
        };
        self.store.add_learned_ignore(&ignore).await?;
        self.write()
            .entry(ignore.model)
            .or_default()
            .insert(ignore.provider);
        Ok(())
    }

    /// Lets `model` use `provider` again; `false` when it was not skipped.
    pub async fn forget(&self, model: &str, provider: &str) -> Result<bool> {
        let ignore = LearnedIgnore {
            model: model.to_owned(),
            provider: provider.to_owned(),
        };
        let removed = self.store.remove_learned_ignore(&ignore).await?;
        let mut by_model = self.write();

        if let Some(providers) = by_model.get_mut(model) {
            providers.remove(provider);

            if providers.is_empty() {
                by_model.remove(model);
            }
        }

        Ok(removed)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<String, BTreeSet<String>>> {
        // A panic while holding the lock leaves the map whole: every write
        // is one insert or remove.
        self.by_model.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, BTreeMap<String, BTreeSet<String>>> {
        self.by_model.write().unwrap_or_else(|e| e.into_inner())
    }
}

/// `routing` with `providers` added to its ignore list. A request with no
/// routing of its own would go out with the provider's defaults, so those
/// are the base here: an ignore list alone would replace them, zero data
/// retention included.
pub fn with_ignored(
    routing: Option<ProviderPreferences>,
    defaults: &ProviderPreferences,
    providers: &[String],
) -> Option<ProviderPreferences> {
    if providers.is_empty() {
        return routing;
    }

    let mut routing = routing.unwrap_or_else(|| defaults.clone());

    for provider in providers {
        if !routing.ignore.contains(provider) {
            routing.ignore.push(provider.clone());
        }
    }

    Some(routing)
}

#[cfg(test)]
#[path = "../../tests/agent_routing.rs"]
mod tests;
