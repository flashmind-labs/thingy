//! Replies drawn natively, as the Tauri app's `.dbody` draws their HTML:
//! gpui-component's Markdown view styled from the skin, math typeset to
//! SVG, and fenced blocks that hooks draw as something other than code
//! (product cards here; OpenUI and Mermaid plug in the same way).
//!
//! Text goes through core's [`native_reply`] or [`native_prompt`] first, so
//! math, prices and linked addresses read as `chat/markdown.rs` reads them.

mod blocks;
mod gallery;
mod math;
mod products;
mod style;

pub use blocks::{Blocks, Fence, Parsed, ReplyBlock, ReplyMessages};
pub use gallery::MarkdownGallery;

use crate::theme::Tokens;
use gpui_kit::{
    App, ClickEvent, Context, Entity, IntoElement, MouseMoveEvent, ParentElement, Render,
    SharedString, Styled, Window,
    base::text::{Link, MarkdownExtensions, TextView, TextViewState},
    div,
    prelude::*,
};
use std::{
    ops::Range,
    sync::{Arc, Mutex},
};
use thingy_desktop_core::chat::markdown::{native_prompt, native_reply};

/// Who wrote the Markdown, which decides how it is drawn, as in
/// `chat/markdown.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    /// A reply: its fenced blocks go to the block hooks, and a single
    /// newline joins lines.
    Thingy,
    /// What the user typed: every fence stays code, and a single newline
    /// stays a line break.
    User,
}

/// One piece of reply text, kept as it streams in. Setting longer text
/// that starts with the old appends to it: the finished blocks keep their
/// layout and the new words fade in.
pub struct Reply {
    author: Author,
    state: Entity<TextViewState>,
    extensions: MarkdownExtensions,
    /// The code blocks drawn last frame and the one under the pointer,
    /// whose copy button shows.
    code: Arc<Mutex<CodeHover>>,
}

/// Which code block the pointer is over, by its range in the source.
#[derive(Debug, Default)]
struct CodeHover {
    drawn: Vec<Range<usize>>,
    over: Option<Range<usize>>,
}

impl Reply {
    /// A reply's text, its fenced blocks drawn by `blocks`.
    pub fn new(author: Author, markdown: &str, blocks: Blocks, cx: &mut Context<Self>) -> Self {
        let source = rewrite(author, markdown);
        let state = cx.new(|cx| {
            TextViewState::markdown(&source, cx)
                .selectable(true)
                // So the pointer finds the code block whose copy button shows.
                .hit_testable(true)
                .motion(style::stream_fade())
        });
        let blocks = match author {
            Author::Thingy => blocks,
            Author::User => Blocks::default(),
        };

        Self {
            author,
            state,
            extensions: blocks.extensions(),
            code: Arc::default(),
        }
    }

    /// Shows `markdown` instead, the whole text so far.
    pub fn set_markdown(&mut self, markdown: &str, cx: &mut Context<Self>) {
        let source = rewrite(self.author, markdown);
        self.state
            .update(cx, |state, cx| state.set_text(&source, cx));
    }

    fn hover(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let offset = self
            .state
            .read(cx)
            .source_offset_for_point(event.position)
            .map(|hit| hit.offset());
        let Ok(mut code) = self.code.lock() else {
            return;
        };
        let over =
            offset.and_then(|at| code.drawn.iter().find(|range| range.contains(&at)).cloned());

        if over != code.over {
            code.over = over;
            cx.notify();
        }
    }
}

impl Render for Reply {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Tokens::global(cx);
        if let Ok(mut code) = self.code.lock() {
            code.drawn.clear();
        }
        let code = self.code.clone();

        // The id keeps state a block holds, such as an OpenUI view's, apart
        // from other replies' blocks at the same place in their text.
        div()
            .id(("reply", cx.entity_id().as_u64()))
            .w_full()
            .text_size(style::BODY.0)
            .line_height(style::BODY.1)
            .text_color(tokens.fg)
            .font_family(tokens.body.clone())
            .on_mouse_move(cx.listener(Self::hover))
            .child(
                TextView::new(&self.state)
                    .style(style::reply(tokens))
                    .inline_code_style(style::inline_code(tokens))
                    .list_style(style::list_marker(tokens))
                    .blockquote_style(style::blockquote(tokens))
                    .markdown_extensions(self.extensions.clone())
                    .link(|link, _| safe_link(link))
                    .on_link_click(open_link)
                    .code_block_actions(move |block, _, cx| {
                        let range = block.span.map(|span| span.start..span.end);
                        let shown = match (code.lock(), range) {
                            (Ok(mut code), Some(range)) => {
                                let shown = code.over.as_ref() == Some(&range);
                                code.drawn.push(range);
                                shown
                            }
                            _ => false,
                        };
                        style::copy_button(block.code(), shown, cx)
                    }),
            )
    }
}

/// The Markdown as the view should parse it.
fn rewrite(author: Author, markdown: &str) -> String {
    match author {
        Author::Thingy => native_reply(markdown),
        Author::User => native_prompt(markdown),
    }
}

/// Only web and mail links stay links, as the HTML cleaner keeps them; any
/// other shows as its text.
fn safe_link(link: &Link) -> Option<Link> {
    let url = link.url.trim();
    let web = ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| url.len() > scheme.len() && url[..scheme.len()].eq_ignore_ascii_case(scheme));

    web.then(|| link.clone())
}

fn open_link(url: &SharedString, _: &ClickEvent, _: &mut Window, cx: &mut App) {
    cx.open_url(url);
}

#[cfg(test)]
#[path = "../tests/markdown.rs"]
mod tests;
