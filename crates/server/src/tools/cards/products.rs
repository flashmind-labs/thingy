use crate::tools::{
    cards::image::{check, page_image},
    search::SearchTool,
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const NAME: &str = "show_products";
const MAX_PRODUCTS: usize = 6;
const MAX_TITLE: usize = 200;
const MAX_NOTE: usize = 120;

/// Shows products as cards under the reply, each checked here.
pub(crate) struct ShowProductsTool {
    pub(crate) search: Option<Arc<SearchTool>>,
}

#[derive(Debug, Deserialize)]
struct Args {
    products: Vec<Requested>,
}

/// A product as the model gives it.
#[derive(Debug, Deserialize)]
struct Requested {
    title: String,
    url: String,
    store: Option<String>,
    price: Option<f64>,
    was: Option<f64>,
    currency: Option<String>,
    image: Option<String>,
    rating: Option<f64>,
    reviews: Option<u64>,
    note: Option<String>,
}

/// A product card; `currency` is set with `price`, and `was` only when above it.
#[derive(Debug, PartialEq, Serialize)]
struct Card {
    title: String,
    url: String,
    store: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    was: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    currency: Option<Currency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reviews: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

/// An ISO 4217 code such as `EUR`: three uppercase letters.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
struct Currency(String);

impl Currency {
    fn parse(code: &str) -> Option<Self> {
        let code = code.trim().to_ascii_uppercase();
        (code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())).then_some(Self(code))
    }
}

#[derive(Debug, Serialize)]
struct Shown {
    action: &'static str,
    products: Vec<Card>,
    /// What was left out and why, for the model.
    dropped: Vec<String>,
}

#[async_trait]
impl Tool for ShowProductsTool {
    fn name(&self) -> &str {
        NAME
    }
    fn description(&self) -> &str {
        "Show products to the user as cards under your reply: title, shop, price, picture, rating. Use it whenever the user is shopping, after searching. Only use what a tool or page gave you: the real product page URL, the price you saw, and any product photo URL from web_search (with images: true) or web_scrape. Leave out a field you do not know. Links and images are checked, and anything dropped is reported back."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "products": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_PRODUCTS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "maxLength": MAX_TITLE },
                            "url": { "type": "string", "description": "The product's own page" },
                            "store": { "type": "string", "description": "The shop's name; defaults to the URL's domain" },
                            "price": { "type": "number", "exclusiveMinimum": 0, "description": "The current price as a plain number, like 249.99" },
                            "was": { "type": "number", "exclusiveMinimum": 0, "description": "The price before a discount" },
                            "currency": { "type": "string", "description": "ISO 4217 code of price and was, like EUR or USD" },
                            "image": { "type": "string", "description": "https URL of a product photo" },
                            "rating": { "type": "number", "minimum": 0, "maximum": 5 },
                            "reviews": { "type": "integer", "minimum": 0 },
                            "note": { "type": "string", "maxLength": MAX_NOTE, "description": "Why pick this one, in a few words" }
                        },
                        "required": ["title", "url"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["products"],
            "additionalProperties": false
        })
    }
    /// Checking images and reading pages for missing ones takes up to 30 s.
    fn timeout_secs(&self) -> Option<u64> {
        Some(60)
    }
    fn humanize(&self, _args: &Value) -> String {
        "Showing products…".into()
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let args: Args = match ctx.parse_args(NAME) {
            Ok(args) => args,
            Err(e) => return Ok(ToolResult::failure(ctx.tool_call_id, e.to_string())),
        };

        if args.products.is_empty() || args.products.len() > MAX_PRODUCTS {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("Show between 1 and {MAX_PRODUCTS} products."),
            ));
        }

        let mut dropped = Vec::new();
        let mut cards = Vec::new();

        for requested in args.products {
            match card(requested, &mut dropped) {
                Ok(card) => cards.push(card),
                Err(reason) => dropped.push(reason),
            }
        }

        if cards.is_empty() {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("No product could be shown. {}", dropped.join("; ")),
            ));
        }

        let images = cards
            .iter_mut()
            .map(|card| CardImage {
                title: &card.title,
                url: &card.url,
                site: &card.store,
                image: &mut card.image,
            })
            .collect();
        fill_images(images, self.search.as_deref(), &mut dropped).await;

        let shown = Shown {
            action: NAME,
            products: cards,
            dropped,
        };
        Ok(ToolResult::success(
            ctx.tool_call_id,
            serde_json::to_string(&shown)?,
        ))
    }
}

