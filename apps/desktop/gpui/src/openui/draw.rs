//! Draws a block's tree with Thingy's 25 components, each following its
//! `.oui-*` rule in `dist/style.css` and its component in
//! `ui/openui-library.tsx`. Known gaps: GPUI has no letter spacing, so
//! uppercase labels set no tracking, and tables size their columns from
//! their widest cell rather than by the browser's table layout.

use super::actions::FieldValue;
use super::block::{Drawn, EditorKind, FieldKind, OpenUiBlock, SeenField, children, elements_in};
use crate::{
    theme::{LabelCase, Tokens, mix},
    ui::{Menu, MenuLine, Switch, spinner, tooltip},
};
use gpui_kit::{
    AnyElement, BoxShadow, ClickEvent, Context, Div, ElementId, Focusable, FontWeight, Hsla,
    IntoElement, ParentElement, Render, Role, SharedString, Styled, TestSupportExt, TextRun,
    Window, anchored, canvas,
    component::input::{Input, Textarea},
    deferred, div, font,
    prelude::*,
    px, relative,
};
use thingy_openui::{ButtonAction, Component, Element, Value};

const WAIT_HINT: &str = "Wait for the reply to finish";

/// `.oui-grid`'s `minmax(130px, 1fr)` and gap.
const GRID_MIN: f32 = 130.;
const GRID_GAP: f32 = 8.;

/// The tones a component takes, with the two `.tone-*` rules the CSS adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Ok,
    Warn,
    Err,
    Accent,
    Muted,
    Info,
    Mono,
}

impl Tone {
    fn read(element: &Element, prop: &str) -> Option<Self> {
        match element.prop(prop)?.as_str()? {
            "ok" => Some(Self::Ok),
            "warn" => Some(Self::Warn),
            "err" => Some(Self::Err),
            "accent" => Some(Self::Accent),
            "muted" => Some(Self::Muted),
            "info" => Some(Self::Info),
            "mono" => Some(Self::Mono),
            _ => None,
        }
    }

    fn color(self, t: &Tokens) -> Hsla {
        match self {
            Self::Ok => t.ok,
            Self::Warn => t.warn,
            Self::Err => t.err,
            Self::Accent => t.accent,
            Self::Muted | Self::Mono => t.muted,
            Self::Info => t.link,
        }
    }
}

/// What every component draws with.
struct Paint<'a> {
    block: &'a OpenUiBlock,
    t: &'a Tokens,
}

