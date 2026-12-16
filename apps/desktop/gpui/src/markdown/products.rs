//! ```product blocks as a row of cards that scrolls sideways (`.dprods`).
//! Core joins blocks in a row into one, so a block holds one product's
//! JSON after another. Clicking a card opens the shop; its corner button
//! copies the link.

use super::{Fence, Parsed, ReplyBlock};
use crate::{
    theme::Tokens,
    ui::{Icon, icon},
};
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Window, div, img, prelude::FluentBuilder, px,
};
use thingy_desktop_core::chat::products::{Product, ProductCard};

/// The kind of block for ```product.
pub struct Products;

/// One card of a row: a product, or one still streaming in.
#[derive(Debug, Clone)]
pub enum Card {
    Product(Box<ProductCard>),
    Pending,
}

impl ReplyBlock for Products {
    type Data = Vec<Card>;

    fn name(&self) -> &'static str {
        "product"
    }

    /// The row's cards. A block that does not parse whole stays code, as
    /// does one that is not a product, unless it is still streaming in.
    fn parse(&self, fence: &Fence) -> Option<Vec<Card>> {
        if fence.lang != "product" {
            return None;
        }

        let mut cards = Vec::new();
        let values =
            serde_json::Deserializer::from_str(fence.code).into_iter::<serde_json::Value>();

        for value in values {
            let product = value
                .ok()
                .and_then(|value| Product::parse(&value.to_string()));

            match product {
                Some(product) => cards.push(Card::Product(Box::new(product.into()))),
                None if !fence.closed => {
                    cards.push(Card::Pending);
                    break;
                }
                None => return None,
            }
        }

        if cards.is_empty() {
            if fence.closed {
                return None;
            }
            cards.push(Card::Pending);
        }

        Some(cards)
    }

    fn render(&self, block: &Parsed<Vec<Card>>, _: &mut Window, cx: &mut App) -> AnyElement {
        let tokens = Tokens::global(cx);

        div()
            .id(ElementId::named_usize("products", block.at))
            .w_full()
            .flex()
            .gap(px(10.))
            .overflow_x_scroll()
            .mt(px(2.))
            .pb(px(4.))
            .children(
                block
                    .data
                    .iter()
                    .enumerate()
                    .map(|(i, card)| self::card(card, block.at + i, tokens)),
            )
            .into_any_element()
    }
}

/// `.dprod`: 208px wide, a picture 116px tall over the store, the title
/// in two lines at most, the price and the rest.
fn card(card: &Card, key: usize, tokens: &Tokens) -> AnyElement {
    let frame = div()
        .id(ElementId::named_usize("product", key))
        .flex_none()
        .w(px(208.))
        .relative()
        .flex()
        .flex_col()
        .rounded(px(16.))
        .border(px(1.5))
        .border_color(tokens.border)
        .bg(tokens.elev)
        .overflow_hidden()
        .shadow(vec![gpui_kit::BoxShadow::new(
            px(0.),
            px(3.),
            tokens.border,
        )])
        .text_color(tokens.fg);

    let Card::Product(product) = card else {
        return frame
            .min_h(px(220.))
            .child(div().h(px(116.)).bg(tokens.elev))
            .into_any_element();
    };

    let url = SharedString::from(product.url.clone());
    let copied = url.clone();
    let picture =
        div()
            .h(px(116.))
            .bg(tokens.elev)
            .when_some(product.image.clone(), |this, image| {
                this.child(
                    img(SharedString::from(image))
                        .size_full()
                        .bg(gpui_kit::white())
                        .object_fit(ObjectFit::Contain),
                )
            });
    let price = match &product.price {
        Some(price) => div()
            .flex()
            .items_baseline()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(price.clone()),
            )
            .when_some(product.was.clone(), |this, was| {
                this.child(
                    div()
                        .text_size(px(12.))
                        .text_color(tokens.muted)
                        .line_through()
                        .child(was),
                )
            }),
        None => div()
            .text_size(px(12.))
            .text_color(tokens.muted)
            .child("See price on the site"),
    };
    let info = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .pt(px(10.))
        .px(px(12.))
        .pb(px(12.))
        .child(
            div()
                .text_size(px(11.))
                .text_color(tokens.muted)
                .child(product.store.clone()),
        )
        .child(
            div()
                .text_size(px(13.5))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .min_h(px(36.))
                .line_clamp(2)
                .child(product.title.clone()),
        )
        .child(price)
        .when_some(product.meta.clone(), |this, meta| {
            this.child(
                div()
                    .text_size(px(12.))
                    .text_color(tokens.muted)
                    .child(meta),
            )
        });
    let (accent, border_hi) = (tokens.accent, tokens.border_hi);
    let copy = div()
        .id(ElementId::named_usize("product-copy", key))
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .size(px(30.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(tokens.elev)
        .border(px(1.5))
        .border_color(tokens.border)
        .cursor_pointer()
        .hover(move |style| style.border_color(accent))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
        })
        .child(icon(Icon::Copy, 14., tokens.fg));

    frame
        .cursor_pointer()
        .hover(move |style| style.border_color(border_hi))
        .on_click(move |_, _, cx| cx.open_url(&url))
        .child(picture)
        .child(info)
        .child(copy)
        .into_any_element()
}
