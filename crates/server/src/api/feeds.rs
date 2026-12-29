//! What the apps read besides chats: updates, notice acks, charts and suggested prompts.

use super::Reply;
use crate::{
    agent::steps::Detail,
    api::router::Cx,
    protocol::*,
    routines::places::Point,
    tools::{
        FRESH_LOCATION,
        stocks::{self, StockError, Symbol},
    },
};
use chrono::Utc;

/// The longest title, in bytes, a picture is searched for.
const MAX_PICTURE_TITLE: usize = 400;
/// From here on, a distance says little about whether to go.
const FAR_METRES: f64 = 1_000_000.0;

pub(super) async fn health(_: Cx, _: Health) -> Reply<()> {
    Ok(())
}

/// One symbol's chart over another range, for a stock chart's range buttons.
pub(super) async fn stock_chart(_: Cx, req: StockChart) -> Reply<Chart> {
    let symbol = Symbol::parse(&req.symbol).map_err(|e| ApiError::bad_request(e.to_string()))?;

    match stocks::fetch(&[symbol], req.range).await {
        Ok(histories) => Ok(stocks::chart(req.range, &histories)),
        Err(StockError::NotFound(_) | StockError::NoPrices(_)) => Err(ApiError::NotFound {}),
        Err(e) => {
            log::warn!("stock chart failed: {e}; symbol={}", req.symbol);
            Err(ApiError::Internal {})
        }
    }
}

/// A picture for a card that came without one.
pub(super) async fn find_picture(cx: Cx, req: FindPicture) -> Reply<Option<String>> {
    if req.title.len() > MAX_PICTURE_TITLE {
        return Err(ApiError::bad_request("the title is too long"));
    }

    Ok(cx.app.find_picture(&cx.user, &req.title, &req.url).await)
}

/// How far a card's place is from the caller.
pub(super) async fn distance_to(cx: Cx, req: DistanceTo) -> Reply<Option<u32>> {
    let there = Point {
        latitude: req.latitude,
        longitude: req.longitude,
    };
    let metres = cx
        .user
        .get_location()
        .await?
        .filter(|fix| Utc::now() - fix.updated_at < FRESH_LOCATION)
        .map(|fix| Point::from(&fix).distance_m(there));

    Ok(metres
        .filter(|metres| *metres < FAR_METRES)
        .map(|metres| ((metres / 10.0).round() * 10.0) as u32))
}

pub(super) async fn suggest_prompts(
    cx: Cx,
    SuggestPrompts { refresh }: SuggestPrompts,
) -> Reply<PromptSuggestions> {
    Ok(cx.app.suggest_prompts(&cx.user, refresh).await)
}

/// The caller's updates after `after`, a page at a time.
pub(super) async fn get_updates(
    cx: Cx,
    GetUpdates { after, slim }: GetUpdates,
) -> Reply<UpdatePage> {
    Ok(cx.user.updates_page(after, Detail::from(slim)).await?)
}

/// Notes that the caller's app took a notice off its events stream.
pub(super) async fn ack_notice(cx: Cx, AckNotice { id }: AckNotice) -> Reply<()> {
    Ok(cx.app.store.ack_notice(cx.user.id(), id, &cx.key).await?)
}