impl Render for OpenUiBlock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let empty = matches!(self.drawn, Drawn::Empty);

        // A finished block with nothing to draw shows as the code it is.
        if empty && !self.streaming {
            return source_as_code(&self.source, &t).into_any_element();
        }

        let tool = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .px(px(6.))
                .py(px(2.))
                .rounded(t.radius_sm)
                .text_size(px(11.))
                .line_height(px(14.))
                .text_color(t.muted)
                .hover(|s| s.text_color(t.fg).bg(t.elev))
                .child(label)
        };
        let tools = div()
            .absolute()
            .top(px(-22.))
            .right_0()
            .flex()
            .gap(px(2.))
            .opacity(if self.show_source { 1. } else { 0. })
            .group_hover("oui-block", |s| s.opacity(1.))
            .child(
                tool(
                    "oui-source",
                    if self.show_source {
                        "View UI"
                    } else {
                        "Source"
                    },
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_source(cx)))
                .test_support(),
            )
            .child(
                tool("oui-copy", if self.copied { "Copied" } else { "Copy" })
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.copy(cx)))
                    .test_support(),
            );

        // `.oui-source`: long lines scroll sideways inside the box.
        let source = self.show_source.then(|| {
            div()
                .id("oui-source-view")
                .overflow_x_scroll()
                .p(px(10.))
                .px(px(12.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .rounded(t.radius)
                .font_family(t.mono.clone())
                .text_size(px(11.5))
                .line_height(px(17.25))
                .text_color(t.fg)
                .child(
                    div().whitespace_nowrap().children(
                        self.source
                            .lines()
                            .map(|line| div().child(SharedString::from(line.to_owned()))),
                    ),
                )
                .children(
                    self.problems
                        .iter()
                        .map(|problem| div().mt(px(6.)).text_color(t.warn).child(problem.clone())),
                )
        });

        let body = match (&self.drawn, self.show_source) {
            (Drawn::Tree(root), false) => {
                let paint = Paint { block: self, t: &t };
                let width = if self.width > 0. { self.width } else { 600. };
                let entity = cx.entity();
                Some(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(
                            canvas(
                                move |bounds, _, cx| {
                                    let width = f32::from(bounds.size.width);
                                    entity.update(cx, |block, cx| block.set_width(width, cx));
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .child(paint.node(root, &"root".into(), width, true, window, cx)),
                )
            }
            _ => None,
        };
        let loading = empty.then(|| loading(&t, cx));

        div()
            .id(("oui-block", cx.entity_id()))
            .group("oui-block")
            .relative()
            .flex()
            .flex_col()
            .font_family(t.body.clone())
            .text_color(t.fg)
            .child(tools)
            .children(source)
            .children(body)
            .children(loading)
            .into_any_element()
    }
}

/// `.oui-loading`: a spinning dot and "Drawing".
fn loading(t: &Tokens, cx: &Context<OpenUiBlock>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .py(px(12.))
        .rounded(t.radius)
        .bg(t.elev)
        .text_size(px(12.5))
        .text_color(t.muted)
        .child(spinner(10., cx))
        .child("Drawing")
}

/// A reply's code block (`.dbody pre`), for a block with nothing to draw.
fn source_as_code(source: &str, t: &Tokens) -> Div {
    div()
        .px(px(10.))
        .py(px(8.))
        .rounded(t.radius_sm)
        .bg(t.elev)
        .border_1()
        .border_color(t.border)
        .font_family(t.mono.clone())
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(t.fg)
        .children(source.lines().map(|line| {
            div()
                .whitespace_nowrap()
                .child(SharedString::from(line.to_owned()))
        }))
}

/// Text set at `size` with `line` as its line height, a ratio as in CSS.
fn sized(d: Div, size: f32, line: f32) -> Div {
    d.text_size(px(size)).line_height(px(size * line))
}

/// A scalar prop as text: strings as they are, numbers as JavaScript
/// writes them.
fn text(element: &Element, prop: &str) -> Option<SharedString> {
    match element.prop(prop)? {
        Value::Str(text) => Some(text.clone().into()),
        Value::Num(_) | Value::Bool(_) => Some(element.prop(prop)?.to_js_string().into()),
        _ => None,
    }
}

impl Paint<'_> {
    fn line(&self) -> Hsla {
        self.t.fg.opacity(0.08)
    }

    fn soft(&self) -> Hsla {
        self.t.fg.opacity(0.05)
    }

    /// `.oui-stat-label`, `.oui-field-label`, `.oui-chart-head`.
    fn label(&self, text: SharedString) -> Div {
        let t = self.t;
        let text: SharedString = match t.label_case {
            LabelCase::Upper => text.to_uppercase().into(),
            LabelCase::AsWritten => text,
        };

        div()
            .text_size(t.label_size)
            .line_height(t.label_size * 1.3)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.muted)
            .child(text)
    }

    /// A box with the card look (`.oui-card, .oui-stat, .oui-chart, .oui-table-wrap`).
    fn boxed(&self) -> Div {
        div()
            .border_1()
            .border_color(self.t.border)
            .rounded(self.t.radius)
            .bg(self.t.elev)
    }

    fn node(
        &self,
        element: &Element,
        path: &SharedString,
        width: f32,
        last: bool,
        window: &mut Window,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let t = self.t;

        match element.component {
            Component::Stack => {
                let gap = match element.prop("gap").and_then(Value::as_str) {
                    Some("s") => 6.,
                    Some("l") => 16.,
                    _ => 10.,
                };
                let row = element.prop("direction").and_then(Value::as_str) == Some("row");
                let d = div().flex().gap(px(gap));
                let d = match row {
                    true => d.flex_row().flex_wrap().items_center(),
                    false => d.flex_col(),
                };
                // A row's items take the width their content asks for.
                let inner = if row { f32::INFINITY } else { width };
                d.children(self.kids(element, "children", path, inner, window, cx))
                    .into_any_element()
            }
            Component::Grid => self.grid(element, path, width, window, cx),
            Component::Card => {
                let inner = width - 30.;
                let kids = children(element, "children", path);
                let count = kids.len();
                let drawn: Vec<AnyElement> = kids
                    .into_iter()
                    .enumerate()
                    .map(|(at, (child, path))| match child.component {
                        // `.oui-card > .oui-form` drops its own box.
                        Component::Form => self.form(child, &path, inner, true, window, cx),
                        _ => self.node(child, &path, inner, at + 1 == count, window, cx),
                    })
                    .collect();
                self.boxed()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(drawn)
                    .into_any_element()
            }
            Component::Divider => div()
                .my(px(2.))
                .h(px(1.))
                .bg(self.line())
                .into_any_element(),
            Component::Tab => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(self.kids(element, "children", path, width, window, cx))
                .into_any_element(),
            Component::Tabs => self.tabs(element, path, width, window, cx),
            Component::Heading => div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    sized(div(), 16., 1.25)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .children(text(element, "title")),
                )
                .children(
                    text(element, "subtitle")
                        .filter(|sub| !sub.is_empty())
                        .map(|sub| sized(div(), 12.5, 1.4).text_color(t.muted).child(sub)),
                )
                .into_any_element(),
            Component::Text => {
                let tone = Tone::read(element, "tone");
                let d = match tone {
                    Some(Tone::Mono) => sized(div(), 12., 1.5)
                        .font_family(t.mono.clone())
                        .text_color(t.muted),
                    Some(tone) => sized(div(), 13.5, 1.45).text_color(tone.color(t)),
                    None => sized(div(), 13.5, 1.45).text_color(t.fg),
                };
                d.children(text(element, "text")).into_any_element()
            }
            Component::Badge => self
                .badge(
                    text(element, "text").unwrap_or_default(),
                    Tone::read(element, "tone"),
                )
                .into_any_element(),
            Component::Callout => {
                let tone = Tone::read(element, "tone").map_or(t.link, |tone| tone.color(t));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(14.))
                    .py(px(11.))
                    .rounded(t.radius)
                    .bg(Into::<Hsla>::into(mix(tone.into(), 0.12, t.elev.into())))
                    .border_1()
                    .border_color(tone.opacity(0.28))
                    .text_size(px(13.))
                    .line_height(px(13. * 1.45))
                    .text_color(t.fg)
                    .children(
                        text(element, "title")
                            .filter(|title| !title.is_empty())
                            .map(|title| {
                                sized(div(), 13.5, 1.3)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tone)
                                    .child(title)
                            }),
                    )
                    .children(text(element, "text").map(|body| div().child(body)))
                    .into_any_element()
            }
            Component::Stat => {
                let tone = Tone::read(element, "tone").map_or(t.muted, |tone| tone.color(t));
                self.boxed()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .px(px(14.))
                    .py(px(12.))
                    .min_w_0()
                    .child(self.label(text(element, "label").unwrap_or_default()))
                    .child(
                        sized(div(), 22., 1.2)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .children(text(element, "value")),
                    )
                    .children(
                        text(element, "detail")
                            .filter(|detail| !detail.is_empty())
                            .map(|detail| sized(div(), 12., 1.3).text_color(tone).child(detail)),
                    )
                    .into_any_element()
            }
            Component::Row => self.row(element).into_any_element(),
            Component::Kv => self.kv(element, false, last).into_any_element(),
            Component::List => self.list(element, path),
            Component::Table => self.table(element, path, width, window, cx),
            Component::BarChart => self.chart(element, width, window),
            // A bar draws only inside its chart.
            Component::Bar => div().into_any_element(),
            Component::Actions => div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .children(self.kids(element, "buttons", path, width, window, cx))
                .into_any_element(),
            Component::Button => self.button(element, path, cx),
            Component::Link => self.link(element, path, cx),
            Component::Form => self.form(element, path, width, false, window, cx),
            Component::Input | Component::TextArea => self.text_field(element, path, window, cx),
            Component::Select => self.select(element, path, cx),
            Component::Toggle => self.toggle(element, path, cx),
        }
    }

    /// The elements of a list prop, drawn.
    fn kids(
        &self,
        element: &Element,
        prop: &str,
        path: &SharedString,
        width: f32,
        window: &mut Window,
        cx: &mut Context<OpenUiBlock>,
    ) -> Vec<AnyElement> {
        let kids = children(element, prop, path);
        let count = kids.len();

        kids.into_iter()
            .enumerate()
            .map(|(at, (child, path))| self.node(child, &path, width, at + 1 == count, window, cx))
            .collect()
    }

    /// `.oui-grid`: the columns asked for (1 to 4), or as many 130px ones as
    /// fit, stretched to fill, as `repeat(auto-fit, minmax(130px, 1fr))` lays them.
    fn grid(
        &self,
        element: &Element,
        path: &SharedString,
        width: f32,
        window: &mut Window,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let kids = children(element, "children", path);
        let asked = element
            .prop("columns")
            .and_then(Value::as_f64)
            .filter(|columns| (1. ..=4.).contains(columns))
            .map(|columns| columns.round() as usize);
        let fit = (((width + GRID_GAP) / (GRID_MIN + GRID_GAP)).floor() as usize).max(1);
        let columns = asked.unwrap_or_else(|| fit.min(kids.len().max(1)));
        let inner = (width - GRID_GAP * (columns as f32 - 1.)) / columns as f32;

        let drawn: Vec<AnyElement> = kids
            .into_iter()
            .map(|(child, path)| {
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(self.node(child, &path, inner, true, window, cx))
                    .into_any_element()
            })
            .collect();

        div()
            .grid()
            .grid_cols(columns as u16)
            .gap(px(GRID_GAP))
            .children(drawn)
            .into_any_element()
    }

    /// `.oui-tabs`: a pill of tab buttons over the open tab.
    fn tabs(
        &self,
        element: &Element,
        path: &SharedString,
        width: f32,
        window: &mut Window,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let t = self.t;
        let tabs = children(element, "tabs", path);
        let open = self.block.open_tab(path, tabs.len());
        let shade =
            BoxShadow::new(px(0.), px(1.), gpui_kit::black().opacity(0.18)).blur_radius(px(1.5));

        let buttons: Vec<AnyElement> = tabs
            .iter()
            .enumerate()
            .map(|(at, (tab, _))| {
                let label = text(tab, "label").unwrap_or_default();
                let picked = at == open;
                let key = path.clone();
                div()
                    .id(ElementId::Name(format!("{path}.tab{at}").into()))
                    .role(Role::Tab)
                    .aria_label(label.clone())
                    .flex()
                    .items_center()
                    .min_h(px(28.))
                    .px(px(13.))
                    .rounded_full()
                    .text_size(px(12.5))
                    .line_height(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if picked { t.fg } else { t.muted })
                    .when(picked, |d| d.bg(t.elev).shadow(vec![shade.clone()]))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.pick_tab(key.clone(), at, window, cx)
                    }))
                    .child(label)
                    .test_support()
                    .into_any_element()
            })
            .collect();
        let panel = tabs
            .get(open)
            .map(|(tab, path)| self.node(tab, path, width, true, window, cx));

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .self_start()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded_full()
                    .bg(self.soft())
                    .children(buttons),
            )
            .children(panel)
            .into_any_element()
    }

    /// `.oui-badge`: a pill in its tone at 16%.
    fn badge(&self, label: SharedString, tone: Option<Tone>) -> Div {
        let color = tone.map_or(self.t.muted, |tone| tone.color(self.t));

        div()
            .flex()
            .flex_none()
            .items_center()
            .whitespace_nowrap()
            .px(px(9.))
            .py(px(2.))
            .rounded_full()
            .bg(color.opacity(0.16))
            .text_size(px(11.5))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .child(label)
    }

    /// `.oui-row`: a title and subtitle, a badge at the end.
    fn row(&self, element: &Element) -> Div {
        let t = self.t;
        let badge = text(element, "badge")
            .filter(|badge| !badge.is_empty())
            .map(|badge| self.badge(badge, Tone::read(element, "tone")));
        let ellipsis = |d: Div| d.overflow_hidden().text_ellipsis().whitespace_nowrap();

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .px(px(14.))
            .py(px(10.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(ellipsis(
                        sized(div(), 13.5, 1.3)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.fg)
                            .children(text(element, "title")),
                    ))
                    .children(
                        text(element, "subtitle")
                            .filter(|sub| !sub.is_empty())
                            .map(|sub| {
                                ellipsis(sized(div(), 12., 1.35).text_color(t.muted).child(sub))
                            }),
                    ),
            )
            .children(badge)
    }

    /// `.oui-kv`: a label and its value on one line, a hairline under it
    /// unless it is the last.
    fn kv(&self, element: &Element, in_list: bool, last: bool) -> Div {
        let t = self.t;
        let tone = Tone::read(element, "tone").map_or(t.fg, |tone| tone.color(t));
        let d = div()
            .flex()
            .items_baseline()
            .justify_between()
            .gap(px(12.))
            .text_size(px(13.))
            .line_height(px(13. * 1.45));
        let d = match in_list {
            true => d.px(px(14.)).py(px(8.)),
            false => d.px(px(2.)).py(px(6.)),
        };

        d.when(!last, |d| d.border_b_1().border_color(self.line()))
            .child(div().text_color(t.muted).children(text(element, "label")))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tone)
                    .text_right()
                    .children(text(element, "value")),
            )
    }

    /// `.oui-list`: rows and detail lines in one box, hairlines between rows.
    fn list(&self, element: &Element, path: &SharedString) -> AnyElement {
        let kids = children(element, "rows", path);
        let count = kids.len();
        let mut previous = None;
        let mut drawn = Vec::new();

        for (at, (child, _)) in kids.into_iter().enumerate() {
            let last = at + 1 == count;
            let row = match child.component {
                Component::Row => self
                    .row(child)
                    .when(previous == Some(Component::Row), |d| {
                        d.border_t_1().border_color(self.line())
                    })
                    .into_any_element(),
                Component::Kv => self.kv(child, true, last).into_any_element(),
                _ => div().into_any_element(),
            };
            previous = Some(child.component);
            drawn.push(row);
        }

        self.boxed()
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(drawn)
            .into_any_element()
    }

    /// `.oui-table`: column titles over hairline rows, each column as wide
    /// as its widest cell, sharing what is left over in proportion.
    fn table(
        &self,
        element: &Element,
        path: &SharedString,
        width: f32,
        window: &mut Window,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let t = self.t;
        let columns: Vec<SharedString> = element
            .prop("columns")
            .and_then(Value::as_list)
            .unwrap_or_default()
            .iter()
            .map(|column| column.to_js_string().into())
            .collect();
        let rows: Vec<&[Value]> = element
            .prop("rows")
            .and_then(Value::as_list)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_list)
            .collect();
        let count = rows
            .iter()
            .map(|row| row.len())
            .chain([columns.len()])
            .max()
            .unwrap_or(0);

        if count == 0 {
            return self.boxed().into_any_element();
        }

        let heading = |column: &SharedString| match t.label_case {
            LabelCase::Upper => SharedString::from(column.to_uppercase()),
            LabelCase::AsWritten => column.clone(),
        };
        let mut widths = vec![0f32; count];
        for (at, column) in columns.iter().enumerate() {
            let size = f32::from(t.label_size);
            widths[at] = widths[at].max(measure(
                window,
                &heading(column),
                size,
                FontWeight::SEMIBOLD,
                &t.body,
            ));
        }
        for row in &rows {
            for (at, cell) in row.iter().enumerate() {
                let measured = match cell {
                    Value::Element(badge) => {
                        let label = text(badge, "text").unwrap_or_default();
                        measure(window, &label, 11.5, FontWeight::MEDIUM, &t.body) + 18.
                    }
                    cell => measure(
                        window,
                        &cell.to_js_string(),
                        12.5,
                        FontWeight::NORMAL,
                        &t.body,
                    ),
                };
                widths[at] = widths[at].max(measured);
            }
        }
        let widths: Vec<f32> = widths.into_iter().map(|w| w + 28.).collect();
        let total: f32 = widths.iter().sum();
        // A table fills its box; in a row it is as wide as its cells.
        let room = (width - 2.).max(0.);
        let widths: Vec<f32> = match room.is_finite() {
            true => widths.iter().map(|w| w / total * room).collect(),
            false => widths,
        };

        let cell = |at: usize| {
            div()
                .flex_none()
                .w(px(widths[at]))
                .px(px(14.))
                .py(px(9.))
                .min_w_0()
        };
        let head = (!columns.is_empty()).then(|| {
            div()
                .flex()
                .bg(self.soft())
                .border_b_1()
                .border_color(self.line())
                .children((0..count).map(|at| {
                    cell(at).child(
                        self.label(columns.get(at).cloned().unwrap_or_default())
                            .whitespace_nowrap()
                            .line_height(px(12.5 * 1.4)),
                    )
                }))
        });
        let last = rows.len().saturating_sub(1);
        let body = rows.iter().enumerate().map(|(index, row)| {
            div()
                .flex()
                .when(index != last, |d| d.border_b_1().border_color(self.line()))
                .children(row.iter().enumerate().map(|(at, value)| {
                    let content = match value {
                        Value::Element(badge) if badge.component == Component::Badge => self
                            .badge(
                                text(badge, "text").unwrap_or_default(),
                                Tone::read(badge, "tone"),
                            )
                            .into_any_element(),
                        Value::Element(other) => {
                            let path: SharedString = format!("{path}.rows.{index}.{at}").into();
                            self.node(other, &path, widths[at], true, window, cx)
                        }
                        value => div()
                            .child(SharedString::from(value.to_js_string()))
                            .into_any_element(),
                    };
                    cell(at).flex().items_center().child(content)
                }))
        });

        self.boxed()
            .overflow_hidden()
            .text_size(px(12.5))
            .line_height(px(12.5 * 1.4))
            .text_color(t.fg)
            .children(head)
            .children(body)
            .into_any_element()
    }

    /// `.oui-chart`: a titled box of bars, each a label, a track and its
    /// number; a bar given two numbers shows the older one behind.
    fn chart(&self, element: &Element, width: f32, window: &mut Window) -> AnyElement {
        let t = self.t;
        let bars: Vec<Bar> = element
            .prop("bars")
            .map(|bars| elements_in(bars, &SharedString::default()))
            .unwrap_or_default()
            .into_iter()
            .filter(|(bar, _)| bar.component == Component::Bar)
            .map(|(bar, _)| Bar::read(bar))
            .collect();
        let compares = bars.iter().any(|bar| bar.previous.is_some());
        let max = bars
            .iter()
            .flat_map(|bar| [bar.value.abs(), bar.previous.unwrap_or(0.).abs()])
            .fold(1f64, f64::max);
        let share = |value: f64| (value.abs() / max).clamp(0., 1.) as f32;

        let number_width = bars
            .iter()
            .map(|bar| measure(window, &bar.number(), 12.5, FontWeight::NORMAL, &t.body))
            .fold(0f32, f32::max)
            .ceil();
        // `minmax(72px, 120px)`: the label column grows to 120px when the
        // chart has the room, before the track takes the rest.
        let label_width = (width - 30. - 20. - number_width).clamp(72., 120.);

        let head = self
            .label(text(element, "title").unwrap_or_default())
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(8.))
            .when(compares, |d| {
                let legend: SharedString = match t.label_case {
                    LabelCase::Upper => "BEFORE AND AFTER".into(),
                    LabelCase::AsWritten => "before and after".into(),
                };
                d.child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.dim)
                        .child(legend),
                )
            });
        let rows = bars.iter().map(|bar| {
            let tone = bar.tone.map_or(t.accent, |tone| tone.color(t));
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(12.5))
                .line_height(px(12.5 * 1.4))
                .child(
                    div()
                        .flex_none()
                        .w(px(label_width))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_color(t.fg)
                        .child(bar.label.clone()),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        // A chart sized by its content in a row keeps a short track.
                        .min_w(px(if width.is_finite() { 0. } else { 40. }))
                        .h(px(12.))
                        .rounded_full()
                        .bg(self.soft())
                        .overflow_hidden()
                        .children(bar.previous.map(|previous| {
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(relative(share(previous)))
                                .rounded_full()
                                .bg(t.muted.opacity(0.34))
                        }))
                        .child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .bottom(px(2.))
                                .left_0()
                                .w(relative(share(bar.value)))
                                .rounded_full()
                                .bg(tone),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .min_w(px(number_width))
                        .flex()
                        .justify_end()
                        .whitespace_nowrap()
                        .text_color(t.muted)
                        .child(bar.number()),
                )
        });

        self.boxed()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .child(head)
            .child(div().flex().flex_col().gap(px(8.)).children(rows))
            .into_any_element()
    }

    /// `.dbtn.oui-btn`: a pill in the look its variant asks for, off while
    /// the reply streams.
    fn button(
        &self,
        element: &Element,
        path: &SharedString,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let label = text(element, "label").unwrap_or_default();
        let action = ButtonAction::from(element.prop("action"));
        let look = match element.prop("variant").and_then(Value::as_str) {
            Some("primary") => Look::Primary,
            Some("quiet") => Look::Quiet,
            Some("danger") => Look::Danger,
            _ => Look::Plain,
        };
        let id = ElementId::Name(format!("{path}.button").into());
        let pressed = label.clone();

        self.pill(id, label, look)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.press(&pressed, action.clone(), window, cx)
            }))
            .test_support()
            .into_any_element()
    }

    /// The pill every button in a block is (`.dbtn` with `.oui-btn`).
    fn pill(&self, id: ElementId, label: SharedString, look: Look) -> gpui_kit::Stateful<Div> {
        let t = self.t;
        let streaming = self.block.streaming;
        let (fg, border_hi, border) = (t.fg, t.border_hi, t.border);
        let (color, background, edge, weight) = match look {
            Look::Plain => (t.fg, Some(t.elev), t.border, FontWeight::MEDIUM),
            Look::Danger => (t.err, Some(t.elev), t.border, FontWeight::MEDIUM),
            Look::Primary => (
                t.on_accent,
                Some(t.accent),
                gpui_kit::transparent_black(),
                FontWeight::SEMIBOLD,
            ),
            Look::Quiet => (
                t.muted,
                None,
                gpui_kit::transparent_black(),
                FontWeight::MEDIUM,
            ),
        };

        let d = div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .min_h(px(32.))
            .px(px(15.))
            .rounded_full()
            .border_1()
            .border_color(edge)
            .when_some(background, |d, bg| d.bg(bg))
            .text_size(px(13.))
            .font_weight(weight)
            .text_color(color)
            .whitespace_nowrap()
            .child(label);

        match (streaming, look) {
            (true, _) => d.opacity(0.5).tooltip(tooltip(WAIT_HINT)),
            (false, Look::Plain | Look::Danger) => d.hover(move |s| s.border_color(border_hi)),
            (false, Look::Primary) => d,
            (false, Look::Quiet) => d.hover(move |s| s.text_color(fg).border_color(border)),
        }
    }

    /// `.oui-link`: underlined text in the link color that opens its page.
    fn link(
        &self,
        element: &Element,
        path: &SharedString,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let label = text(element, "label").unwrap_or_default();
        let url = text(element, "url").unwrap_or_default();
        let open = url.clone();

        div()
            .id(ElementId::Name(format!("{path}.link").into()))
            .role(Role::Link)
            .aria_label(label.clone())
            .text_size(px(13.))
            .text_color(self.t.link)
            .underline()
            .tooltip(tooltip(url))
            .on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| this.follow(&open, window, cx)),
            )
            .child(label)
            .test_support()
            .into_any_element()
    }

    /// `.oui-form`: its fields, then its send button.
    fn form(
        &self,
        element: &Element,
        path: &SharedString,
        width: f32,
        bare: bool,
        window: &mut Window,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let name = text(element, "name").unwrap_or_default();
        let submit = text(element, "submitLabel").unwrap_or_else(|| "Send".into());
        let inner = if bare { width } else { width - 30. };
        let fields = self.kids(element, "fields", path, inner, window, cx);
        let send = self
            .pill(
                ElementId::Name(format!("{path}.submit").into()),
                submit,
                Look::Primary,
            )
            .on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| this.submit(&name, window, cx)),
            )
            .test_support();

        let d = div().flex().flex_col().gap(px(12.));
        let d = match bare {
            true => d,
            false => d
                .p(px(14.))
                .border_1()
                .border_color(self.t.border)
                .rounded(self.t.radius)
                .bg(self.t.elev),
        };

        d.children(fields)
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(send),
            )
            .into_any_element()
    }

    /// The field drawn at `path`, as the block last saw it.
    fn seen(&self, path: &SharedString) -> Option<&SeenField> {
        self.block.seen.iter().find(|field| &field.path == path)
    }

    /// `.oui-field`: a label over its box.
    fn field(&self, element: &Element, body: impl IntoElement) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(self.label(text(element, "label").unwrap_or_default()))
            .child(body)
    }

    /// The box of a text field or a select (`.oui-input`).
    fn input_box(&self, focused: bool) -> Div {
        let t = self.t;
        div()
            .rounded(t.radius_sm)
            .border_1()
            .border_color(if focused { t.accent } else { t.border })
            .bg(t.surface)
            .text_color(t.fg)
            .text_size(px(13.5))
            .line_height(px(13.5 * 1.4))
            .when(focused, |d| {
                d.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), t.accent.opacity(0.22)).spread_radius(px(3.)),
                ])
            })
            .when(self.block.streaming, |d| d.opacity(0.55))
    }

    fn text_field(
        &self,
        element: &Element,
        path: &SharedString,
        window: &Window,
        cx: &Context<OpenUiBlock>,
    ) -> AnyElement {
        let editor = self
            .seen(path)
            .and_then(|field| self.block.editors.get(&field.key))
            .map(|editor| &editor.kind);

        let body = match editor {
            Some(EditorKind::Line(state)) => {
                let focused = state.focus_handle(cx).is_focused(window);
                self.input_box(focused)
                    .min_h(px(34.))
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .child(
                        Input::new(state)
                            .appearance(false)
                            .aria_label(text(element, "label").unwrap_or_default())
                            .h(px(32.))
                            .px_0()
                            .py_0()
                            .font_family(self.t.body.clone())
                            .text_size(px(13.5)),
                    )
                    .into_any_element()
            }
            Some(EditorKind::Lines(state)) => self
                .input_box(state.focus_handle(cx).is_focused(window))
                .px(px(1.))
                .child(
                    Textarea::new(state)
                        .appearance(false)
                        .font_family(self.t.body.clone())
                        .text_size(px(13.5))
                        .line_height(px(13.5 * 1.4)),
                )
                .into_any_element(),
            None => self.input_box(false).min_h(px(34.)).into_any_element(),
        };

        self.field(element, body).into_any_element()
    }

    /// `.oui-select`: the choice in a box with a chevron, its options in a
    /// menu under it.
    fn select(
        &self,
        element: &Element,
        path: &SharedString,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let t = self.t;
        let Some(field) = self.seen(path) else {
            return self
                .field(element, self.input_box(false).min_h(px(34.)))
                .into_any_element();
        };
        let key = field.key.clone();
        let options = match &field.kind {
            FieldKind::Choice { options } => options.clone(),
            _ => Vec::new(),
        };
        let FieldValue::Text(held) = self.block.value_of(field) else {
            return div().into_any_element();
        };
        let open = self.block.open_select.as_ref() == Some(&key);
        let streaming = self.block.streaming;

        let menu = open.then(|| {
            let lines = options
                .iter()
                .map(|option| MenuLine::toggle(option.clone(), option.as_ref() == held))
                .collect();
            let (chose, close) = (cx.entity(), cx.entity());
            let (key, picked) = (key.clone(), options.clone());
            div().absolute().top_full().left_0().child(
                deferred(
                    anchored().snap_to_window_with_margin(px(4.)).child(
                        div()
                            .mt(px(4.))
                            .on_mouse_down_out(move |_, _, cx| {
                                close.update(cx, |block, cx| block.set_open_select(None, cx))
                            })
                            .child(Menu::new("oui-select-menu", lines).on_choose(
                                move |at, window, cx| {
                                    let value =
                                        picked.get(at).map(ToString::to_string).unwrap_or_default();
                                    chose.update(cx, |block, cx| {
                                        block.set_open_select(None, cx);
                                        block.enter(&key, FieldValue::Text(value), window, cx);
                                    })
                                },
                            )),
                    ),
                )
                .with_priority(2),
            )
        });
        let toggle_key = key.clone();
        let chevron = div().text_color(t.muted).text_size(px(10.)).child("⌄");

        let body = self
            .input_box(open)
            .id(ElementId::Name(format!("{path}.select").into()))
            .role(Role::ComboBox)
            .aria_label(text(element, "label").unwrap_or_default())
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .min_h(px(34.))
            .px(px(11.))
            .child(div().child(SharedString::from(held.clone())))
            .child(chevron)
            .when(!streaming, |d| {
                d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let next = (this.open_select.as_ref() != Some(&toggle_key))
                        .then(|| toggle_key.clone());
                    this.set_open_select(next, cx)
                }))
            })
            .children(menu)
            .test_support();

        self.field(element, body).into_any_element()
    }

    /// `.oui-toggle-row`: a label and description beside a switch.
    fn toggle(
        &self,
        element: &Element,
        path: &SharedString,
        cx: &mut Context<OpenUiBlock>,
    ) -> AnyElement {
        let t = self.t;
        let label = text(element, "label").unwrap_or_default();
        let field = self.seen(path);
        let on = field.is_some_and(|field| self.block.value_of(field) == FieldValue::Flag(true));
        let key = field.map(|field| field.key.clone());
        let streaming = self.block.streaming;

        let entity = cx.entity();
        let switch =
            Switch::new(label.clone(), on).when_some(key.filter(|_| !streaming), |s, key| {
                s.on_toggle(move |on, window, cx| {
                    let on = *on;
                    entity.update(cx, |block, cx| {
                        block.enter(&key, FieldValue::Flag(on), window, cx)
                    })
                })
            });

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        sized(div(), 13.5, 1.3)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.fg)
                            .child(label),
                    )
                    .children(
                        text(element, "description")
                            .filter(|d| !d.is_empty())
                            .map(|d| sized(div(), 12., 1.35).text_color(t.muted).child(d)),
                    ),
            )
            .child(switch)
            .into_any_element()
    }
}

