//! The tools that use the user's Mac through its desktop link (see
//! `crate::app::desktop`): reading its screen, and clicking, typing and
//! opening apps on it. The turn's first action asks the user once; after they
//! allow it, the rest of the turn acts without asking.

use super::args::text;
use crate::{
    agent::images::Describer,
    app::desktop::{MacError, MacSession},
    apps::permissions::ApprovalPayload,
    protocol::{
        Approval, ApprovalField,
        desktop::{KeyPress, MouseButton, Permission, Reply, Request, Target, Tree, Window},
    },
};
use async_trait::async_trait;
use flashmind::types::{
    ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::{Value, json};
use std::{fmt::Write, sync::Arc};

/// Most elements a look lists.
const MAX_ELEMENTS: u32 = 300;
/// The longer side of a screenshot, in pixels.
const SCREENSHOT_SIDE: u32 = 1440;
/// Lines a scroll moves when the call does not say.
const SCROLL_LINES: i64 = 5;
const MAX_SCROLL_LINES: i64 = 50;

/// The result of every call after the user pressed Stop on the Mac.
pub(crate) const STOPPED: &str = "Not done: the user pressed Stop on their Mac, so Thingy \
     stopped using it. Do not use the Mac again in this turn. Tell them briefly what was done \
     and what was left.";

/// The result of the call the user allowed, which itself did nothing.
pub(crate) const ALLOWED: &str = "The user allowed Thingy to use their Mac for this request; \
     this step was not done yet. The screen may have changed while they answered: call \
     mac_look, then do this step and the rest.";

/// What an acting tool's description adds.
const ACTS: &str = "The first action in a turn shows the user a card asking to let Thingy use \
     their Mac for this request; once they allow it, the turn's other actions run without \
     asking. Before you send a message, post, pay, buy, or delete anything on the Mac, stop and \
     ask the user in the chat first.";

/// A turn's Mac: the session, and what it needs to ask and to see.
pub(crate) struct Mac {
    pub(crate) session: MacSession,
    /// The call the user just allowed, which allows the rest of the turn.
    pub(crate) approved: Option<String>,
    /// Describes screenshots; `None` when no model here sees images.
    pub(crate) describer: Option<Describer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::IntoStaticStr, strum::EnumString)]
#[strum(ascii_case_insensitive)]
pub(crate) enum MacTool {
    #[strum(serialize = "mac_look")]
    Look,
    #[strum(serialize = "mac_screenshot")]
    Screenshot,
    #[strum(serialize = "mac_click")]
    Click,
    #[strum(serialize = "mac_type")]
    Type,
    #[strum(serialize = "mac_key")]
    Key,
    #[strum(serialize = "mac_scroll")]
    Scroll,
    #[strum(serialize = "mac_open")]
    Open,
}

impl MacTool {
    pub(crate) const ALL: [Self; 7] = [
        Self::Look,
        Self::Screenshot,
        Self::Click,
        Self::Type,
        Self::Key,
        Self::Scroll,
        Self::Open,
    ];

    /// Whether it changes something on the Mac, rather than only reading it.
    pub(crate) fn acts(self) -> bool {
        !matches!(self, Self::Look | Self::Screenshot)
    }

