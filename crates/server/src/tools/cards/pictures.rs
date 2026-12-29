//! Pictures for the cards of a reply that come without one that loads.

use crate::tools::{cards::image::page_image, search::SearchTool};
use reqwest::Url;
use std::{collections::VecDeque, sync::Mutex};

/// Pages whose picture is remembered: a chat draws its cards each time it opens, and a search
/// costs money.
const REMEMBERED: usize = 1000;

/// The pictures found lately, by page.
#[derive(Default)]
pub(crate) struct Pictures {
    /// Oldest first; `None` for a page with no picture.
    found: Mutex<VecDeque<(String, Option<String>)>>,
}

impl Pictures {
    /// A picture of `title` for its page `url`: the page's link preview image, else image search
    /// on the same site, for a page that blocks direct fetches.
    pub(crate) async fn find(
        &self,
        title: &str,
        url: &str,
        search: Option<&SearchTool>,
    ) -> Option<String> {
        let host = public_host(url)?;
        let known = crate::lock(&self.found)
            .iter()
            .find(|(page, _)| page == url)
            .map(|(_, picture)| picture.clone());

        if let Some(picture) = known {
            return picture;
        }

        let picture = match (page_image(url).await, search) {
            (Some(picture), _) => Some(picture),
            (None, Some(search)) => {
                let site = host.strip_prefix("www.").unwrap_or(&host);
                search.find_image(&image_query(site, title), &host).await
            }
            (None, None) => None,
        };
        let mut found = crate::lock(&self.found);

        if found.len() == REMEMBERED {
            found.pop_front();
        }

        found.push_back((url.to_owned(), picture.clone()));
        picture
    }
}

/// Builds an image search query for a card whose page gave no preview photo.
fn image_query(site: &str, title: &str) -> String {
    let site = site.trim();

    if site.is_empty()
        || title
            .to_ascii_lowercase()
            .contains(&site.to_ascii_lowercase())
    {
        return title.to_owned();
    }

    format!("{site} {title}")
}

/// The host of an http(s) page on a public domain name.
fn public_host(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;

    if !matches!(parsed.scheme(), "http" | "https") || url.len() > 2048 {
        return None;
    }

    let host = parsed.domain()?;
    (host != "localhost" && !host.ends_with(".localhost") && host.contains('.'))
        .then(|| host.to_owned())
}
