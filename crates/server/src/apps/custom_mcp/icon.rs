//! The icon of an added server's site: a `<link rel="icon">` on its home page, else
//! `/favicon.ico`. Any failure just means no icon. An agent can also choose one, which is
//! checked first. The app cannot load an image whose site keeps it from other sites, so the
//! server keeps a copy of those as a `data:` URL.
//!
//! A link in a chat gets its site's icon from here too, from public sites only, always as a
//! copy: the app never asks a site that a reply linked.

use crate::{
    lock,
    tools::{
        fetch::{content_type, fetch_up_to, follow_public, is_public},
        image_mime,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use html5ever::{
    tendril::StrTendril,
    tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer},
};
use reqwest::{Client, Response, header::HeaderMap, redirect::Policy};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::{net::lookup_host, time::timeout};
use url::{Host, Url};

/// How long each request for the page or the icon may take.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Most of the home page read, where the `<head>` with its links is.
const MAX_PAGE_BYTES: usize = 512 * 1024;
const MAX_REDIRECTS: usize = 3;
/// Largest image taken as an icon.
const MAX_ICON_BYTES: u64 = 5 * 1024 * 1024;
/// Largest icon kept as a copy, since every list of servers carries it.
const MAX_COPY_BYTES: usize = 256 * 1024;
const COPY_PREFIX: &str = "data:image/";
/// How long after a search that found nothing a site is searched again.
const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// When each server URL was last searched, so listing servers does not search every time.
static SEARCHED: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);

/// How long a linked site's icon is kept, in memory.
const LINKED_KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Most linked sites kept. The one fetched longest ago makes room.
const MAX_LINKED_KEPT: usize = 512;

static LINKED: LazyLock<Mutex<HashMap<Url, Kept>>> = LazyLock::new(Default::default);

struct Kept {
    at: Instant,
    icon: Option<String>,
}

/// Whether `server_url` was not searched lately, and marks it searched.
pub(crate) fn due(server_url: &str) -> bool {
    let Ok(mut searched) = SEARCHED.lock() else {
        return false;
    };
    let now = Instant::now();
    searched.retain(|_, at| now.duration_since(*at) < RETRY_AFTER);

    if searched.contains_key(server_url) {
        return false;
    }

    searched.insert(server_url.to_owned(), now);
    true
}

/// The icon of the site `server_url` is on, as an http or https URL, or as a copy when the
/// app could not load it from there.
pub(crate) async fn find(server_url: &str) -> Option<String> {
    let origin = Url::parse(server_url).ok()?.join("/").ok()?;

    if !web(&origin) {
        return None;
    }

    let client = Client::builder()
        .timeout(TIMEOUT)
        .redirect(Policy::limited(MAX_REDIRECTS))
        .build()
        .ok()?;

    if let Some(icon) = from_page(&client, origin.clone()).await {
        let shown = loaded(&client, &icon).await;
        return Some(shown.unwrap_or_else(|| icon.into()));
    }

    let favicon = origin.join("/favicon.ico").ok()?;
    loaded(&client, &favicon).await
}

/// The icon of the site a chat links, as a `data:` URL: the one its home page declares, else
/// its `/favicon.ico`. Unlike `find`, whose server the user added, every request here goes
/// only to public addresses. A site with no icon is asked again after `RETRY_AFTER`.
pub(crate) async fn linked(site: &str) -> Option<String> {
    let home = https(site)
        .filter(|site| site.port().is_none())?
        .join("/")
        .ok()?;

    if let Some(kept) = lock(&LINKED).get(&home) {
        let lasts = if kept.icon.is_some() {
            LINKED_KEPT_FOR
        } else {
            RETRY_AFTER
        };

        if kept.at.elapsed() < lasts {
            return kept.icon.clone();
        }
    }

    let icon = match timeout(TIMEOUT * 2, declared_copy(&home)).await {
        Ok(Some(icon)) => Some(icon),
        _ => {
            let favicon = home.join("/favicon.ico").ok()?;
            timeout(TIMEOUT, public_copy(&favicon)).await.ok().flatten()
        }
    };
    let mut kept = lock(&LINKED);

    if kept.len() >= MAX_LINKED_KEPT
        && !kept.contains_key(&home)
        && let Some(oldest) = kept
            .iter()
            .min_by_key(|(_, kept)| kept.at)
            .map(|(site, _)| site.clone())
    {
        kept.remove(&oldest);
    }

    kept.insert(
        home,
        Kept {
            at: Instant::now(),
            icon: icon.clone(),
        },
    );
    icon
}

