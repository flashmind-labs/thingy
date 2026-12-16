//! The Report a problem sheet (`report/report.ts`, `report-view.tsx`):
//! what happened and how far back, the machines and files collected, then
//! the reference once sent and, with `gh` signed in, the GitHub issue.

use super::{
    calls,
    state::{
        PERIODS, ReportEvent, ReportState, Step, answer_bad, answer_label, redactions, size_label,
    },
};
use crate::{
    link::Link,
    theme::Tokens,
    ui::{Button, Sheet, Text, px, spinner},
};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, HighlightStyle, IntoElement, KeyDownEvent, ParentElement, Render, Role,
    SharedString, Styled, StyledText, Subscription, Task, Toggled, Window,
    component::input::{InputEvent, Textarea, TextareaState},
    div,
    prelude::*,
};
use std::time::Duration;
use thingy_report::Period;

/// How long Copy says "Copied" (`CopyButton` in `ui/kit.tsx`).
const COPIED_FOR: Duration = Duration::from_millis(1200);

/// The sheet asks to close: the one showing it drops it.
pub struct ReportClosed;

pub struct ReportSheet {
    state: ReportState,
    focus: FocusHandle,
    text: Entity<TextareaState>,
    /// The file whose text shows under the list.
    opened: Option<String>,
    /// The issue's title and body, None until it is written.
    issue_text: Option<String>,
    /// Yes was pressed and the issue is opening.
    issue_asked: bool,
    /// While Copy says "Copied".
    copied: Option<Task<()>>,
    _typing: Subscription,
}

impl EventEmitter<ReportClosed> for ReportSheet {}

