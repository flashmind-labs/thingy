//! Commands for live mode and the avatar: taps, leaving,
//! the sheet, the avatar's approval and notice cards, and the windows
//! themselves.

use crate::{
    bar,
    desktop::commands::Screen,
    error::{CommandError, DesktopError, Result},
    thingy::{
        Service,
        state::{AvatarPoint, PauseLength},
    },
    voice::{
        NoticeCard, Voice, Waiting,
        avatar::{self, AvatarState, Corner},
        hotkey,
    },
};
use std::sync::Arc;
use tauri::{AppHandle, State};
use thingy_proto::{ListLiveEngines, LiveEngine, LiveEngineInfo};
use uuid::Uuid;

type Live<'a> = State<'a, Arc<Voice>>;

/// The approvals the orb's card shows while live mode is on, oldest first.
#[tauri::command]
pub fn live_approval(voice: Live<'_>) -> Vec<Waiting> {
    voice.waiting()
}

/// A click on the orb's approval card: the bar opens on its chat, where the
/// whole card is.
#[tauri::command]
pub fn open_approval(app: AppHandle, thingy: Service<'_>, session: String) -> Result<()> {
    Uuid::parse_str(&session).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;
    thingy.set_session(Some(session));
    bar::show(&app, Some("open"));
    Ok(())
}

/// The new notice the orb's card offers, for an orb opened after it came.
#[tauri::command]
pub fn notice_card(voice: Live<'_>) -> Option<NoticeCard> {
    voice.notice_card()
}

/// Play on the orb's notice card: it is read aloud as a voice note.
#[tauri::command]
pub fn play_notice(voice: Live<'_>, id: u64) {
    voice.play_card(id);
}

/// Open on the orb's notice card, or a click on it: the bar opens on its
/// chat.
#[tauri::command]
pub fn open_notice(voice: Live<'_>, id: u64) {
    voice.open_card(id);
}

/// × on the orb's notice card.
#[tauri::command]
pub fn dismiss_notice(voice: Live<'_>, id: u64) {
    voice.dismiss_card(id);
}

/// The pointer is on the orb's notice card, which keeps it up, or left it.
#[tauri::command]
pub fn hold_notice(voice: Live<'_>, id: u64, held: bool) {
    voice.hold_card(id, held);
}

/// Puts the avatar's window at `width` by `height` of its page, zoomed,
/// with the robot kept where it is; `tab` while it is tucked into the edge.
/// Returns the window's corner the robot is in.
#[tauri::command]
pub fn fit_avatar(
    app: AppHandle,
    thingy: Service<'_>,
    width: f64,
    height: f64,
    tab: bool,
) -> Result<Corner, CommandError> {
    let zoom = thingy.zoom().factor();
    Ok(avatar::fit(&app, width * zoom, height * zoom, tab)?)
}

/// What the avatar's page needs when it loads.
#[tauri::command]
pub fn avatar_state(app: AppHandle, voice: Live<'_>, screen: Screen<'_>) -> AvatarState {
    avatar::state(&app, screen.goal(), voice.live_view())
}

/// A press on the avatar let go: when it was a click, not a drag, a throw
/// or a catch, it opens the bar, or starts live mode when it was a double
/// click, or acts as a tap in it.
#[tauri::command]
pub fn avatar_talk(app: AppHandle, voice: Live<'_>) -> Result<(), CommandError> {
    if let Some(clicked) = avatar::released(&app)? {
        // A click Thingy posted while using the Mac can land on the robot.
        if voice.is_live() && hotkey::posted_just_now() {
            log::info!("a click by Thingy reached the avatar; live mode goes on");
            return Ok(());
        }

        voice.talk(clicked);
    }

    Ok(())
}

/// The avatar is pressed, which may be a click. When it would be the
/// second of a double click the microphone opens, so the live mode it
/// starts hears from the first word.
#[tauri::command]
pub fn avatar_warm(app: AppHandle, voice: Live<'_>, warm: bool) -> Result<(), CommandError> {
    let second = avatar::pressed(&app)?;

    if warm && second {
        voice.warm_for_click();
    }

    Ok(())
}

/// A frame of a throw: the robot's centre goes to `x`, `y`, in physical
/// pixels; `last` when it has settled there, which keeps the spot. False
/// once it cannot be thrown any more.
#[tauri::command]
pub fn throw_avatar(app: AppHandle, x: f64, y: f64, last: bool) -> Result<bool, CommandError> {
    Ok(avatar::throw_to(&app, AvatarPoint { x, y }, last)?)
}

