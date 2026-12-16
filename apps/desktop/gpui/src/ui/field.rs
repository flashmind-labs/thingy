//! Text fields as `.dfield` draws them: a label over a 34px box on
//! `--surface` with a hairline that turns to the accent while it has focus,
//! and a note under it. The editing itself is gpui-component's.

use super::scale::px;
use super::scale::{Text, halo};
use crate::theme::Tokens;
use gpui_kit::{
    App, Entity, Focusable, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    component::input::{Input, InputState, Textarea, TextareaState},
    div,
    prelude::*,
};

/// What a field edits: one line (`input`) or several (`textarea`).
#[derive(Clone)]
pub enum Editing {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
}

impl From<Entity<InputState>> for Editing {
    fn from(state: Entity<InputState>) -> Self {
        Self::Line(state)
    }
}

impl From<Entity<TextareaState>> for Editing {
    fn from(state: Entity<TextareaState>) -> Self {
        Self::Lines(state)
    }
}

/// What the line under a field says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldNote {
    None,
    /// `.note`: a hint in `--muted`.
    Hint(SharedString),
    /// `.dfield.err`: what is wrong, in `--err`, and the box in it too.
    Error(SharedString),
}

#[derive(IntoElement)]
pub struct TextField {
    label: Option<SharedString>,
    editing: Editing,
    note: FieldNote,
    /// `.mono`: codes, in the mono face at 15px.
    mono: bool,
    /// `--halo` around the box while it has focus, as the prompt shows it.
    halo: bool,
}

impl TextField {
    pub fn new(editing: impl Into<Editing>) -> Self {
        Self {
            label: None,
            editing: editing.into(),
            note: FieldNote::None,
            mono: false,
            halo: false,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn note(mut self, note: FieldNote) -> Self {
        self.note = note;
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn halo(mut self) -> Self {
        self.halo = true;
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let focused = match &self.editing {
            Editing::Line(state) => state.focus_handle(cx).is_focused(window),
            Editing::Lines(state) => state.focus_handle(cx).is_focused(window),
        };
        let failed = matches!(self.note, FieldNote::Error(_));
        let edge = match () {
            _ if focused => t.accent,
            _ if failed => t.err,
            _ => t.border,
        };
        let (font, size) = match self.mono {
            true => (t.mono.clone(), px(15.)),
            false => (t.body.clone(), Text::Body.size()),
        };

        let body = match &self.editing {
            // 34px with the hairline, `0 10px`.
            Editing::Line(state) => div()
                .px(px(10.))
                .child(
                    Input::new(state)
                        .appearance(false)
                        .h(px(32.))
                        .px_0()
                        .py_0()
                        .font_family(font)
                        .text_size(size),
                )
                .into_any_element(),
            // `6px 10px`: the editor pads itself 8px 10px, so it gives back 2.
            Editing::Lines(state) => div()
                .child(
                    Textarea::new(state)
                        .appearance(false)
                        .my(px(-2.))
                        .font_family(font)
                        .text_size(size)
                        .line_height(px(20.)),
                )
                .into_any_element(),
        };
        let note = match self.note {
            FieldNote::None => None,
            FieldNote::Hint(text) => Some((text, t.muted)),
            FieldNote::Error(text) => Some((text, t.err)),
        };

        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(Text::Note.size())
            .line_height(Text::Note.line())
            .text_color(t.muted)
            .when_some(self.label, |d, label| {
                d.child(div().when(failed, |d| d.text_color(t.err)).child(label))
            })
            .child(
                div()
                    .rounded(t.radius_sm)
                    .border_1()
                    .border_color(edge)
                    .bg(t.surface)
                    .text_color(t.fg)
                    .when(self.halo && focused, |d| d.shadow(vec![halo(&t)]))
                    .child(body),
            )
            .when_some(note, |d, (text, color)| {
                d.child(div().text_color(color).child(text))
            })
    }
}