/// How a button looks, from its variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    Primary,
    Quiet,
    Danger,
}

/// A chart's bar: its third argument is its tone, or the newer of two numbers.
struct Bar {
    label: SharedString,
    previous: Option<f64>,
    value: f64,
    tone: Option<Tone>,
}

impl Bar {
    fn read(bar: &Element) -> Self {
        let label = text(bar, "label").unwrap_or_default();
        let first = bar.prop("value").map_or(0., Value::to_number);

        match bar.prop("after") {
            Some(Value::Num(after)) => Self {
                label,
                previous: Some(first),
                value: *after,
                tone: Tone::read(bar, "tone"),
            },
            _ => Self {
                label,
                previous: None,
                value: first,
                tone: Tone::read(bar, "after").or_else(|| Tone::read(bar, "tone")),
            },
        }
    }

    fn number(&self) -> SharedString {
        let n = thingy_openui::js_number_to_string;
        match self.previous {
            Some(previous) => format!("{} to {}", n(previous), n(self.value)).into(),
            None => n(self.value).into(),
        }
    }
}

/// How wide `text` sets in `family` at `size`.
fn measure(
    window: &Window,
    text: &str,
    size: f32,
    weight: FontWeight,
    family: &SharedString,
) -> f32 {
    if text.is_empty() {
        return 0.;
    }

    let mut face = font(family.clone());
    face.weight = weight;
    let run = TextRun {
        len: text.len(),
        font: face,
        color: gpui_kit::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };

    f32::from(
        window
            .text_system()
            .layout_line(text, px(size), &[run], None)
            .width,
    )
}
