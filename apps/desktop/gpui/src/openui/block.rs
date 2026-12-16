//! One OpenUI block in a reply: its source as it streams in, the state its
//! fields and buttons change, and what a click sends. The chat keeps one
//! entity per block position in a reply, so a reply that streams on hands
//! the same entity its longer source and what the reader typed stays.

use super::actions::{self, FieldValue, Outgoing};
use gpui_kit::{
    App, AppContext, ClipboardItem, Context, Entity, SharedString, Subscription, Task, Window,
    component::input::{InputEvent, InputState, TextareaState},
};
use std::{collections::HashMap, rc::Rc, time::Duration};
use thingy_openui::{ButtonAction, Component, Element, ParseResult, State, StreamParser, Value};

/// Sends a button's message or a form's values as the user's next message.
pub type OnMessage = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// How long Copy reads Copied (`CopyButton` in `kit.tsx`).
const COPIED_FOR: Duration = Duration::from_millis(1200);

/// A field in a block: its form, if it is in one, and its name. Values the
/// reader entered are kept by it, as the runtime's form state keeps them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldKey {
    pub form: Option<SharedString>,
    pub name: SharedString,
}

/// What kind of field it is, with what that kind needs to draw.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    Line {
        placeholder: SharedString,
    },
    Lines {
        placeholder: SharedString,
        rows: usize,
    },
    Choice {
        options: Vec<SharedString>,
    },
    Flag,
}

/// A field as the tree last showed it.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenField {
    /// Where it sits in the tree, as the drawing finds it.
    pub path: SharedString,
    pub key: FieldKey,
    pub kind: FieldKind,
    /// The prop that holds its value: a binding, a literal or nothing.
    pub prop: Option<Value>,
}

/// The editor behind a text field, made once and kept.
pub struct Editor {
    pub kind: EditorKind,
    /// The placeholder it was last given.
    placeholder: SharedString,
    _subscription: Subscription,
}

/// One line or several.
pub enum EditorKind {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
}

/// What the block made of the source it was last given.
#[derive(Debug, Clone, PartialEq)]
pub enum Drawn {
    /// A tree to draw.
    Tree(Element),
    /// Nothing yet: still streaming, or nothing in it is a component.
    Empty,
}

pub struct OpenUiBlock {
    pub(super) source: SharedString,
    pub(super) streaming: bool,
    parser: StreamParser,
    result: ParseResult,
    state: State,
    pub(super) drawn: Drawn,
    /// What the source view lists under the source.
    pub(super) problems: Vec<SharedString>,
    pub(super) show_source: bool,
    pub(super) copied: bool,
    copy_reset: Option<Task<()>>,
    /// Values entered in fields bound to no variable.
    entered: HashMap<FieldKey, FieldValue>,
    pub(super) editors: HashMap<FieldKey, Editor>,
    pub(super) seen: Vec<SeenField>,
    /// The tab picked in each `Tabs`, by where it sits in the tree.
    pub(super) tabs: HashMap<SharedString, usize>,
    pub(super) open_select: Option<FieldKey>,
    /// The width the body last laid out in, for grids that fit columns to it.
    pub(super) width: f32,
    on_message: OnMessage,
}

impl OpenUiBlock {
    pub fn new(
        source: &str,
        streaming: bool,
        on_message: OnMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut parser = StreamParser::new();
        let result = parser.set(source, !streaming);
        let state = State::new(&result);
        let mut block = Self {
            source: source.to_owned().into(),
            streaming,
            parser,
            result,
            state,
            drawn: Drawn::Empty,
            problems: Vec::new(),
            show_source: false,
            copied: false,
            copy_reset: None,
            entered: HashMap::new(),
            editors: HashMap::new(),
            seen: Vec::new(),
            tabs: HashMap::new(),
            open_select: None,
            width: 0.,
            on_message,
        };
        block.refresh(window, cx);
        block
    }

    /// Takes the block's source as it stands now. Variables the reader
    /// changed and fields they filled in keep what they hold.
    pub fn set_source(
        &mut self,
        source: &str,
        streaming: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.source.as_ref() == source && self.streaming == streaming {
            return;
        }

        self.result = self.parser.set(source, !streaming);
        self.state.update(&self.result);
        self.source = source.to_owned().into();
        self.streaming = streaming;
        self.refresh(window, cx);
    }