impl ReportSheet {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("What happened?")
        });
        let typing = cx.subscribe(&text, |sheet, text, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                let typed = text.read(cx).value().to_string();
                sheet.update(ReportEvent::Text(typed), cx);
            }
        });
        text.update(cx, |text, cx| text.focus(window, cx));

        Self {
            state: ReportState::default(),
            focus: cx.focus_handle(),
            text,
            opened: None,
            issue_text: None,
            issue_asked: false,
            copied: None,
            _typing: typing,
        }
    }

    fn update(&mut self, event: ReportEvent, cx: &mut Context<Self>) {
        self.state = std::mem::take(&mut self.state).next(event);
        let still = self.state.step == Step::Collecting;
        self.text
            .update(cx, |text, cx| text.set_disabled(still, cx));
        cx.notify();
    }

    /// Asks the owner to close the sheet.
    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(ReportClosed);
    }

    /// Esc, the scrim and Cancel: nothing while collecting or sending.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.state.busy() {
            self.close(cx);
        }
    }

    fn collect(&mut self, cx: &mut Context<Self>) {
        self.update(ReportEvent::Collect, cx);

        if self.state.step != Step::Collecting {
            return;
        }

        let work = calls::collect(Link::global(cx), self.state.period);
        self.answer(work, |draft| ReportEvent::Collected(Box::new(draft)), cx);
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let draft = self.state.draft.clone();
        self.update(ReportEvent::Send, cx);
        let Some(draft) = draft.filter(|_| self.state.step == Step::Sending) else {
            return;
        };

        let work = calls::send(Link::global(cx), draft, self.state.text.clone());
        cx.spawn(async move |this, cx| {
            let sent = work.await;
            this.update(cx, |sheet, cx| match sent {
                Ok(sent) => {
                    sheet.issue_text = None;
                    sheet.update(
                        ReportEvent::Sent {
                            reference: sent.reference,
                            gh: sent.gh,
                        },
                        cx,
                    );

                    if sheet.state.gh {
                        sheet.write_issue(cx);
                    }
                }
                Err(e) => sheet.update(ReportEvent::Failed(e), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Runs `work` and feeds its answer in, unless the sheet closed since.
    fn answer<T: 'static>(
        &mut self,
        work: impl Future<Output = Result<T, String>> + 'static,
        event: fn(T) -> ReportEvent,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let event = work.await.map_or_else(ReportEvent::Failed, event);
            this.update(cx, |sheet, cx| sheet.update(event, cx)).ok();
        })
        .detach();
    }

    /// The manifest with what was typed and the reference, as the issue
    /// says them.
    fn issue_args(&self) -> Option<(thingy_report::Manifest, String)> {
        let mut manifest = self.state.draft.as_ref()?.manifest.clone();
        manifest.text = self.state.text.clone();
        Some((manifest, self.state.reference.clone()?))
    }

    fn write_issue(&mut self, cx: &mut Context<Self>) {
        let Some((manifest, reference)) = self.issue_args() else {
            return;
        };

        match calls::issue_text(&manifest, &reference) {
            Ok(text) => self.issue_text = Some(text),
            Err(e) => self.update(ReportEvent::Failed(e), cx),
        }

        cx.notify();
    }

    fn open_issue(&mut self, cx: &mut Context<Self>) {
        let Some((manifest, reference)) = self.issue_args() else {
            return;
        };

        self.issue_asked = true;
        cx.notify();
        let work = calls::open_issue(Link::global(cx), manifest, reference);
        cx.spawn(async move |this, cx| {
            let event = work
                .await
                .map_or_else(ReportEvent::Failed, ReportEvent::Issued);
            this.update(cx, |sheet, cx| {
                sheet.issue_asked = false;
                sheet.update(event, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Back from a failure; on the sent step it writes the issue again when
    /// that was what failed.
    fn back(&mut self, cx: &mut Context<Self>) {
        self.update(ReportEvent::Back, cx);

        if self.state.step == Step::Sent && self.state.gh && self.issue_text.is_none() {
            self.write_issue(cx);
        }
    }

    /// Try again on a failure: the step that failed, once more.
    fn retry(&mut self, cx: &mut Context<Self>) {
        match () {
            _ if self.state.reference.is_some() && self.issue_text.is_none() => self.back(cx),
            _ if self.state.reference.is_some() => self.open_issue(cx),
            _ if self.state.draft.is_some() => self.send(cx),
            _ => self.collect(cx),
        }
    }

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            this.update(cx, |sheet, cx| {
                sheet.copied = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn open_url(&self) {
        if let Some(url) = &self.state.issue_url {
            calls::open_url(url);
        }
    }

    /// Enter outside the text: the step's primary button, which the web
    /// sheet focuses.
    fn press_primary(&mut self, cx: &mut Context<Self>) {
        match self.state.step {
            Step::Files if self.state.can_send() => self.send(cx),
            Step::Sent if !self.state.gh => self.close(cx),
            Step::Sent if self.issue_text.is_some() && !self.issue_asked => self.open_issue(cx),
            Step::Issue => self.close(cx),
            Step::Failed => self.retry(cx),
            _ => {}
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                self.cancel(cx);
            }
            "enter" if !self.text.focus_handle(cx).is_focused(window) => {
                self.press_primary(cx);
            }
            _ => {}
        }
    }
}

impl Focusable for ReportSheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ReportSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The text is gone after the form: keys come to the sheet then.
        if !matches!(self.state.step, Step::Form | Step::Collecting)
            && !self.focus.contains_focused(window, cx)
        {
            self.focus.focus(window, cx);
        }

        // `.ip-sheet`: no taller than the window less 48px, scrolling.
        let tall = window.viewport_size().height - px(48. + 36. + 2. + 34.);
        let body = div()
            .id("report-body")
            .max_h(tall)
            .overflow_y_scroll()
            .children(self.body(window, cx));

        let this = cx.entity().downgrade();
        div()
            .id("report")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .absolute()
            .inset_0()
            .child(
                Sheet::new("report-sheet", self.state.title())
                    .child(body)
                    .on_close(move |_, cx| {
                        this.update(cx, |sheet, cx| sheet.cancel(cx)).ok();
                    }),
            )
    }
}

/// The pieces of each step, as `Body` in `report-view.tsx`.
impl ReportSheet {
    fn body(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.state.step {
            Step::Form | Step::Collecting => self.form(window, cx),
            Step::Files | Step::Sending => self.files(cx),
            Step::Sent => self.sent(cx),
            Step::Issue => self.issued(cx),
            Step::Failed => self.failed(cx),
        }
    }

    fn form(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = Tokens::global(cx).clone();
        let collecting = self.state.step == Step::Collecting;
        let focused = self.text.focus_handle(cx).is_focused(window);

        // `.rp-ta`: 84px tall, `9px 12px` (the editor pads 8px 10px itself),
        // 13/18 on `--deep`.
        let text = div()
            .min_h(px(84.))
            .mb(px(14.))
            .px(px(2.))
            .py(px(1.))
            .rounded(t.radius_sm)
            .border_1()
            .border_color(if focused { t.accent } else { t.border })
            .bg(t.deep)
            .text_color(t.fg)
            .child(
                Textarea::new(&self.text)
                    .appearance(false)
                    .aria_label("What happened?")
                    .disabled(collecting)
                    .font_family(t.body.clone())
                    .text_size(Text::Small.size())
                    .line_height(px(18.)),
            );

        let chips = div()
            .id("periods")
            .role(Role::RadioGroup)
            .aria_label("Period")
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .mb(px(16.))
            .children(
                PERIODS
                    .iter()
                    .map(|&(period, label)| self.chip(period, label, collecting, &t, cx)),
            );

        let mut parts = vec![
            label("What happened?", &t),
            text.into_any_element(),
            chips.into_any_element(),
        ];

        if collecting {
            parts.push(wait("Collecting from your machines", cx));
        }

        parts.push(foot([
            Button::new("cancel", "Cancel")
                .quiet()
                .disabled(collecting)
                .on_click(cx.listener(|sheet, _, _, cx| sheet.cancel(cx)))
                .into_any_element(),
            Button::new("collect", "Collect")
                .primary()
                .disabled(collecting)
                .on_click(cx.listener(|sheet, _, _, cx| sheet.collect(cx)))
                .into_any_element(),
        ]));
        parts
    }

    /// A period chip, `.dchip`: a pill, the accent at 28% when chosen.
    fn chip(
        &self,
        period: Period,
        label: &'static str,
        disabled: bool,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.state.period == period;

        div()
            .id(label)
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex()
            .items_center()
            .min_h(px(26.))
            .px(px(10.))
            .rounded_full()
            .border_1()
            .border_color(if on { t.accent } else { t.border })
            .bg(if on {
                t.accent.opacity(0.28)
            } else {
                t.surface
            })
            .text_color(t.fg)
            .text_size(Text::Control.size())
            .when(disabled, |d| d.opacity(0.5))
            .when(!disabled, |d| {
                d.on_click(cx.listener(move |sheet, _, _, cx| {
                    sheet.update(ReportEvent::Period(period), cx);
                }))
            })
            .child(label)
            .into_any_element()
    }

    fn files(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = Tokens::global(cx).clone();
        let Some(draft) = self.state.draft.clone() else {
            return Vec::new();
        };
        let sending = self.state.step == Step::Sending;
        let total: u64 = draft.manifest.files.iter().map(|f| f.bytes).sum();

        let machines = draft.manifest.machines.iter().enumerate().map(|(at, m)| {
            row(&t, at > 0)
                .child(div().min_w_0().child(m.name.clone()))
                .child(meta(answer_label(&m.answer), answer_bad(&m.answer), &t))
                .into_any_element()
        });
        let files = draft.files.iter().enumerate().map(|(at, f)| {
            let bytes = draft
                .manifest
                .files
                .iter()
                .find(|entry| entry.path == f.path)
                .map_or(f.text.len() as u64, |entry| entry.bytes);
            let current = self.opened.as_deref() == Some(f.path.as_str());
            let path = f.path.clone();
            let shade = t.fg.opacity(0.05);

            row(&t, at > 0)
                .id(SharedString::from(format!("file-{}", f.path)))
                .role(Role::Button)
                .aria_label(f.path.clone())
                .aria_expanded(current)
                .cursor_pointer()
                .when(current, |d| d.bg(shade))
                .hover(move |s| s.bg(shade))
                .on_click(cx.listener(move |sheet, _, _, cx| {
                    sheet.opened = match sheet.opened.as_deref() == Some(path.as_str()) {
                        true => None,
                        false => Some(path.clone()),
                    };
                    cx.notify();
                }))
                .child(code(f.path.clone(), &t))
                .child(meta(size_label(bytes), false, &t))
                .into_any_element()
        });

        let mut parts = vec![
            label("Machines", &t),
            boxed(&t).children(machines).into_any_element(),
            label("Files", &t),
            boxed(&t).children(files).into_any_element(),
        ];

        if let Some(shown) = draft
            .files
            .iter()
            .find(|f| self.opened.as_deref() == Some(f.path.as_str()))
        {
            parts.push(pane_head(&shown.path, &t));
            parts.push(pane(&shown.text, &t));
        }

        parts.push(
            div()
                .flex()
                .justify_between()
                .mb(px(12.))
                .text_size(Text::Control.size())
                .line_height(px(15.))
                .text_color(t.muted)
                .child("Total")
                .child(size_label(total))
                .into_any_element(),
        );

        if draft.files.is_empty() {
            parts.push(
                div()
                    .mb(px(12.))
                    .text_size(Text::Small.size())
                    .child("No machine sent anything to report.")
                    .into_any_element(),
            );
        }

        if sending {
            parts.push(wait("Sending", cx));
        }

        parts.push(foot([
            Button::new("cancel", "Cancel")
                .quiet()
                .disabled(sending)
                .on_click(cx.listener(|sheet, _, _, cx| sheet.cancel(cx)))
                .into_any_element(),
            Button::new("send", "Send")
                .primary()
                .disabled(!self.state.can_send())
                .on_click(cx.listener(|sheet, _, _, cx| sheet.send(cx)))
                .into_any_element(),
        ]));
        parts
    }

    fn sent(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = Tokens::global(cx).clone();
        let mut parts = vec![self.reference(&t, cx)];

        if !self.state.gh {
            parts.push(foot([Button::new("done", "Done")
                .primary()
                .on_click(cx.listener(|sheet, _, _, cx| sheet.close(cx)))
                .into_any_element()]));
            return parts;
        }

        parts.push(label("Report it on GitHub too?", &t));
        parts.push(match &self.issue_text {
            None => wait("Writing the issue", cx),
            Some(text) => div()
                .id("issue-text")
                .aria_label("Issue text")
                .mb(px(14.))
                .max_h(px(260.))
                .overflow_y_scroll()
                .px(px(12.))
                .py(px(10.))
                .rounded(t.radius_sm)
                .border_1()
                .border_color(t.border)
                .bg(t.deep)
                .font_family(t.mono.clone())
                .text_size(Text::Note.size())
                .line_height(px(18.))
                .text_color(t.fg)
                .child(text.clone())
                .into_any_element(),
        });
        parts.push(foot([
            Button::new("no", "No")
                .quiet()
                .on_click(cx.listener(|sheet, _, _, cx| sheet.close(cx)))
                .into_any_element(),
            Button::new("yes", "Yes")
                .primary()
                .disabled(self.issue_text.is_none() || self.issue_asked)
                .on_click(cx.listener(|sheet, _, _, cx| sheet.open_issue(cx)))
                .into_any_element(),
        ]));
        parts
    }

    fn issued(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = Tokens::global(cx).clone();
        let url = self.state.issue_url.clone().unwrap_or_default();

        vec![
            self.reference(&t, cx),
            // `.rp-row.rp-link`.
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .pb(px(14.))
                .text_size(Text::Small.size())
                .child(meta("Issue".into(), false, &t))
                .child(code(url, &t))
                .into_any_element(),
            foot([
                Button::new("open", "Open")
                    .on_click(cx.listener(|sheet, _, _, _| sheet.open_url()))
                    .into_any_element(),
                Button::new("done", "Done")
                    .primary()
                    .on_click(cx.listener(|sheet, _, _, cx| sheet.close(cx)))
                    .into_any_element(),
            ]),
        ]
    }

    fn failed(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = Tokens::global(cx).clone();
        let mut parts = vec![
            div()
                .id("report-error")
                .role(Role::Alert)
                .mb(px(14.))
                .text_size(Text::Small.size())
                .line_height(px(19.))
                .text_color(t.err)
                .child(self.state.error.clone().unwrap_or_default())
                .into_any_element(),
        ];

        if let Some(hint) = self.state.issue_hint() {
            parts.push(
                div()
                    .mt(px(-8.))
                    .mb(px(14.))
                    .text_size(Text::Note.size())
                    .line_height(px(17.))
                    .text_color(t.muted)
                    .child(hint)
                    .into_any_element(),
            );
        }

        parts.push(foot([
            Button::new("back", "Back")
                .quiet()
                .on_click(cx.listener(|sheet, _, _, cx| sheet.back(cx)))
                .into_any_element(),
            Button::new("retry", "Try again")
                .primary()
                .on_click(cx.listener(|sheet, _, _, cx| sheet.retry(cx)))
                .into_any_element(),
        ]));
        parts
    }

    /// `.rp-ref`: the reference in mono, with Copy.
    fn reference(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let reference = self.state.reference.clone().unwrap_or_default();
        let copying = reference.clone();

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .px(px(12.))
            .py(px(9.))
            .mb(px(14.))
            .rounded(t.radius_sm)
            .border_1()
            .border_color(t.border)
            .bg(t.deep)
            .font_family(t.mono.clone())
            .text_size(Text::Title.size())
            .child(reference)
            .child(
                Button::new(
                    "copy",
                    if self.copied.is_some() {
                        "Copied"
                    } else {
                        "Copy"
                    },
                )
                .small()
                .on_click(cx.listener(move |sheet, _, _, cx| {
                    sheet.copy(copying.clone(), cx);
                })),
            )
            .into_any_element()
    }
}

/// `.am-label`: 13px in `--muted` over what it names.
fn label(text: &'static str, t: &Tokens) -> AnyElement {
    div()
        .mb(px(8.))
        .text_size(Text::Small.size())
        .line_height(px(16.))
        .text_color(t.muted)
        .child(text)
        .into_any_element()
}

/// `.am-wait.rp-wait`: a spinner and what it waits for.
fn wait(text: &'static str, cx: &App) -> AnyElement {
    let t = Tokens::global(cx);

    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .mb(px(12.))
        .text_size(Text::Control.size())
        .text_color(t.muted)
        .child(spinner(16., cx))
        .child(text)
        .into_any_element()
}

/// `.rp-foot`: the buttons, right-aligned.
fn foot(buttons: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .children(buttons)
        .into_any_element()
}

/// `.rp-box`: rows in a hairline box on `--deep`.
fn boxed(t: &Tokens) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .mb(px(14.))
        .rounded(t.radius_sm)
        .border_1()
        .border_color(t.border)
        .bg(t.deep)
        .overflow_hidden()
}

/// `.rp-row`: what it is, then a note on the right; a hairline over every
/// row after the first.
fn row(t: &Tokens, ruled: bool) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .px(px(12.))
        .py(px(8.))
        .text_size(Text::Small.size())
        .line_height(px(16.))
        .text_color(t.fg)
        .when(ruled, |d| d.border_t_1().border_color(t.border))
}

/// `.rp-row .m`: 12px in `--muted`, or `--err` when `bad`.
fn meta(text: String, bad: bool, t: &Tokens) -> impl IntoElement {
    div()
        .flex_none()
        .whitespace_nowrap()
        .text_size(Text::Note.size())
        .text_color(if bad { t.err } else { t.muted })
        .child(text)
}

/// `.rp-row code`: a path or link in mono at 12.5px.
fn code(text: String, t: &Tokens) -> impl IntoElement {
    div()
        .min_w_0()
        .font_family(t.mono.clone())
        .text_size(Text::Control.size())
        .child(text)
}

/// `.rp-pane-head`: the open file's path and that it is read only.
fn pane_head(path: &str, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .mb(px(8.))
        .text_size(Text::Small.size())
        .child(
            div()
                .font_family(t.mono.clone())
                .font_weight(FontWeight::BOLD)
                .child(path.to_owned()),
        )
        .child(
            div()
                .text_size(Text::Note.size())
                .text_color(t.muted)
                .child("Read only, secrets removed"),
        )
        .into_any_element()
}

/// `.rp-pane`: the open file's text, each `[redacted]` standing out.
fn pane(text: &str, t: &Tokens) -> AnyElement {
    let mark = HighlightStyle {
        color: Some(t.fg),
        background_color: Some(t.fg.opacity(0.12)),
        ..Default::default()
    };
    let marks = redactions(text).into_iter().map(|at| (at, mark));

    div()
        .id("report-pane")
        .mb(px(14.))
        .max_h(px(190.))
        .overflow_y_scroll()
        .px(px(12.))
        .py(px(10.))
        .rounded(t.radius_sm)
        .border_1()
        .border_color(t.border)
        .bg(t.deep)
        .font_family(t.mono.clone())
        .text_size(px(11.5))
        .line_height(px(17.))
        .text_color(t.muted)
        .child(StyledText::new(text.to_owned()).with_highlights(marks))
        .into_any_element()
}
