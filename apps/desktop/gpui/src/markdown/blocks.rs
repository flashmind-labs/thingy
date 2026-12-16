//! The hook that draws a reply's fenced blocks as something other than
//! code. Product cards use it here; OpenUI and Mermaid register the same
//! way. Math, a construct of its own rather than a fence, is added beside.

use super::{math, products::Products, style};
use crate::openui::{OnMessage, OpenUiBlock};
use gpui_kit::{
    AnyElement, App, ElementId, Global, IntoElement, Window,
    base::text::{MarkdownExtensions, MarkdownNode, MarkdownParseContext, markdown_ast::Node},
};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use thingy_desktop_core::chat::markdown::{closed, code_block_link, is_openui};

/// A fenced code block in a reply, as a [`ReplyBlock`] sees it.
#[derive(Debug, Clone, Copy)]
pub struct Fence<'a> {
    /// The info string's first word, `openui` in ```` ```openui ````; empty
    /// for an indented block.
    pub lang: &'a str,
    /// What is between the fences.
    pub code: &'a str,
    /// Whether its closing fence has come: false while it streams in.
    pub closed: bool,
}

/// A block a [`ReplyBlock`] parsed, as its renderer gets it.
pub struct Parsed<T> {
    /// Where the block starts in the reply's source. It stays the same
    /// while the block streams in, so a renderer can key state on it
    /// (`window.use_keyed_state`), such as an OpenUI form's fields.
    pub at: usize,
    /// Whether its closing fence had come when it was parsed.
    pub closed: bool,
    pub data: T,
}

/// A kind of fenced block a reply draws natively, such as a row of
/// product cards, an OpenUI view or a Mermaid diagram.
///
/// `parse` runs on a background thread while the reply parses, and again
/// for the last block each time more streams in; blocks before it keep
/// what they parsed. `render` runs every frame on the main thread.
pub trait ReplyBlock: Send + Sync + 'static {
    /// What a block parses into.
    type Data: Send + Sync + 'static;

    /// A name for its blocks, unique among the registered kinds.
    fn name(&self) -> &'static str;

    /// The block's data, or `None` to leave it to the next kind, and to
    /// draw it as code when no kind takes it.
    fn parse(&self, fence: &Fence) -> Option<Self::Data>;

    /// Draws a block it parsed, as wide as the reply.
    fn render(&self, block: &Parsed<Self::Data>, window: &mut Window, cx: &mut App) -> AnyElement;
}

/// The kinds of block a reply draws natively, tried in the order added.
/// Build it once per view and keep it: each build counts as a new parser,
/// which parses the reply again.
#[derive(Clone)]
pub struct Blocks {
    extensions: MarkdownExtensions,
}

impl Default for Blocks {
    /// Math only: what the user typed, whose fences all stay code.
    fn default() -> Self {
        let extensions = math::extensions(MarkdownExtensions::default().raw_html(false));
        Self { extensions }.with(LinkedCode)
    }
}

impl Blocks {
    /// What a reply draws: math, rows of product cards and OpenUI views.
    pub fn reply() -> Self {
        Self::default().with(Products).with(OpenUi)
    }

    /// Adds a kind of block, tried after the ones before it.
    pub fn with<B: ReplyBlock>(self, block: B) -> Self {
        let block = Arc::new(block);
        let name = block.name();
        let parser = block.clone();
        let extensions = self
            .extensions
            .block_parser(move |node, cx| parse(&*parser, node, cx))
            .block_renderer(name, move |node, window, cx| {
                match node.data::<Parsed<B::Data>>() {
                    Some(parsed) => block.render(parsed, window, cx),
                    None => gpui_kit::Empty.into_any_element(),
                }
            })
            .parser_revision(next_revision());

        Self { extensions }
    }

    pub(super) fn extensions(&self) -> MarkdownExtensions {
        self.extensions.clone()
    }
}

fn parse<B: ReplyBlock>(
    block: &B,
    node: &Node,
    cx: &MarkdownParseContext<'_>,
) -> Option<MarkdownNode> {
    let Node::Code(code) = node else {
        return None;
    };
    let source = cx.node_source(node).unwrap_or_default();
    let at = cx.offset() + node.position().map_or(0, |p| p.start.offset);
    let lang = code.lang.as_deref().unwrap_or_default();
    // An indented block has no fences to wait for.
    let fenced = source.trim_start().starts_with(['`', '~']);
    let fence = Fence {
        lang,
        code: &code.value,
        closed: !fenced || closed(source),
    };
    let data = block.parse(&fence)?;
    let parsed = Parsed {
        at,
        closed: fence.closed,
        data,
    };

    Some(
        MarkdownNode::new(block.name(), parsed)
            .text(code.value.clone())
            .markdown(source.to_owned()),
    )
}

/// A plain code block that holds one web address, drawn as code that
/// links to it, as `chat/markdown.rs` links it.
pub(super) struct LinkedCode;

impl ReplyBlock for LinkedCode {
    type Data = String;

    fn name(&self) -> &'static str {
        "linked-code"
    }

    fn parse(&self, fence: &Fence) -> Option<String> {
        code_block_link(fence.lang, fence.code).map(str::to_owned)
    }

    fn render(&self, block: &Parsed<String>, _: &mut Window, cx: &mut App) -> AnyElement {
        style::linked_code(&block.data, block.at, cx).into_any_element()
    }
}

/// Where a reply's OpenUI blocks send a button's message or a form's
/// values; the chat sends them as the user's next message. Without it they
/// go nowhere.
pub struct ReplyMessages(pub OnMessage);

impl Global for ReplyMessages {}

/// A ```openui block, drawn by [`OpenUiBlock`]. One entity per block,
/// keyed by where it starts, so it takes the longer source as the reply
/// streams on and keeps what the reader typed.
struct OpenUi;

impl ReplyBlock for OpenUi {
    type Data = String;

    fn name(&self) -> &'static str {
        "openui"
    }

    fn parse(&self, fence: &Fence) -> Option<String> {
        is_openui(fence.lang).then(|| fence.code.to_owned())
    }

    fn render(&self, block: &Parsed<String>, window: &mut Window, cx: &mut App) -> AnyElement {
        let streaming = !block.closed;
        let view = window.use_keyed_state(
            ElementId::named_usize("openui", block.at),
            cx,
            |window, cx| {
                let send: OnMessage = Rc::new(|text, window, cx| {
                    if let Some(ReplyMessages(send)) = cx.try_global::<ReplyMessages>() {
                        send.clone()(text, window, cx);
                    }
                });
                OpenUiBlock::new(&block.data, streaming, send, window, cx)
            },
        );

        view.update(cx, |view, cx| {
            view.set_source(&block.data, streaming, window, cx)
        });
        view.into_any_element()
    }
}

/// A parser revision no other registration has, so a view keeps its
/// parsed reply only while it keeps the same `Blocks`.
fn next_revision() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