/// The card for `requested`, or why not; bad fields are noted in `dropped`.
fn card(requested: Requested, dropped: &mut Vec<String>) -> Result<Card, String> {
    let title = clip(&requested.title, MAX_TITLE);

    if title.is_empty() {
        return Err("a product without a title".to_owned());
    }

    let url = requested.url.trim();
    let host = public_host(url).ok_or_else(|| format!("{title}: {url} is not a web page"))?;
    let store = requested
        .store
        .as_deref()
        .map(|s| clip(s, 60))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| host.strip_prefix("www.").unwrap_or(&host).to_owned());
    let price = requested.price.filter(|p| p.is_finite() && *p > 0.0);
    let currency = requested.currency.as_deref().and_then(Currency::parse);
    let (price, currency) = match (price, currency) {
        (Some(price), Some(currency)) => (Some(price), Some(currency)),
        (Some(_), None) => {
            dropped.push(format!("price of {title}: no ISO currency code"));
            (None, None)
        }
        _ => (None, None),
    };
    let was = requested
        .was
        .filter(|was| price.is_some_and(|price| was.is_finite() && *was > price));
    let image = requested
        .image
        .map(|i| i.trim().to_owned())
        .filter(|i| !i.is_empty());
    let rating = requested.rating.filter(|r| (0.0..=5.0).contains(r));
    let note = requested
        .note
        .as_deref()
        .map(|n| clip(n, MAX_NOTE))
        .filter(|n| !n.is_empty());
    Ok(Card {
        title,
        url: url.to_owned(),
        store,
        price,
        was,
        currency,
        image,
        rating,
        reviews: requested.reviews,
        note,
    })
}

/// Builds an image search query for a card whose page gave no preview photo.
pub(crate) fn image_query(site: &str, title: &str) -> String {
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
pub(crate) fn public_host(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;

    if !matches!(parsed.scheme(), "http" | "https") || url.len() > 2048 {
        return None;
    }

    let host = parsed.domain()?;
    (host != "localhost" && !host.ends_with(".localhost") && host.contains('.'))
        .then(|| host.to_owned())
}

pub(crate) fn clip(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// The picture of a card to show, `None` when it has none.
pub(crate) struct CardImage<'a> {
    pub(crate) title: &'a str,
    /// The page the card opens.
    pub(crate) url: &'a str,
    /// The shop or site of the page.
    pub(crate) site: &'a str,
    pub(crate) image: &'a mut Option<String>,
}

/// Drops the pictures that do not load, noting why in `dropped`, then looks
/// for one for each card without: its page's link preview image, else image
/// search on the same site for a page that blocks direct fetches.
pub(crate) async fn fill_images(
    mut cards: Vec<CardImage<'_>>,
    search: Option<&SearchTool>,
    dropped: &mut Vec<String>,
) {
    let checks = cards.iter().map(|card| async move {
        match card.image.as_deref() {
            Some(url) => check(url).await.err(),
            None => None,
        }
    });
    let failures = futures::future::join_all(checks).await;

    for (card, failure) in cards.iter_mut().zip(failures) {
        if let Some(reason) = failure {
            dropped.push(format!("image of {}: {reason}", card.title));
            *card.image = None;
        }
    }

    let previews = cards.iter().map(|card| async move {
        if card.image.is_some() {
            return None;
        }

        if let Some(found) = page_image(card.url).await {
            return Some(found);
        }

        let host = public_host(card.url)?;
        search?
            .find_image(&image_query(card.site, card.title), &host)
            .await
    });
    let previews = futures::future::join_all(previews).await;

    for (card, preview) in cards.iter_mut().zip(previews) {
        if preview.is_some() {
            *card.image = preview;
        }
    }
}
