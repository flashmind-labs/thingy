//! `--report` and `--connect`: one view alone in the window, for checking
//! it against the Tauri app before the window shell mounts it. Closing it
//! leaves a button that shows it again.

use crate::{
    connect::{ConnectEvent, ConnectScreen},
    report::{ReportClosed, ReportSheet},
    theme::Tokens,
    ui::{Button, Text, px},
};
use gpui_kit::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window, div,
    prelude::*,
};

/// Which view the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Report,
    Connect,
}

enum Open {
    Report(Entity<ReportSheet>),
    Connect(Entity<ConnectScreen>),
    Closed(&'static str),
}

pub struct Preview {
    shown: Shown,
    open: Open,
    /// Hears the open view ask to close.
    _closing: Option<Subscription>,
}

impl Preview {
    pub fn new(shown: Shown, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut preview = Self {
            shown,
            open: Open::Closed(""),
            _closing: None,
        };
        preview.show(window, cx);
        preview
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (open, closing) = match self.shown {
            Shown::Report => {
                let sheet = cx.new(|cx| ReportSheet::new(window, cx));
                let closed = cx.subscribe(&sheet, |preview, _, _: &ReportClosed, cx| {
                    preview.open = Open::Closed("Closed");
                    cx.notify();
                });
                (Open::Report(sheet), closed)
            }
            Shown::Connect => {
                let screen = cx.new(|cx| ConnectScreen::new(None, window, cx));
                let done = cx.subscribe(&screen, |preview, _, event: &ConnectEvent, cx| {
                    preview.open = Open::Closed(match event {
                        ConnectEvent::Connected { .. } => "Connected",
                        ConnectEvent::Back => "Back",
                    });
                    cx.notify();
                });
                (Open::Connect(screen), done)
            }
        };
        self.open = open;
        self._closing = Some(closing);
        cx.notify();
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let base = div()
            .relative()
            .size_full()
            .bg(t.ink)
            .text_color(t.fg)
            .font_family(t.body.clone())
            .text_size(Text::Body.size());

        match &self.open {
            Open::Report(sheet) => base.child(sheet.clone()),
            Open::Connect(screen) => base.child(screen.clone()),
            Open::Closed(why) => {
                base.child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .items_center()
                        .justify_center()
                        .child(*why)
                        .child(Button::new("again", "Show again").on_click(
                            cx.listener(|preview, _, window, cx| preview.show(window, cx)),
                        )),
                )
            }
        }
    }
}
