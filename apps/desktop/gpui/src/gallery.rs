//! `--gallery`: every base piece in one window, in the skin in use, with
//! buttons that switch between Classic and Paper live. It is for checking
//! the pieces against the Tauri app's CSS.

use crate::ui::px;
use crate::{
    theme::{SkinId, Tokens},
    ui::{
        Button, FieldNote, Icon, Menu, MenuLine, Mood, Over, Robot, RowLook, SPACE, Sheet, SideRow,
        Switch, Text, TextField, card_shadow, context_menu, face, halo, kbd, keycap, menu_shadow,
        note, pop_shadow, section_label, sheet_text, skeleton, spinner, tip, tooltip,
    },
};
use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, FontWeight, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, SharedString, Styled,
    Window,
    component::input::{InputState, TextareaState},
    div,
    prelude::*,
};
use strum::IntoEnumIterator;

/// Which sheet is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    Nothing,
    Confirm,
    Rename,
    Over,
}

pub struct Gallery {
    focus: FocusHandle,
    name: Entity<InputState>,
    code: Entity<InputState>,
    address: Entity<InputState>,
    prompt: Entity<InputState>,
    rename: Entity<InputState>,
    notes: Entity<TextareaState>,
    switches: [bool; 2],
    robots: Vec<Entity<Robot>>,
    menu_at: Option<Point<Pixels>>,
    open: Open,
}

impl Gallery {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let line = |placeholder: &str, value: &str, window: &mut Window, cx: &mut App| {
            let (placeholder, value) = (placeholder.to_owned(), value.to_owned());
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };

        let mut robots: Vec<_> = Mood::iter()
            .map(|mood| cx.new(|cx| Robot::new(mood, 56., cx)))
            .collect();
        robots.push(cx.new(|cx| Robot::new(Mood::Idle, 30., cx)));