/// A copy of the icon that the page at `home` links.
async fn declared_copy(home: &Url) -> Option<String> {
    let page = follow_public(home.as_str()).await.ok()?;

    if !page.response.status().is_success() {
        return None;
    }

    let body = read_capped(page.response, MAX_PAGE_BYTES).await;
    public_copy(&icon_in(&body, &page.url)?).await
}

/// A copy of the image at `url`, fetched from a public address over https.
async fn public_copy(url: &Url) -> Option<String> {
    let url = https(url.as_str())?;
    let fetched = fetch_up_to(url.as_str(), MAX_COPY_BYTES as u64)
        .await
        .ok()?;
    copy_of(fetched.content_type.as_deref(), &fetched.data).ok()
}

/// `url` when it answers, or a copy of its image when only its own site may show it.
async fn loaded(client: &Client, url: &Url) -> Option<String> {
    let response = client.get(url.clone()).send().await.ok()?;

    if !response.status().is_success() {
        return None;
    }

    if !own_site_only(response.headers()) {
        return Some(url.to_string());
    }

    let kind = content_type(&response);
    let data = read_bytes(response, MAX_COPY_BYTES + 1).await;
    copy_of(kind.as_deref(), &data).ok()
}

/// Whether the site lets only its own pages show the image, which the app is not.
fn own_site_only(headers: &HeaderMap) -> bool {
    headers
        .get("cross-origin-resource-policy")
        .is_some_and(|policy| matches!(policy.as_bytes(), b"same-site" | b"same-origin"))
}

/// The image as a `data:` URL.
fn copy_of(content_type: Option<&str>, data: &[u8]) -> Result<String, IconError> {
    let mime = mime_of(content_type, data).ok_or(IconError::NotImage)?;

    if data.len() > MAX_COPY_BYTES {
        return Err(IconError::TooLargeToCopy);
    }

    Ok(format!("data:{mime};base64,{}", STANDARD.encode(data)))
}

/// The icon the home page at `origin` links, resolved against where the page ended up.
async fn from_page(client: &Client, origin: Url) -> Option<Url> {
    let response = client.get(origin).send().await.ok()?;

    if !response.status().is_success() {
        return None;
    }

    let base = response.url().clone();
    let page = read_capped(response, MAX_PAGE_BYTES).await;
    icon_in(&page, &base)
}

pub(super) async fn read_capped(response: Response, max: usize) -> String {
    String::from_utf8_lossy(&read_bytes(response, max).await).into_owned()
}

async fn read_bytes(mut response: Response, max: usize) -> Vec<u8> {
    let mut body = Vec::new();

    while body.len() < max {
        match response.chunk().await {
            Ok(Some(chunk)) => body.extend_from_slice(&chunk),
            _ => break,
        }
    }

    body.truncate(max);
    body
}

/// The icon `page` links, resolved against `base`: the first `icon` or `shortcut icon`, else
/// the first `apple-touch-icon`. Only http and https icons count.
pub(crate) fn icon_in(page: &str, base: &Url) -> Option<Url> {
    let links = Links::default();
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(page));
    let tokenizer = Tokenizer::new(links, Default::default());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let links = tokenizer.sink.found.into_inner();

    let resolve = |href: &String| base.join(href.trim()).ok().filter(web);
    let first = |kind: IconKind| {
        links
            .iter()
            .filter(|(found, _)| *found == kind)
            .find_map(|(_, href)| resolve(href))
    };
    first(IconKind::Icon).or_else(|| first(IconKind::Touch))
}