/// A right click on the avatar opens its menu.
#[tauri::command]
pub fn avatar_menu(app: AppHandle) -> Result<(), CommandError> {
    Ok(avatar::menu(&app)?)
}

/// Tucks the avatar into the screen's edge, or brings it back.
#[tauri::command]
pub fn avatar_tuck(app: AppHandle, tucked: bool) {
    avatar::tuck(&app, tucked);
}

/// Show the assistant on screen, from Settings or the bar.
#[tauri::command]
pub fn set_show_avatar(app: AppHandle, voice: Live<'_>, enabled: bool) {
    avatar::set_shown(&app, enabled, voice.needs_avatar());
}

/// A tap in the live view: interrupts Thingy, or leaves while listening.
#[tauri::command]
pub fn live_tap(voice: Live<'_>) {
    voice.tap();
}

/// The bar's Live button: starts live mode, or leaves it.
#[tauri::command]
pub fn toggle_live(voice: Live<'_>) {
    voice.toggle_live();
}

/// Leaves live mode, keeping what was said as a draft.
#[tauri::command]
pub fn leave_live(voice: Live<'_>) {
    // A key Thingy typed while using the Mac can land in the focused bar;
    // only the user's own typing leaves.
    if hotkey::posted_just_now() {
        log::info!("a key typed by Thingy reached the bar; live mode stays");
        return;
    }

    voice.leave_live();
}

/// The leave button on the avatar's pill. Thingy clicks the screen where
/// things are while it uses the Mac, and the pill sits over the top of
/// other windows, so a click it posted just now is not the user's.
#[tauri::command]
pub fn leave_live_now(voice: Live<'_>) {
    if hotkey::posted_just_now() {
        log::info!("a click by Thingy reached the pill's leave button; live mode stays");
        return;
    }

    log::info!("the pill's leave button was clicked");
    voice.leave_live();
}

/// Esc or Cancel in live mode: cancels a reply being written or read out,
/// or leaves, keeping what was said.
#[tauri::command]
pub fn cancel_live(voice: Live<'_>) {
    voice.cancel();
}

/// Opens or closes the sheet of what to say in live mode; `None` toggles.
#[tauri::command]
pub fn live_sheet(voice: Live<'_>, open: Option<bool>) {
    voice.sheet(open);
}

/// Chats live mode talked in, for the mic in the chat list.
#[tauri::command]
pub fn live_chats(thingy: Service<'_>) -> Vec<String> {
    thingy.live_chats().iter().map(Uuid::to_string).collect()
}

/// How long a pause in live mode waits before it sends.
#[tauri::command]
pub fn set_pause_length(thingy: Service<'_>, voice: Live<'_>, length: PauseLength) {
    thingy.set_pause_length(length);
    voice.set_end_mode();
}

/// The live engines the server offers, configured or not; none from a
/// server that does not say.
#[tauri::command]
pub async fn live_engines(thingy: Service<'_>) -> Result<Vec<LiveEngineInfo>> {
    match thingy.call(ListLiveEngines {}).await {
        Ok(engines) => Ok(engines),
        Err(e) => {
            log::info!("the server lists no live engines: {e}");
            Ok(Vec::new())
        }
    }
}

/// What hears and answers in live mode, from the next time it starts.
#[tauri::command]
pub fn set_live_engine(thingy: Service<'_>, engine: LiveEngine) {
    thingy.set_live_engine(engine);
}

/// Whether live mode reads replies aloud; off, they only show.
#[tauri::command]
pub fn set_speak_replies(thingy: Service<'_>, enabled: bool) {
    thingy.set_speak_replies(enabled);
}

/// Whether live mode plays its short sounds.
#[tauri::command]
pub fn set_voice_sounds(thingy: Service<'_>, voice: Live<'_>, enabled: bool) {
    thingy.set_voice_sounds(enabled);
    voice.show_now();
}

/// Whether a pause sends in live mode, rather than only saying "send".
#[tauri::command]
pub fn set_send_on_pause(thingy: Service<'_>, voice: Live<'_>, enabled: bool) {
    thingy.set_send_on_pause(enabled);
    voice.set_end_mode();
}