        Self {
            focus,
            name: line("A name", "Morning brief", window, cx),
            code: line("", "4F7Q-2KDX", window, cx),
            address: line("https://", "not an address", window, cx),
            prompt: line("Ask Thingy", "", window, cx),
            rename: line("", "Weekly plan", window, cx),
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .placeholder("What it should do")
                    .default_value("Read my mail at eight\nand tell me what needs an answer.")
            }),
            switches: [true, false],
            robots,
            menu_at: None,
            open: Open::Nothing,
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = Open::Nothing;
        self.menu_at = None;
        cx.notify();
    }

    fn opener(&self, label: &'static str, open: Open, cx: &mut Context<Self>) -> Button {
        Button::new(label, label).on_click(cx.listener(move |gallery, _, _, cx| {
            gallery.open = open;
            cx.notify();
        }))
    }

    fn skins(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Tokens::global(cx).skin;
        let pick = |id: SkinId, label: &'static str| {
            let button = Button::new(label, label).on_click(move |_, _, cx| Tokens::switch(id, cx));
            if now == id { button.primary() } else { button }
        };

        div()
            .flex()
            .gap(px(8.))
            .child(pick(SkinId::Classic, "Classic"))
            .child(pick(SkinId::Paper, "Paper"))
    }

    fn type_scale(&self, cx: &App) -> impl IntoElement {
        let t = Tokens::global(cx);

        card(cx)
            .child(section_label("Type", cx))
            .children(Text::iter().map(|text| {
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(34.))
                            .text_size(Text::Note.size())
                            .text_color(t.dim)
                            .child(format!("{}", f32::from(text.size()))),
                    )
                    .child(
                        div()
                            .text_size(text.size())
                            .line_height(text.line())
                            .child(format!("{text:?} text")),
                    )
            }))
    }

    fn surfaces(&self, cx: &App) -> impl IntoElement {
        let t = Tokens::global(cx);
        let sample = |label: &'static str| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(44.))
                .flex_1()
                .rounded(t.radius_sm)
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .text_size(Text::Note.size())
                .text_color(t.muted)
                .child(label)
        };

        card(cx)
            .child(section_label("Spacing and shadows", cx))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .children(SPACE.map(|step| {
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(4.))
                            .child(div().w(px(step)).h(px(step)).bg(t.accent))
                            .child(
                                div()
                                    .text_size(Text::Tag.size())
                                    .text_color(t.dim)
                                    .child(format!("{step}")),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(14.))
                    .child(sample("card").shadow(card_shadow(t)))
                    .child(sample("pop").shadow(pop_shadow()))
                    .child(sample("menu").shadow(menu_shadow()))
                    .child(sample("halo").border_color(t.accent).shadow(vec![halo(t)])),
            )
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let row = || div().flex().flex_wrap().items_center().gap(px(6.));

        card(cx)
            .child(section_label("Buttons", cx))
            .child(
                row()
                    .child(Button::new("plain", "Plain"))
                    .child(Button::new("primary", "Save").primary().keys("⏎"))
                    .child(Button::new("quiet", "Cancel").quiet())
                    .child(Button::new("danger", "Delete").danger())
                    .child(Button::new("quiet-danger", "Remove").quiet().danger())
                    .child(Button::new("off", "Disabled").disabled(true)),
            )
            .child(
                row()
                    .child(Button::new("icon", "New chat").icon(Icon::Plus))
                    .child(Button::new("keys", "Search").keys("⌘K"))
                    .child(Button::new("small", "Small").small())
                    .child(Button::new("small-pri", "Small").small().primary())
                    .child(Button::new("small-quiet", "Edit").small().quiet()),
            )
    }

    fn fields(&self, cx: &mut Context<Self>) -> impl IntoElement {
        card(cx)
            .child(section_label("Fields", cx))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div().flex_1().child(
                            TextField::new(self.name.clone())
                                .label("Name")
                                .note(FieldNote::Hint("Shown in the sidebar".into())),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(TextField::new(self.code.clone()).label("Code").mono()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div().flex_1().child(
                            TextField::new(self.address.clone())
                                .label("Address")
                                .note(FieldNote::Error("That is not a web address".into())),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            TextField::new(self.prompt.clone())
                                .label("With halo")
                                .halo(),
                        ),
                    ),
            )
            .child(TextField::new(self.notes.clone()).label("Instructions"))
    }

    fn toggles(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let switch = |at: usize, label: &'static str, cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(Text::Small.size())
                .child(Switch::new(label, self.switches[at]).on_toggle(cx.listener(
                    move |gallery, on: &bool, _, cx| {
                        gallery.switches[at] = *on;
                        cx.notify();
                    },
                )))
                .child(label)
        };

        card(cx)
            .child(section_label("Switches and spinners", cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .child(switch(0, "Read aloud", cx))
                    .child(switch(1, "Start at login", cx))
                    .child(spinner(12., cx))
                    .child(spinner(10., cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .text_size(Text::Small.size())
                            .text_color(t.fg)
                            .child(spinner(12., cx))
                            .child("Reading mail"),
                    ),
            )
    }

    fn menus(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();

        card(cx).child(section_label("Menu and tooltip", cx)).child(
            div()
                .flex()
                .gap(px(16.))
                .items_start()
                .child(Menu::new("menu", sample_menu()).title("Weekly plan"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(tip("Pin to the sidebar", cx))
                        .child(
                            div()
                                .id("menu-target")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(180.))
                                .h(px(64.))
                                .rounded(t.radius_sm)
                                .border_1()
                                .border_color(t.border)
                                .text_size(Text::Note.size())
                                .text_color(t.muted)
                                .child("Right-click here")
                                .tooltip(tooltip("Opens the menu"))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(|gallery, event: &MouseDownEvent, _, cx| {
                                        gallery.menu_at = Some(event.position);
                                        cx.notify();
                                    }),
                                ),
                        ),
                ),
        )
    }

    fn sheets(&self, cx: &mut Context<Self>) -> impl IntoElement {
        card(cx).child(section_label("Sheets", cx)).child(
            div()
                .flex()
                .gap(px(6.))
                .child(self.opener("Open confirm", Open::Confirm, cx))
                .child(self.opener("Open rename", Open::Rename, cx))
                .child(self.opener("Open panel", Open::Over, cx)),
        )
    }

    fn robots(&self, cx: &App) -> impl IntoElement {
        let t = Tokens::global(cx);

        card(cx).child(section_label("Robot", cx)).child(
            div()
                .flex()
                .items_end()
                .gap(px(20.))
                .children(self.robots.iter().enumerate().map(|(at, robot)| {
                    let label = format!("{:?}", robot.read(cx).mood());
                    let robot = robot.clone();
                    div()
                        .id(("robot", at))
                        .on_click(move |_, _, cx| {
                            robot.update(cx, |robot, cx| {
                                let next = Mood::iter()
                                    .cycle()
                                    .skip_while(|mood| *mood != robot.mood())
                                    .nth(1)
                                    .unwrap_or_default();
                                robot.set_mood(next, cx);
                                robot.set_level(0.7, cx);
                            })
                        })
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.))
                        .child(self.robots[at].clone())
                        .child(
                            div()
                                .text_size(Text::Note.size())
                                .text_color(t.dim)
                                .child(label),
                        )
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.))
                        .child(face(24.))
                        .child(
                            div()
                                .text_size(Text::Note.size())
                                .text_color(t.dim)
                                .child("Still"),
                        ),
                ),
        )
    }

    fn rows(&self, cx: &App) -> impl IntoElement {
        let t = Tokens::global(cx);

        card(cx)
            .bg(t.deep)
            .child(section_label("Sidebar", cx))
            .child(
                SideRow::new("row-search", "Search")
                    .icon(Icon::Find)
                    .look(RowLook::Field),
            )
            .child(
                SideRow::new("row-new", "New chat")
                    .icon(Icon::Chat)
                    .look(RowLook::Chip),
            )
            .child(SideRow::new("row-current", "Trip to Lisbon").current(true))
            .child(SideRow::new("row-plain", "Groceries"))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .items_center()
                    .child(kbd("⌘K", cx))
                    .child(keycap("esc", t)),
            )
            .child(skeleton(0.6, cx))
            .child(note("No chats yet", cx))
    }

    fn sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let close = cx.listener(|gallery, _, _, cx| gallery.close(cx));
        let closer = |cx: &mut Context<Self>| {
            let entity = cx.entity();
            move |_: &mut Window, cx: &mut App| entity.update(cx, |gallery, cx| gallery.close(cx))
        };

        match self.open {
            Open::Nothing => None,
            Open::Confirm => Some(
                Sheet::new("confirm", "Delete this chat?")
                    .child(sheet_text(
                        "It goes from every device. This cannot be undone.",
                        false,
                        cx,
                    ))
                    .button(Button::new("cancel", "Cancel").quiet().on_click(close))
                    .button(
                        Button::new("delete", "Delete")
                            .danger()
                            .on_click(cx.listener(|gallery, _, _, cx| gallery.close(cx))),
                    )
                    .on_close(closer(cx))
                    .into_any_element(),
            ),
            Open::Rename => Some(
                Sheet::new("rename", "Rename chat")
                    .child(div().mb(px(14.)).child(TextField::new(self.rename.clone())))
                    .button(Button::new("cancel", "Cancel").quiet().on_click(close))
                    .button(
                        Button::new("save", "Save")
                            .primary()
                            .on_click(cx.listener(|gallery, _, _, cx| gallery.close(cx))),
                    )
                    .on_close(closer(cx))
                    .into_any_element(),
            ),
            Open::Over => Some(
                Over::new("over", "Shortcuts")
                    .note("Esc closes")
                    .child(
                        div()
                            .p(px(18.))
                            .text_size(Text::Small.size())
                            .child("Every key in the window."),
                    )
                    .into_any_element(),
            ),
        }
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tokens::global(cx).clone();
        let menu = self.menu_at.map(|at| {
            let close = cx.entity();
            let chose = cx.entity();
            context_menu(
                at,
                Menu::new("context", sample_menu())
                    .title("Weekly plan")
                    .on_choose(move |_, _, cx| chose.update(cx, |gallery, cx| gallery.close(cx))),
                move |_, cx| close.update(cx, |gallery, cx| gallery.close(cx)),
            )
        });

        div()
            .id("gallery")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|gallery, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    gallery.close(cx);
                }
            }))
            .relative()
            .size_full()
            .bg(t.ink)
            .text_color(t.fg)
            .font_family(t.body.clone())
            .text_size(Text::Body.size())
            .child(
                div()
                    .id("gallery-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .pt(px(38.))
                    .px(px(20.))
                    .pb(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(Text::Title.size())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(SharedString::from(format!(
                                        "Gallery, {}",
                                        Into::<&str>::into(t.skin)
                                    ))),
                            )
                            .child(self.skins(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(14.))
                            .items_start()
                            .child(
                                column()
                                    .child(self.buttons(cx))
                                    .child(self.fields(cx))
                                    .child(self.toggles(cx))
                                    .child(self.sheets(cx)),
                            )
                            .child(
                                column()
                                    .child(self.menus(cx))
                                    .child(self.robots(cx))
                                    .child(self.surfaces(cx)),
                            )
                            .child(
                                div()
                                    .w(px(250.))
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .gap(px(14.))
                                    .child(self.type_scale(cx))
                                    .child(self.rows(cx)),
                            ),
                    ),
            )
            .children(self.sheet(cx))
            .children(menu)
    }
}

fn column() -> gpui_kit::Div {
    div().flex_1().min_w_0().flex().flex_col().gap(px(14.))
}

/// A framed block of the gallery.
fn card(cx: &App) -> gpui_kit::Div {
    let t = Tokens::global(cx);

    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .rounded(t.radius_lg)
        .border_1()
        .border_color(t.border)
        .bg(t.surface)
}

fn sample_menu() -> Vec<MenuLine> {
    vec![
        MenuLine::action("Open"),
        MenuLine::action("Rename"),
        MenuLine::toggle("Pinned", true),
        MenuLine::toggle("Muted", false),
        MenuLine::Separator,
        MenuLine::Heading("Move to".into()),
        MenuLine::action("Work"),
        MenuLine::disabled("Archive"),
        MenuLine::Separator,
        MenuLine::warn("Delete"),
    ]
}