    /// Evaluates the tree again against the state, and brings the editors
    /// in line with it.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let evaluated = self.state.evaluate(&self.result);
        self.problems = self
            .result
            .meta
            .errors
            .iter()
            .map(|error| SharedString::from(error.message.clone()))
            .chain(
                evaluated
                    .errors
                    .iter()
                    .map(|_| SharedString::from("root does not evaluate to a component")),
            )
            .collect();
        self.drawn = evaluated.root.map_or(Drawn::Empty, Drawn::Tree);

        let mut seen = Vec::new();
        if let Drawn::Tree(root) = &self.drawn {
            self.walk(root, &"root".into(), None, &mut seen);
        }
        self.seen = seen;

        for index in 0..self.seen.len() {
            self.sync_editor(index, window, cx);
        }

        cx.notify();
    }

    /// Lists the fields the tree shows, in the order they draw. A `Tabs`
    /// shows only its open tab, so only that tab's fields count.
    fn walk(
        &self,
        element: &Element,
        path: &SharedString,
        form: Option<&SharedString>,
        seen: &mut Vec<SeenField>,
    ) {
        let text = |prop: &str| {
            element
                .prop(prop)
                .and_then(Value::as_str)
                .map(SharedString::from)
        };

        match element.component {
            Component::Form => {
                let name = text("name").unwrap_or_default();
                for (child, path) in children(element, "fields", path) {
                    self.walk(child, &path, Some(&name), seen);
                }
                return;
            }
            Component::Tabs => {
                let tabs = children(element, "tabs", path);
                let open = self.open_tab(path, tabs.len());
                if let Some((tab, path)) = tabs.get(open) {
                    self.walk(tab, path, form, seen);
                }
                return;
            }
            Component::Input | Component::TextArea | Component::Select | Component::Toggle => {
                let Some(name) = text("name") else {
                    return;
                };
                let placeholder = text("placeholder").unwrap_or_default();
                let (kind, prop) = match element.component {
                    Component::Input => (FieldKind::Line { placeholder }, "value"),
                    Component::TextArea => {
                        let rows = element
                            .prop("rows")
                            .and_then(Value::as_f64)
                            .filter(|rows| (2. ..=10.).contains(rows))
                            .map_or(3, |rows| rows.round() as usize);
                        (FieldKind::Lines { placeholder, rows }, "value")
                    }
                    Component::Select => {
                        let options = element
                            .prop("options")
                            .and_then(Value::as_list)
                            .unwrap_or_default()
                            .iter()
                            .filter_map(Value::as_str)
                            .map(SharedString::from)
                            .collect();
                        (FieldKind::Choice { options }, "value")
                    }
                    _ => (FieldKind::Flag, "on"),
                };

                seen.push(SeenField {
                    path: path.clone(),
                    key: FieldKey {
                        form: form.cloned(),
                        name,
                    },
                    kind,
                    prop: element.prop(prop).cloned(),
                });
                return;
            }
            _ => {}
        }

        for (name, value) in &element.props {
            for (child, path) in elements_in(value, &format!("{path}.{name}").into()) {
                self.walk(child, &path, form, seen);
            }
        }
    }

    /// The tab open in the `Tabs` at `path`, kept inside the ones it has.
    pub(super) fn open_tab(&self, path: &SharedString, count: usize) -> usize {
        self.tabs
            .get(path)
            .copied()
            .unwrap_or(0)
            .min(count.saturating_sub(1))
    }

    pub(super) fn pick_tab(
        &mut self,
        path: SharedString,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.insert(path, index);
        self.refresh(window, cx);
    }

    /// What a field holds now: its variable's value when it is bound to
    /// one, else what the reader entered, else what the block wrote, else
    /// nothing; read as the field's kind reads it.
    pub(super) fn value_of(&self, field: &SeenField) -> FieldValue {
        let held = match &field.prop {
            Some(Value::Binding(binding)) => self.state.get(&binding.target).cloned(),
            prop => self
                .entered
                .get(&field.key)
                .map(|value| match value {
                    FieldValue::Text(text) => Value::Str(text.clone()),
                    FieldValue::Flag(on) => Value::Bool(*on),
                })
                .or_else(|| prop.clone()),
        };

        narrow(&field.kind, held.as_ref())
    }

    /// Writes what the reader entered in a field: to its variable when it
    /// is bound to one, else to the block's own record.
    pub(super) fn enter(
        &mut self,
        key: &FieldKey,
        value: FieldValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.seen.iter().find(|field| &field.key == key) else {
            return;
        };

        match &field.prop {
            Some(Value::Binding(binding)) => {
                let entered = match &value {
                    FieldValue::Text(text) => Value::Str(text.clone()),
                    FieldValue::Flag(on) => Value::Bool(*on),
                };
                let binding = binding.clone();
                self.state.write(&binding, &entered);
            }
            _ => {
                self.entered.insert(key.clone(), value);
            }
        }

        self.refresh(window, cx);
    }

    /// Makes the editor for a text field if it has none, and sets it to
    /// what the field holds when a step or the stream moved it.
    fn sync_editor(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let field = &self.seen[index];
        let (placeholder, rows) = match &field.kind {
            FieldKind::Line { placeholder } => (placeholder.clone(), None),
            FieldKind::Lines { placeholder, rows } => (placeholder.clone(), Some(*rows)),
            FieldKind::Choice { .. } | FieldKind::Flag => return,
        };
        let key = field.key.clone();
        let FieldValue::Text(value) = self.value_of(field) else {
            return;
        };

        let fits = matches!(
            (self.editors.get(&key).map(|editor| &editor.kind), rows),
            (Some(EditorKind::Line(_)), None) | (Some(EditorKind::Lines(_)), Some(_))
        );
        if !fits {
            let editor = self.make_editor(&key, &placeholder, rows, &value, window, cx);
            self.editors.insert(key.clone(), editor);
        }

        let streaming = self.streaming;
        let Some(editor) = self.editors.get_mut(&key) else {
            return;
        };
        let placeholder = (editor.placeholder != placeholder).then(|| {
            editor.placeholder = placeholder.clone();
            placeholder
        });

        match &editor.kind {
            EditorKind::Line(state) => state.update(cx, |state, cx| {
                if state.value().as_ref() != value {
                    state.set_value(value.clone(), window, cx);
                }
                if let Some(placeholder) = placeholder {
                    state.set_placeholder(placeholder, window, cx);
                }
                state.set_disabled(streaming, cx);
            }),
            EditorKind::Lines(state) => state.update(cx, |state, cx| {
                if state.value().as_ref() != value {
                    state.set_value(value.clone(), window, cx);
                }
                if let Some(placeholder) = placeholder {
                    state.set_placeholder(placeholder, window, cx);
                }
                state.set_disabled(streaming, cx);
            }),
        }
    }

    fn make_editor(
        &mut self,
        key: &FieldKey,
        placeholder: &SharedString,
        rows: Option<usize>,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Editor {
        let (shown, value) = (placeholder.clone(), value.to_owned());
        let placeholder = shown.clone();

        let (kind, subscription) = match rows {
            None => {
                let state = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                });
                let key = key.clone();
                let subscription =
                    cx.subscribe_in(&state, window, move |this, state, event, window, cx| {
                        match event {
                            InputEvent::Change => {
                                let text = state.read(cx).value().to_string();
                                this.enter(&key, FieldValue::Text(text), window, cx);
                            }
                            // Return in a form's field sends the form, as it does on the web.
                            InputEvent::PressEnter { .. } => {
                                if let Some(form) = key.form.clone() {
                                    this.submit(&form, window, cx);
                                }
                            }
                            InputEvent::Focus | InputEvent::Blur => {}
                        }
                    });
                (EditorKind::Line(state), subscription)
            }
            Some(rows) => {
                let state = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .rows(rows)
                        .placeholder(placeholder)
                        .default_value(value)
                });
                let key = key.clone();
                let subscription =
                    cx.subscribe_in(&state, window, move |this, state, event, window, cx| {
                        if let InputEvent::Change = event {
                            let text = state.read(cx).value().to_string();
                            this.enter(&key, FieldValue::Text(text), window, cx);
                        }
                    });
                (EditorKind::Lines(state), subscription)
            }
        };

        Editor {
            kind,
            placeholder: shown,
            _subscription: subscription,
        }
    }

    /// Presses a button: steps that change state run here, and what it
    /// asks of the app goes out in order.
    pub(super) fn press(
        &mut self,
        label: &str,
        action: ButtonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.streaming {
            return;
        }

        let outgoing = actions::press(label, action, &mut self.state);
        self.refresh(window, cx);
        self.deliver(outgoing, window, cx);
    }

    /// Follows a `Link`.
    pub(super) fn follow(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let outgoing = actions::follow(url).into_iter().collect();
        self.deliver(outgoing, window, cx);
    }

    /// Sends the form named `name` with what its fields hold, each field
    /// once, in the order they draw.
    pub(super) fn submit(
        &mut self,
        name: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.streaming {
            return;
        }

        let mut fields: Vec<(String, FieldValue)> = Vec::new();
        for field in self
            .seen
            .iter()
            .filter(|field| field.key.form.as_ref() == Some(name))
        {
            if fields
                .iter()
                .any(|(seen, _)| seen == field.key.name.as_ref())
            {
                continue;
            }
            fields.push((field.key.name.to_string(), self.value_of(field)));
        }

        let message = actions::form_message(name, &fields);
        self.deliver(vec![Outgoing::Message(message)], window, cx);
    }

    fn deliver(&mut self, outgoing: Vec<Outgoing>, window: &mut Window, cx: &mut Context<Self>) {
        for out in outgoing {
            match out {
                Outgoing::Message(text) => (self.on_message)(&text, window, cx),
                Outgoing::OpenUrl(url) => cx.open_url(&url),
            }
        }
    }

    pub(super) fn toggle_source(&mut self, cx: &mut Context<Self>) {
        self.show_source = !self.show_source;
        cx.notify();
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.source.to_string()));
        self.copied = true;
        self.copy_reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            this.update(cx, |block, cx| {
                block.copied = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(super) fn set_open_select(&mut self, key: Option<FieldKey>, cx: &mut Context<Self>) {
        self.open_select = key;
        cx.notify();
    }

    pub(super) fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if (self.width - width).abs() > 0.5 {
            self.width = width;
            cx.notify();
        }
    }
}

