//! Math in `$x$` and `$$x$$`, typeset by RaTeX (a KaTeX port) into SVG
//! with its glyph outlines embedded, and shown as an image: no webview and
//! no fonts to install. A formula RaTeX cannot read shows as code, as the
//! Tauri app shows it.

use super::style;
use crate::theme::Tokens;
use gpui_kit::{
    App, Hsla, Image, ImageFormat, IntoElement, ParentElement, Pixels, Rgba, Styled, Window,
    base::text::{
        InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
        MarkdownPlugin, markdown_ast::Node,
    },
    div, img, px,
};
use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_svg::{SvgOptions, render_to_svg};
use ratex_types::{display_item::DisplayList, math_style::MathStyle};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

/// `.dbody math` is 1.1em of the 14px text, and a display formula 1.3em,
/// each times the 1.21 KaTeX draws its fonts at, as their glyphs are
/// smaller than WebKit's math font at the same size.
const INLINE_EM: f32 = 14. * 1.1 * 1.21;
const DISPLAY_EM: f32 = 14. * 1.3 * 1.21;
/// `math[display="block"]`'s margin and padding, above and below.
const DISPLAY_SPACE: f32 = 16. + 2.;

/// Adds inline and display math to `extensions`.
pub(super) fn extensions(extensions: MarkdownExtensions) -> MarkdownExtensions {
    extensions.plugin(InlineMath).plugin(DisplayMath)
}

/// A formula as parsed: its layout when RaTeX read it.
pub(super) struct Formula {
    latex: String,
    display: bool,
    list: Option<Arc<DisplayList>>,
}

impl Formula {
    pub(super) fn new(latex: &str, display: bool) -> Self {
        let options = LayoutOptions {
            style: match display {
                true => MathStyle::Display,
                false => MathStyle::Text,
            },
            ..LayoutOptions::default()
        };
        let list = ratex_parser::parse(latex)
            .ok()
            .map(|nodes| Arc::new(to_display_list(&layout(&nodes, &options))));

        Self {
            latex: latex.to_owned(),
            display,
            list,
        }
    }

    fn em(&self) -> f32 {
        match self.display {
            true => DISPLAY_EM,
            false => INLINE_EM,
        }
    }

    /// The formula drawn in `color` for a window at `scale` device pixels
    /// to a point, or `None` when RaTeX could not read it.
    pub(super) fn image(&self, color: Hsla, scale: f32) -> Option<Typeset> {
        let list = self.list.as_ref()?;
        let rgba = hex(color);
        let key = (
            self.latex.clone(),
            self.display,
            rgba.clone(),
            scale.to_bits(),
        );
        let mut cache = CACHE.lock().ok()?;

        if let Some(typeset) = cache.get(&key) {
            return Some(typeset.clone());
        }

        let typeset = typeset(list, self.em(), &rgba, scale);
        cache.insert(key, typeset.clone());
        Some(typeset)
    }
}

/// A formula ready to draw.
#[derive(Clone)]
pub(super) struct Typeset {
    pub image: Arc<Image>,
    pub width: Pixels,
    pub height: Pixels,
    /// From its top to its baseline.
    pub baseline: Pixels,
}

/// A formula's LaTeX, whether it is a display formula, its color and the
/// window's scale.
type Key = (String, bool, String, u32);

/// Formulas already drawn.
static CACHE: LazyLock<Mutex<HashMap<Key, Typeset>>> = LazyLock::new(Mutex::default);

/// GPUI rasterizes an SVG image once, at the size it declares, and scaling
/// that down loses the thin strokes of `=` and brackets, so the SVG
/// declares its size in the window's device pixels.
fn typeset(list: &DisplayList, em: f32, color: &str, scale: f32) -> Typeset {
    let options = SvgOptions {
        font_size: f64::from(em),
        padding: 0.,
        embed_glyphs: true,
        ..SvgOptions::default()
    };
    let svg = render_to_svg(list, &options);
    let (width, height) = (
        list.width as f32 * em,
        (list.height + list.depth) as f32 * em,
    );
    // RaTeX sizes the SVG in points; declare it in device pixels, and paint what it draws in black in the text's color.
    let body = svg.find('>').map_or("", |end| &svg[end + 1..]);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{}" height="{}">{}"#,
        width * scale,
        height * scale,
        body.replace("rgba(0,0,0,1)", color),
    );

    // Layout rounds the image to device pixels, and the text view drops a
    // formula whose baseline falls below its box, so both are whole device
    // pixels with the baseline inside.
    let device = |length: f32| (length * scale).round().max(1.) / scale;
    let height = device(height);

    Typeset {
        image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
        width: px(device(width)),
        height: px(height),
        baseline: px(device(list.height as f32 * em).min(height)),
    }
}

/// `color` as `#rrggbb`, its alpha left out.
fn hex(color: Hsla) -> String {
    let Rgba { r, g, b, .. } = color.into();
    let byte = |c: f32| (c.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

/// `$x$`, and `$$x$$` inside a line of text.
struct InlineMath;

impl MarkdownPlugin for InlineMath {
    fn name(&self) -> &str {
        "math"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::InlineMath(math) = node else {
            return None;
        };
        let source = cx.node_source(node).unwrap_or_default();
        let formula = Formula::new(&math.value, source.starts_with("$$"));

        Some(MarkdownNode::new("math", formula).text(source.to_owned()))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        _: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let formula = node.data::<Formula>()?;
        let tokens = Tokens::global(cx);

        let Some(typeset) = formula.image(tokens.fg, window.scale_factor()) else {
            return Some(InlineElement::new(style::code_span(node.as_text(), tokens)));
        };
        let element = img(typeset.image)
            .w(typeset.width)
            .h(typeset.height)
            .flex_none();

        Some(InlineElement::new(element).with_baseline(typeset.baseline))
    }
}

/// `$$x$$` on lines of its own.
struct DisplayMath;

impl MarkdownPlugin for DisplayMath {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "display-math"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Math(math) = node else {
            return None;
        };
        let source = cx.node_source(node).unwrap_or_default();

        Some(
            MarkdownNode::new("display-math", Formula::new(&math.value, true))
                .text(format!("$${}$$", math.value))
                .markdown(source.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = Tokens::global(cx);
        let formula = node.data::<Formula>();
        let row = div()
            .w_full()
            .flex()
            .justify_center()
            .py(px(DISPLAY_SPACE - style::GAP));

        match formula.and_then(|formula| formula.image(tokens.fg, window.scale_factor())) {
            Some(typeset) => row.child(
                img(typeset.image)
                    .w(typeset.width)
                    .h(typeset.height)
                    .flex_none(),
            ),
            None => row
                .justify_start()
                .py_0()
                .child(style::code_span(node.as_text(), tokens)),
        }
    }
}