    /// What the tool does, as the model reads it.
    fn describe(self) -> &'static str {
        match self {
            MacTool::Look => {
                "Read the user's Mac: the frontmost app's window as a list of numbered elements \
                 (buttons, fields, text, menus), then the windows on screen. Click or scroll an \
                 element by its number; the numbers change after each look. Look again only when \
                 the next step needs new numbers, not to check that a step worked."
            }
            MacTool::Screenshot => {
                "Take a screenshot of the user's Mac and get a description of it with the pixel \
                 positions of what can be clicked, and the image size. Use it only when mac_look \
                 lacks what you need, such as a picture, a canvas or a web page that lists \
                 nothing. Points given to mac_click and mac_scroll are in this screenshot's \
                 pixels."
            }
            MacTool::Click => {
                "Click on the user's Mac: an element by its number from the last mac_look, or \
                 a point (x, y) in the last screenshot's pixels. It says what it clicked."
            }
            MacTool::Type => {
                "Type text on the user's Mac into whatever has focus; click the field first. \
                 Use mac_key for Return, Tab or shortcuts."
            }
            MacTool::Key => {
                "Press a key or shortcut on the user's Mac, written like cmd+shift+t, return, \
                 tab, escape, space, left or f5."
            }
            MacTool::Scroll => {
                "Scroll on the user's Mac, over an element from the last mac_look or a point \
                 in the last screenshot, else where the pointer is."
            }
            MacTool::Open => {
                "Open an app on the user's Mac by name (Safari) or bundle id (com.apple.Notes) \
                 and bring it to the front, or open a web page by its address \
                 (https://github.com/notifications) in the default browser. Open a page by its \
                 address instead of clicking or typing in the browser."
            }
        }
    }
}

/// Registers the Mac tools for a turn; only the reading ones unless it may `act`.
pub(crate) fn register(registry: &mut ToolRegistry, mac: &Arc<Mac>, act: bool) {
    for kind in MacTool::ALL {
        if act || !kind.acts() {
            let description = match kind.acts() {
                true => format!("{} {ACTS}", kind.describe()),
                false => kind.describe().to_owned(),
            };
            registry.register(Arc::new(MacCall {
                kind,
                description,
                mac: mac.clone(),
            }));
        }
    }
}

/// The card's fields for an acting call: what the turn is for, when known, and its first step.
pub(crate) fn approval_fields(goal: &str, tool: &str, args: &Value) -> Vec<ApprovalField> {
    let mut fields = Vec::new();

    if !goal.is_empty() {
        fields.push(ApprovalField {
            label: "For".to_owned(),
            value: goal.to_owned(),
            item: None,
        });
    }

    if let Ok(kind) = tool.parse::<MacTool>()
        && let Ok(request) = request(kind, args)
    {
        fields.push(ApprovalField {
            label: "First step".to_owned(),
            value: step(&request),
            item: None,
        });
    }

    fields
}

/// The card's action and app.
pub(crate) const APP_NAME: &str = "Mac";
pub(crate) const ACTION: &str = "use your Mac";

struct MacCall {
    kind: MacTool,
    description: String,
    mac: Arc<Mac>,
}