/// A field's value as its kind reads it: text (a number as its text), a
/// choice among the options (the first when it holds none of them), or on
/// and off.
pub fn narrow(kind: &FieldKind, held: Option<&Value>) -> FieldValue {
    let text = match held {
        Some(Value::Str(text)) => Some(text.clone()),
        Some(Value::Num(n)) => Some(thingy_openui::js_number_to_string(*n)),
        _ => None,
    };

    match kind {
        FieldKind::Line { .. } | FieldKind::Lines { .. } => {
            FieldValue::Text(text.unwrap_or_default())
        }
        FieldKind::Choice { options } => FieldValue::Text(
            text.filter(|text| options.iter().any(|option| option.as_ref() == text))
                .or_else(|| options.first().map(ToString::to_string))
                .unwrap_or_default(),
        ),
        FieldKind::Flag => FieldValue::Flag(matches!(held, Some(Value::Bool(true)))),
    }
}

/// The elements in a list prop, each with its path in the tree.
pub fn children<'a>(
    element: &'a Element,
    prop: &str,
    path: &SharedString,
) -> Vec<(&'a Element, SharedString)> {
    element
        .prop(prop)
        .map(|value| elements_in(value, &format!("{path}.{prop}").into()))
        .unwrap_or_default()
}

/// The elements a value holds, directly or in lists, with their paths.
pub fn elements_in<'a>(value: &'a Value, path: &SharedString) -> Vec<(&'a Element, SharedString)> {
    match value {
        Value::Element(element) => vec![(element.as_ref(), path.clone())],
        Value::List(items) => items
            .iter()
            .enumerate()
            .flat_map(|(index, item)| elements_in(item, &format!("{path}.{index}").into()))
            .collect(),
        _ => Vec::new(),
    }
}
