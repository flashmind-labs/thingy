//! Bringing up the main window, and sending it to a view, from the tray, a
//! link, a notification or a click on the app's icon.

use super::dock;
use gpui_kit::{Action, AnyWindowHandle, App, Global, Task};
use serde_json::{Value, json};
use std::rc::Rc;
use thingy_desktop_core::center::CenterTarget;

/// Opens the main window, resolving to it once it is open.
pub type OpenMain = Rc<dyn Fn(&mut App) -> Task<anyhow::Result<AnyWindowHandle>>>;

/// The way to open the main window, and the one open, if any.
struct Main {
    open: OpenMain,
    window: Option<AnyWindowHandle>,
}

impl Global for Main {}

pub(super) fn init(cx: &mut App, open: OpenMain) {
    cx.set_global(Main { open, window: None });
    // Closing the window takes the app out of the Dock, as hiding it does.
    cx.on_window_closed(|cx, id| {
        let main = cx.global_mut::<Main>();

        if main.window.is_some_and(|window| window.window_id() == id) {
            main.window = None;
            dock::leave(cx);
        }
    })
    .detach();
}

/// Joins the Dock and brings up the main window, opening it if it is not,
/// then sends it to `target`.
pub(super) fn show(cx: &mut App, target: Option<CenterTarget>) {
    let action = target.and_then(|target| action(cx, &target));
    dock::join(cx);

    if let Some(window) = cx.global::<Main>().window
        && bring_up(cx, window, action.as_ref().map(|a| a.boxed_clone()))
    {
        return;
    }

    let open = cx.global::<Main>().open.clone();
    let opening = open(cx);
    cx.spawn(async move |cx| {
        let window = match opening.await {
            Ok(window) => window,
            Err(e) => {
                log::warn!("opening the main window: {e:#}");
                return;
            }
        };
        cx.update(|cx| {
            cx.global_mut::<Main>().window = Some(window);
            bring_up(cx, window, action);
        });
    })
    .detach();
}

/// Focuses `window` and hands it `action`. False when it is gone.
fn bring_up(cx: &mut App, window: AnyWindowHandle, action: Option<Box<dyn Action>>) -> bool {
    window
        .update(cx, |_, window, cx| {
            window.activate_window();

            if let Some(action) = action {
                window.dispatch_action(action, cx);
            }
        })
        .is_ok()
}

/// The action that sends the main window to `target`, if the shell has it.
fn action(cx: &App, target: &CenterTarget) -> Option<Box<dyn Action>> {
    let (name, data) = action_for(target);

    match cx.build_action(name, data) {
        Ok(action) => Some(action),
        Err(e) => {
            log::warn!("the main window has no {name} yet: {e}");
            None
        }
    }
}

/// The name of the shell's action that opens `target`, and its data.
pub(super) fn action_for(target: &CenterTarget) -> (&'static str, Option<Value>) {
    match target {
        CenterTarget::Chat { session: None } => ("thingy::NewChat", None),
        CenterTarget::Chat {
            session: Some(session),
        } => ("thingy::OpenChat", Some(json!({ "session": session }))),
        CenterTarget::Chats => ("thingy::ShowChats", None),
        CenterTarget::Memories => ("thingy::ShowMemories", None),
        CenterTarget::Routines => ("thingy::ShowRoutines", None),
        CenterTarget::Skills => ("thingy::ShowSkills", None),
        CenterTarget::Apps => ("thingy::ShowApps", None),
        CenterTarget::Settings => ("thingy::OpenSettings", None),
        CenterTarget::Group { id } => ("thingy::OpenGroup", Some(json!({ "id": id }))),
        CenterTarget::Notice { session } => {
            ("thingy::ShowNotices", Some(json!({ "session": session })))
        }
        CenterTarget::Ask { prompt } => ("thingy::Ask", Some(json!({ "prompt": prompt }))),
        CenterTarget::Report => ("thingy::ReportProblem", None),
    }
}