#[async_trait]
impl Tool for MacCall {
    fn name(&self) -> &str {
        Into::<&'static str>::into(self.kind)
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        let target = json!({
            "element": {
                "type": "integer",
                "minimum": 0,
                "description": "An element's number from the last mac_look."
            },
            "x": { "type": "number", "description": "A point's x in the last screenshot's pixels." },
            "y": { "type": "number", "description": "A point's y in the last screenshot's pixels." }
        });
        let with_target = |extra: Value| {
            let mut properties = target.clone();

            if let (Some(properties), Value::Object(extra)) = (properties.as_object_mut(), extra) {
                properties.extend(extra);
            }

            properties
        };

        match self.kind {
            MacTool::Look => json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            MacTool::Screenshot => json!({
                "type": "object",
                "properties": {
                    "looking_for": {
                        "type": "string",
                        "description": "What you need to find on screen, such as \"the Send button\"."
                    }
                },
                "additionalProperties": false
            }),
            MacTool::Click => json!({
                "type": "object",
                "properties": with_target(json!({
                    "button": { "type": "string", "enum": ["left", "right"] },
                    "double": { "type": "boolean", "description": "A double click." }
                })),
                "additionalProperties": false
            }),
            MacTool::Type => json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string" }
                },
                "required": ["text"],
                "additionalProperties": false
            }),
            MacTool::Key => json!({
                "type": "object",
                "properties": {
                    "keys": { "type": "string", "description": "Such as cmd+t or return." }
                },
                "required": ["keys"],
                "additionalProperties": false
            }),
            MacTool::Scroll => json!({
                "type": "object",
                "properties": with_target(json!({
                    "direction": { "type": "string", "enum": ["up", "down", "left", "right"] },
                    "lines": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_SCROLL_LINES,
                        "description": "How far, in lines. Default 5."
                    }
                })),
                "required": ["direction"],
                "additionalProperties": false
            }),
            MacTool::Open => json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "An app's name or bundle id, or a URL."
                    }
                },
                "required": ["target"],
                "additionalProperties": false
            }),
        }
    }

    // One session, in order: a click names an element of the look before it.
    fn concurrent(&self) -> bool {
        false
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(120)
    }

    fn humanize(&self, args: &Value) -> String {
        match request(self.kind, args) {
            Ok(Request::Tree { .. }) => "Looking at the Mac".to_owned(),
            Ok(Request::Screenshot { .. }) => "Taking a screenshot of the Mac".to_owned(),
            Ok(request) => format!("On the Mac: {}", step(&request)),
            Err(_) => "Using the Mac".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let request = match request(self.kind, &ctx.args) {
            Ok(request) => request,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let mac = &self.mac;

        // The call the user allowed runs on resuming, after they answered on some screen,
        // in a new session whose element numbers are not yet known: it only allows.
        if self.kind.acts() && mac.approved.as_deref() == Some(id) {
            mac.session.allow();
            return Ok(ToolResult::success(id, ALLOWED));
        }

        if self.kind.acts() && !mac.session.allowed() {
            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: ACTION.to_owned(),
                fields: approval_fields(mac.session.goal(), self.name(), &ctx.args),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        Ok(match self.kind {
            MacTool::Look => look(mac, id).await,
            MacTool::Screenshot => screenshot(mac, id, text(&ctx.args, "looking_for")).await,
            _ => match mac.session.ask(&request).await {
                Ok(Reply::Done { detail }) if detail.trim().is_empty() => {
                    ToolResult::success(id, "Done.")
                }
                Ok(Reply::Done { detail }) => ToolResult::success(id, detail),
                Ok(reply) => other(id, reply),
                Err(e) => failed(id, e),
            },
        })
    }
}

/// The request a call makes, or why its arguments do not make one.
fn request(kind: MacTool, args: &Value) -> Result<Request, String> {
    Ok(match kind {
        MacTool::Look => Request::Tree {
            max_elements: MAX_ELEMENTS,
        },
        MacTool::Screenshot => Request::Screenshot {
            max_side: SCREENSHOT_SIDE,
        },
        MacTool::Click => Request::Click {
            target: target(args)?.ok_or("Give an element number, or x and y.")?,
            button: match text(args, "button") {
                Some("right") => MouseButton::Right,
                _ => MouseButton::Left,
            },
            count: if args.get("double").and_then(Value::as_bool) == Some(true) {
                2
            } else {
                1
            },
        },
        MacTool::Type => Request::Type {
            text: args
                .get("text")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .ok_or("Give the text to type.")?
                .to_owned(),
        },
        MacTool::Key => Request::Key {
            press: text(args, "keys")
                .ok_or("Give the keys to press, such as cmd+t.")?
                .parse::<KeyPress>()?,
        },
        MacTool::Scroll => {
            let lines = args
                .get("lines")
                .and_then(Value::as_i64)
                .unwrap_or(SCROLL_LINES)
                .clamp(1, MAX_SCROLL_LINES);
            // Clamped above, so it fits.
            let lines = i32::try_from(lines).unwrap_or(5);
            let (dx, dy) = match text(args, "direction") {
                Some("up") => (0, -lines),
                Some("down") => (0, lines),
                Some("left") => (-lines, 0),
                Some("right") => (lines, 0),
                _ => return Err("Give a direction: up, down, left or right.".to_owned()),
            };
            Request::Scroll {
                at: target(args)?,
                dx,
                dy,
            }
        }
        MacTool::Open => Request::Open {
            target: open_target(
                text(args, "target").ok_or("Give an app's name or bundle id, or a URL.")?,
            ),
        },
    })
}

/// Top-level domains that make a bare host, such as `github.com`, a web address.
const WEB_ENDINGS: [&str; 10] = [
    "com", "org", "net", "io", "dev", "app", "ai", "co", "me", "edu",
];

/// What `mac_open` hands the Mac: a web address without its scheme, such as
/// `github.com/notifications` or `www.example.org`, gets `https://`, since the
/// Mac would look for an app by that name. App names and bundle ids, such as
/// `Safari` or `com.apple.Notes`, stay as they are.
fn open_target(target: &str) -> String {
    let target = target.trim();
    let host = target.split('/').next().unwrap_or_default();
    let labels: Vec<&str> = host.split('.').collect();
    // A bundle id reads backwards, `com.apple.Notes`; a bare host ends in its top-level domain.
    let bare_host = match (labels.first(), labels.last()) {
        (Some(first), Some(last)) if labels.len() > 1 => {
            WEB_ENDINGS.contains(last) && !WEB_ENDINGS.contains(first)
        }
        _ => false,
    };
    let web = !target.contains("://")
        && !target.contains(char::is_whitespace)
        && host.contains('.')
        && (target.contains('/') || host.starts_with("www.") || bare_host);

    match web {
        true => format!("https://{target}"),
        false => target.to_owned(),
    }
}

/// Where a call points: an element, a point, or nowhere in particular.
fn target(args: &Value) -> Result<Option<Target>, String> {
    if let Some(element) = args.get("element").filter(|value| !value.is_null()) {
        let index = element
            .as_u64()
            .and_then(|index| u32::try_from(index).ok())
            .ok_or("An element is a number from the last mac_look.")?;
        return Ok(Some(Target::Element { index }));
    }

    match (
        args.get("x").and_then(Value::as_f64),
        args.get("y").and_then(Value::as_f64),
    ) {
        (Some(x), Some(y)) => Ok(Some(Target::Point { x, y })),
        (None, None) => Ok(None),
        _ => Err("A point needs both x and y.".to_owned()),
    }
}

/// One action in a few words, as the card and the chat show it.
fn step(request: &Request) -> String {
    let at = |target: &Target| match target {
        Target::Element { index } => format!("element {index}"),
        Target::Point { x, y } => format!("({x:.0}, {y:.0})"),
    };

    match request {
        Request::Click {
            target,
            button,
            count,
        } => {
            let how = match (button, count) {
                (MouseButton::Right, _) => "right-click",
                (MouseButton::Left, 2) => "double-click",
                _ => "click",
            };
            format!("{how} {}", at(target))
        }
        Request::Type { text } => {
            format!("type \"{}\"", crate::apps::permissions::shorten(text, 80))
        }
        Request::Key { press } => format!("press {press}"),
        Request::Scroll { at: place, dx, dy } => {
            let way = match (dx.signum(), dy.signum()) {
                (_, 1) => "down",
                (_, -1) => "up",
                (1, _) => "right",
                _ => "left",
            };
            match place {
                Some(place) => format!("scroll {way} at {}", at(place)),
                None => format!("scroll {way}"),
            }
        }
        Request::Open { target } => format!("open {target}"),
        Request::Tree { .. } => "look at the screen".to_owned(),
        Request::Screenshot { .. } => "take a screenshot".to_owned(),
        _ => "use the Mac".to_owned(),
    }
}

/// The frontmost app's elements, then the windows on screen.
async fn look(mac: &Mac, id: &str) -> ToolResult {
    let tree = match mac
        .session
        .ask(&Request::Tree {
            max_elements: MAX_ELEMENTS,
        })
        .await
    {
        Ok(Reply::Tree(tree)) => tree_text(&tree),
        Ok(reply) => return other(id, reply),
        Err(e) => return failed(id, e),
    };
    let windows = match mac.session.ask(&Request::Windows {}).await {
        Ok(Reply::Windows { windows }) => windows_text(&windows),
        Ok(Reply::Failed { reason, .. }) => format!("The windows could not be listed: {reason}"),
        Ok(reply) => return other(id, reply),
        Err(e) => return failed(id, e),
    };
    ToolResult::success(id, format!("{tree}\n\n{windows}"))
}

fn tree_text(tree: &Tree) -> String {
    let mut text = format!("Frontmost app: {}", tree.app);

    if let Some(window) = tree.window.as_deref().filter(|window| !window.is_empty()) {
        let _ = write!(text, ", window \"{window}\"");
    }

    let _ = write!(text, "\n{}", tree.text.trim_end());

    if tree.truncated {
        let _ = write!(
            text,
            "\n(Only the first {} elements are listed. Take a screenshot if what you need is \
             not here.)",
            tree.elements
        );
    }

    text
}

fn windows_text(windows: &[Window]) -> String {
    if windows.is_empty() {
        return "No windows are on screen.".to_owned();
    }

    let mut text = "Windows, frontmost first:".to_owned();

    for window in windows {
        let _ = write!(text, "\n- {}", window.app);

        if !window.title.is_empty() {
            let _ = write!(text, ": \"{}\"", window.title);
        }

        let _ = write!(
            text,
            " at ({}, {}), {}x{} points",
            window.x, window.y, window.width, window.height
        );
    }

    text
}

/// A screenshot, described by the vision model, with its size for clicking points in it.
async fn screenshot(mac: &Mac, id: &str, focus: Option<&str>) -> ToolResult {
    let Some(describer) = &mac.describer else {
        return ToolResult::failure(
            id,
            "No model here can read screenshots. Use mac_look instead.",
        );
    };
    let shot = match mac
        .session
        .ask(&Request::Screenshot {
            max_side: SCREENSHOT_SIDE,
        })
        .await
    {
        Ok(Reply::Screenshot(shot)) => shot,
        Ok(reply) => return other(id, reply),
        Err(e) => return failed(id, e),
    };

    match describer
        .describe_screen(
            &shot.jpeg,
            (shot.width, shot.height),
            mac.session.goal(),
            focus,
        )
        .await
    {
        Ok(description) => ToolResult::success(
            id,
            format!(
                "Screenshot: {} by {} pixels; points for mac_click and mac_scroll are in these \
                 pixels.\n{description}",
                shot.width, shot.height
            ),
        ),
        Err(e) => ToolResult::failure(
            id,
            format!("The screenshot could not be read ({e}). Use mac_look instead."),
        ),
    }
}

/// The result for a reply the call did not expect: a failure says why.
fn other(id: &str, reply: Reply) -> ToolResult {
    match reply {
        Reply::Failed {
            reason,
            missing: Some(missing),
        } => ToolResult::failure(id, format!("{reason}\n{}", missing_text(missing))),
        Reply::Failed { reason, .. } => ToolResult::failure(id, reason),
        _ => ToolResult::failure(id, "The Mac answered with something unexpected."),
    }
}

fn missing_text(missing: Permission) -> String {
    let name: &'static str = missing.into();
    format!(
        "Thingy on the Mac needs the {name} permission. Ask the user to turn it on for Thingy \
         in System Settings, under Privacy & Security, {name}, then try again."
    )
}

fn failed(id: &str, error: MacError) -> ToolResult {
    match error {
        MacError::Stopped => ToolResult::success(id, STOPPED),
        MacError::Lost(reason) => {
            ToolResult::failure(id, format!("Could not use the user's Mac: {reason}"))
        }
    }
}

#[cfg(test)]
#[path = "../tests/tools_mac.rs"]
mod tests;