/// Why an image cannot be an icon, worded for the agent.
#[derive(Debug, thiserror::Error)]
pub(crate) enum IconError {
    #[error("The icon must be a full https:// URL with no user name or password.")]
    NotHttps,
    #[error("The icon did not load: {0:#}.")]
    Unreachable(anyhow::Error),
    #[error("That URL is not an image. Give the URL of the image itself, not of a page.")]
    NotImage,
    #[error(
        "That site lets no other app show the image, and it is over {} KiB, too large to keep \
         a copy. Give a smaller one.",
        MAX_COPY_BYTES / 1024
    )]
    TooLargeToCopy,
}

/// What to save for an icon someone chose, once it loads as an image from the public
/// internet: its URL, or a copy when only its own site may show it.
pub(crate) async fn check(icon_url: &str) -> Result<String, IconError> {
    let url = https(icon_url).ok_or(IconError::NotHttps)?;
    let fetched = fetch_up_to(url.as_str(), MAX_ICON_BYTES)
        .await
        .map_err(IconError::Unreachable)?;

    let kind = fetched.content_type.as_deref();

    if own_site_only(&fetched.headers) {
        return copy_of(kind, &fetched.data);
    }

    mime_of(kind, &fetched.data).ok_or(IconError::NotImage)?;
    Ok(url.into())
}

/// Whether an icon a server has shows in the app. The app loads only https images; one on the
/// user's own network cannot be checked from here, so it counts as shown.
pub(crate) async fn shows(icon_url: &str) -> bool {
    if is_copy(icon_url) {
        return true;
    }

    let Some(url) = https(icon_url) else {
        return false;
    };

    on_private_network(&url).await || check(icon_url).await.is_ok_and(|shown| !is_copy(&shown))
}

/// Whether the app can load a saved icon at all: a copy, or an https URL.
pub(crate) fn loadable(icon_url: &str) -> bool {
    is_copy(icon_url) || https(icon_url).is_some()
}

fn is_copy(icon_url: &str) -> bool {
    icon_url.starts_with(COPY_PREFIX)
}

/// `text` as an https URL without credentials, the only kind the app loads from a site.
fn https(text: &str) -> Option<Url> {
    Url::parse(text.trim()).ok().filter(|url| {
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
    })
}

async fn on_private_network(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => !is_public(ip.into()),
        Some(Host::Ipv6(ip)) => !is_public(ip.into()),
        Some(Host::Domain(name)) => lookup_host((name, 443))
            .await
            .is_ok_and(|mut found| found.any(|addr| !is_public(addr.ip()))),
        None => false,
    }
}

/// The MIME type of `data` when a browser would draw it: a known picture format, or an SVG
/// served as one.
fn mime_of(content_type: Option<&str>, data: &[u8]) -> Option<&'static str> {
    let svg = content_type.is_some_and(|kind| {
        kind.split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("image/svg+xml"))
    });

    if svg {
        return Some("image/svg+xml");
    }

    // Browsers read the format of any other picture, such as an ICO, from its bytes.
    imagesize::image_type(data).ok()?;
    Some(image_mime(data).unwrap_or("image/x-icon"))
}

fn web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IconKind {
    /// `icon` or `shortcut icon`.
    Icon,
    /// `apple-touch-icon`.
    Touch,
}

/// The icon links of a page, in order, with their `href`.
#[derive(Default)]
struct Links {
    found: RefCell<Vec<(IconKind, String)>>,
}

impl TokenSink for Links {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let Token::TagToken(tag) = token else {
            return TokenSinkResult::Continue;
        };

        if tag.kind != TagKind::StartTag || &*tag.name != "link" {
            return TokenSinkResult::Continue;
        }

        let attr = |name: &str| {
            tag.attrs
                .iter()
                .find(|attr| &*attr.name.local == name)
                .map(|attr| attr.value.to_string())
        };
        let (Some(rel), Some(href)) = (attr("rel"), attr("href")) else {
            return TokenSinkResult::Continue;
        };
        let rel = rel.to_ascii_lowercase();
        let kind = if rel.split_ascii_whitespace().any(|word| word == "icon") {
            Some(IconKind::Icon)
        } else if rel
            .split_ascii_whitespace()
            .any(|word| word == "apple-touch-icon")
        {
            Some(IconKind::Touch)
        } else {
            None
        };

        if let Some(kind) = kind {
            self.found.borrow_mut().push((kind, href));
        }

        TokenSinkResult::Continue
    }
}
