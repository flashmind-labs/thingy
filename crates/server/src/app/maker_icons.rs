//! The logos OpenRouter shows for model makers, for those the app does not ship.
//! Kept in memory. Any failure just means no logo.

use crate::AsyncMutex;
use regex::Regex;
use reqwest::Client;
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};

const SITE: &str = "https://openrouter.ai";
/// How long a logo is kept, as long as OpenRouter lets caches keep it.
const KEPT_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// How long after a search that found nothing a maker is searched again.
const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ICON_BYTES: usize = 64 * 1024;
const MAX_VENDOR_LEN: usize = 64;
const MAX_KEPT: usize = 512;

/// The first brand logo a maker's page shows. Its file name is not always the
/// vendor prefix: `mistralai` has `mistral.svg`.
static BRAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"/images/icons/brands/[a-z0-9._-]+\.svg").expect("the pattern is valid")
});

#[derive(Default)]
pub(crate) struct MakerIcons {
    kept: AsyncMutex<HashMap<String, Kept>>,
}

struct Kept {
    at: Instant,
    icon: Option<String>,
}

impl MakerIcons {
    /// The SVG logo of `vendor`.
    pub(crate) async fn get(&self, vendor: &str) -> Option<String> {
        if !is_vendor(vendor) {
            return None;
        }

        if let Some(kept) = self.kept.lock().await.get(vendor) {
            let lasts = if kept.icon.is_some() {
                KEPT_FOR
            } else {
                RETRY_AFTER
            };

            if kept.at.elapsed() < lasts {
                return kept.icon.clone();
            }
        }

        let icon = fetch(vendor).await;
        let mut kept = self.kept.lock().await;

        if kept.len() >= MAX_KEPT {
            kept.clear();
        }

        kept.insert(
            vendor.to_owned(),
            Kept {
                at: Instant::now(),
                icon: icon.clone(),
            },
        );
        icon
    }
}

/// Whether `vendor` is safe as one segment of a URL path.
fn is_vendor(vendor: &str) -> bool {
    vendor.len() <= MAX_VENDOR_LEN
        && vendor.starts_with(|c: char| c.is_ascii_alphanumeric())
        && vendor
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

async fn fetch(vendor: &str) -> Option<String> {
    let client = Client::builder().timeout(TIMEOUT).build().ok()?;
    let text = async |url: String| {
        let response = client.get(url).send().await.ok()?;
        response.error_for_status().ok()?.text().await.ok()
    };

    let page = text(format!("{SITE}/{vendor}")).await?;
    let path = BRAND.find(&page)?.as_str();

    // Makers without a logo of their own show Hugging Face's.
    if path.ends_with("/huggingface.svg") && vendor != "huggingface" {
        return None;
    }

    let icon = text(format!("{SITE}{path}")).await?;
    (icon.starts_with("<svg") && icon.len() <= MAX_ICON_BYTES).then_some(icon)
}

#[cfg(test)]
#[path = "../tests/maker_icons.rs"]
mod tests;
