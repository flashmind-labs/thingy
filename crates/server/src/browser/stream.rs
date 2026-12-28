//! A user watching their browser: `agent-browser`'s live pictures go to the
//! app, and what the user does there goes to the page.

use super::{Browser, Hold, State};
use crate::{
    api::router::{Sink, Uplink},
    protocol::{ApiError, BrowserEvent, BrowserFrame, BrowserInput, MAX_BROWSER_TEXT},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpStream, sync::watch as channel, time::sleep};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};
use tokio_util::task::AbortOnDropHandle;

type Pictures = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The page sizes an app may ask for.
const WIDTHS: std::ops::RangeInclusive<u32> = 320..=2560;
const HEIGHTS: std::ops::RangeInclusive<u32> = 240..=2000;
/// How often a page the user has is asked for a box that blocks it, which the
/// pictures do not show.
const DIALOGS: Duration = Duration::from_millis(500);
/// The longest name of a key.
const MAX_KEY: usize = 32;

/// What `agent-browser` streams. It also streams the agent's commands and
/// their results, which hold typed text and page contents, so those stay here.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Said {
    Frame {
        seq: u64,
        data: String,
        metadata: FrameSize,
    },
    Url {
        url: String,
    },
    Tabs {
        tabs: Vec<Tab>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Tab {
    active: bool,
    url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FrameSize {
    device_width: f64,
    device_height: f64,
}

/// What ended a run of pictures.
enum Ended {
    /// Chrome closed or started again.
    Pictures,
    /// The app stopped watching.
    Watching,
}

/// One app watching `browser`.
struct Viewer {
    browser: Arc<Browser>,
    uplink: Uplink<BrowserInput>,
    sink: Sink<BrowserEvent>,
    /// What the page asks in a box that blocks it.
    dialog: channel::Receiver<Option<String>>,
    /// The browser, while this app's user has it.
    hold: Option<Hold>,
    /// What the app was last told of who has it.
    told: bool,
    /// The address the app was last told, empty once the page closed.
    url: String,
}

/// What an app can show besides the page, which older ones cannot.
#[derive(Clone, Copy)]
pub(crate) struct Shows {
    /// That a page was stuck.
    pub(crate) stuck: bool,
    /// What a page asks in a box that blocks it.
    pub(crate) dialogs: bool,
}

/// Shows `browser` to an app until it stops watching.
pub(crate) async fn watch(
    browser: Arc<Browser>,
    shows: Shows,
    uplink: Uplink<BrowserInput>,
    sink: Sink<BrowserEvent>,
) -> Result<(), ApiError> {
    let mut state = browser.state.subscribe();
    let (asked, dialog) = channel::channel(None);
    let _asking = shows
        .dialogs
        .then(|| AbortOnDropHandle::new(tokio::spawn(ask(browser.clone(), asked))));
    let mut viewer = Viewer {
        browser,
        dialog,
        uplink,
        sink,
        hold: None,
        told: false,
        url: String::new(),
    };
    viewer
        .sink
        .send(&BrowserEvent::Control { user: false })
        .await?;

    loop {
        let State { port, stuck, .. } = *state.borrow_and_update();
        viewer.tell_control().await?;

        let Some(port) = port else {
            viewer.url.clear();
            let closed = if stuck && shows.stuck {
                BrowserEvent::Stuck {}
            } else {
                BrowserEvent::Closed {}
            };
            viewer.sink.send(&closed).await?;

            // The state also changes as the user takes the browser or gives it back.
            loop {
                tokio::select! {
                    _ = state.changed() => {
                        viewer.tell_control().await?;

                        let now = *state.borrow_and_update();

                        if now.port.is_some() || now.stuck != stuck {
                            break;
                        }
                    }
                    input = viewer.uplink.next() => match input? {
                        Some(input) => { viewer.take(input); }
                        None => return Ok(()),
                    }
                }
            }
            continue;
        };

        let pictures = connect_async(format!("ws://127.0.0.1:{port}/?pacing=ack")).await;
        let ended = match pictures {
            Ok((pictures, _)) => viewer.show(port, pictures, &mut state).await?,
            Err(error) => {
                log::debug!("a browser's pictures did not open: {error}");
                Ended::Pictures
            }
        };

        match ended {
            Ended::Watching => return Ok(()),
            Ended::Pictures => viewer.browser.ended(port),
        }
    }
}

/// Keeps `asked` at what the page asks while the user has it.
async fn ask(browser: Arc<Browser>, asked: channel::Sender<Option<String>>) {
    let _asker = browser.askers.clone();
    let mut state = browser.state.subscribe();

    // The sender lives as long as `browser`.
    while state
        .wait_for(|state| state.holds > 0 && state.port.is_some())
        .await
        .is_ok()
    {
        let dialog = browser.dialog().await;
        asked.send_if_modified(|asked| {
            let changed = *asked != dialog;
            *asked = dialog;
            changed
        });
        sleep(DIALOGS).await;
    }
}

impl Viewer {
    /// Passes the pictures of `port` on until they or the watching end.
    async fn show(
        &mut self,
        port: u16,
        mut pictures: Pictures,
        state: &mut channel::Receiver<State>,
    ) -> Result<Ended, ApiError> {
        loop {
            tokio::select! {
                said = pictures.next() => {
                    let Some(Ok(message)) = said else {
                        return Ok(Ended::Pictures);
                    };

                    let Message::Text(text) = message else {
                        continue;
                    };

                    match event(&text) {
                        // The tabs come with every change, mostly at the same address.
                        Some(BrowserEvent::Page { url }) if url == self.url => {}
                        Some(event) => {
                            if let BrowserEvent::Page { url } = &event {
                                self.url.clone_from(url);
                                self.browser.seen_at(url);
                            }

                            self.sink.send(&event).await?;
                        }
                        None => {}
                    }
                }
                _ = state.changed() => {
                    self.tell_control().await?;

                    if state.borrow_and_update().port != Some(port) {
                        return Ok(Ended::Pictures);
                    }
                }
                Ok(()) = self.dialog.changed() => {
                    let message = self.dialog.borrow_and_update().clone();
                    self.sink.send(&BrowserEvent::Dialog { message }).await?;
                }
                input = self.uplink.next() => {
                    let Some(input) = input? else {
                        return Ok(Ended::Watching);
                    };

                    for message in self.take(input) {
                        if pictures.send(Message::text(message.to_string())).await.is_err() {
                            return Ok(Ended::Pictures);
                        }
                    }
                }
            }
        }
    }

    /// Tells the app who has the browser, when that changed.
    async fn tell_control(&mut self) -> Result<(), ApiError> {
        let user = self.browser.state.borrow().holds > 0;

        if user != self.told {
            self.told = user;
            self.sink.send(&BrowserEvent::Control { user }).await?;
        }

        Ok(())
    }

    /// Does what the app asks, and returns what the page gets of it.
    fn take(&mut self, input: BrowserInput) -> Vec<Value> {
        match input {
            BrowserInput::Size { width, height } => {
                let width = width.clamp(*WIDTHS.start(), *WIDTHS.end());
                let height = height.clamp(*HEIGHTS.start(), *HEIGHTS.end());
                let browser = self.browser.clone();
                // It waits for the agent's command, and the pictures go on.
                tokio::spawn(async move { browser.resize(width, height).await });
                Vec::new()
            }
            BrowserInput::TakeOver {} => {
                if self.hold.is_none() {
                    self.hold = Some(self.browser.hold());
                }
                Vec::new()
            }
            BrowserInput::HandBack {} => {
                self.hold = None;
                self.browser.handed_back.notify_waiters();
                Vec::new()
            }
            BrowserInput::Drawn { .. } => to_page(input),
            BrowserInput::AnswerDialog { accept } => {
                if self.browser.state.borrow().holds > 0 {
                    let browser = self.browser.clone();
                    tokio::spawn(async move { browser.answer_dialog(accept).await });
                }
                Vec::new()
            }
            _ if self.browser.state.borrow().holds > 0 => {
                self.browser.touch();
                to_page(input)
            }
            _ => Vec::new(),
        }
    }
}

/// What the app is told of `text`, a message from `agent-browser`.
fn event(text: &str) -> Option<BrowserEvent> {
    match serde_json::from_str(text).ok()? {
        Said::Frame {
            seq,
            data,
            metadata,
        } => Some(BrowserEvent::Frame {
            frame: BrowserFrame {
                seq,
                jpeg: STANDARD.decode(data).ok()?,
                width: metadata.device_width.round() as u32,
                height: metadata.device_height.round() as u32,
            },
        }),
        Said::Url { url } => Some(BrowserEvent::Page { url }),
        Said::Tabs { tabs } => tabs
            .into_iter()
            .find(|tab| tab.active)
            .map(|tab| BrowserEvent::Page { url: tab.url }),
        Said::Other => None,
    }
}

/// `input` as `agent-browser` takes it.
fn to_page(input: BrowserInput) -> Vec<Value> {
    let mouse = |event: &str, x: f64, y: f64| json!({ "type": "input_mouse", "eventType": event, "x": x, "y": y });
    let button = |event: &str, x: f64, y: f64, right: bool, clicks: u32| {
        json!({
            "type": "input_mouse", "eventType": event, "x": x, "y": y,
            "button": if right { "right" } else { "left" }, "clickCount": clicks.clamp(1, 3),
        })
    };
    let typed = |text: &str| json!({ "type": "input_keyboard", "eventType": "char", "text": text });
    let pressed = |event: &str, key: &str, code: &str, modifiers: u32| {
        json!({
            "type": "input_keyboard", "eventType": event,
            "key": key, "code": code, "modifiers": modifiers & 15,
        })
    };

    match input {
        BrowserInput::Drawn { seq } => vec![json!({ "type": "ack", "seq": seq })],
        BrowserInput::PointerMove { x, y } => vec![mouse("mouseMoved", x, y)],
        BrowserInput::PointerDown {
            x,
            y,
            right,
            clicks,
        } => {
            vec![button("mousePressed", x, y, right, clicks)]
        }
        BrowserInput::PointerUp {
            x,
            y,
            right,
            clicks,
        } => {
            vec![button("mouseReleased", x, y, right, clicks)]
        }
        BrowserInput::Wheel { x, y, dx, dy } => {
            let mut wheel = mouse("mouseWheel", x, y);
            wheel["deltaX"] = json!(dx);
            wheel["deltaY"] = json!(dy);
            vec![wheel]
        }
        BrowserInput::KeyDown {
            key,
            code,
            modifiers,
        } if key.len() <= MAX_KEY && code.len() <= MAX_KEY => {
            let mut sent = vec![pressed("keyDown", &key, &code, modifiers)];

            // Return submits a form only with its character.
            if key == "Enter" {
                sent.push(typed("\r"));
            }

            sent
        }
        BrowserInput::KeyUp {
            key,
            code,
            modifiers,
        } if key.len() <= MAX_KEY && code.len() <= MAX_KEY => {
            vec![pressed("keyUp", &key, &code, modifiers)]
        }
        BrowserInput::Text { text } => text
            .chars()
            .take(MAX_BROWSER_TEXT)
            .map(|c| typed(c.encode_utf8(&mut [0; 4])))
            .collect(),
        BrowserInput::KeyDown { .. }
        | BrowserInput::KeyUp { .. }
        | BrowserInput::Size { .. }
        | BrowserInput::TakeOver {}
        | BrowserInput::HandBack {}
        | BrowserInput::AnswerDialog { .. } => Vec::new(),
    }
}
