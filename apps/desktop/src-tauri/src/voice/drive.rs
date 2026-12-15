//! Voice drive: hold Control+Space anywhere to talk, let go to send. The
//! words go to a Drive chat on the server without the bar opening, and the
//! orb, beside the pointer, shows the listening ring, the words, the steps,
//! any approval and the reply.
//!
//! While the key is held, each stretch of settled words is checked on the
//! server (`CheckUtterance`): when they are likely meant for Thingy and
//! already a whole request, the turn starts then, so Thingy acts while the
//! user is still talking. On letting go, the same words let it go on; more
//! or other words stop it and send the full request as a correction. When
//! the check is unsure or fails, the turn waits for the key as before. Tapping the key twice starts or ends live
//! mode, which listens and answers out loud until it ends.
//!
//! The key is a system hotkey (the global shortcut plugin), so the app in
//! front never sees it. macOS uses Control+Space to switch input sources
//! when there are several; then the key is Option+Space instead.

use super::{LIVE_ENABLED, Voice, session::Start};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};
use thingy_live::{Input, Leaving, Phase};
use thingy_proto::{CancelRun, CheckUtterance, RenameSession, UtteranceCheck};
use tokio::time::sleep;
use uuid::Uuid;

/// Longest press that is a tap rather than a hold.
pub const TAP: Duration = Duration::from_millis(250);
/// Longest time from a tap to the next press for the two to be a double tap.
pub const DOUBLE: Duration = Duration::from_millis(400);
/// How long the Drive chat stays the one follow-ups go to.
pub const IDLE: Duration = Duration::from_secs(10 * 60);
/// What a new Drive chat is called.
pub const TITLE: &str = "Drive";

/// How likely the words must be meant for Thingy, and a whole request, for
/// the turn to start before the key is let go.
pub const EARLY_SURE: f64 = 0.75;
/// Fewest words worth checking.
pub const EARLY_WORDS: usize = 2;
/// How long a correction waits for the stopped early turn to let go of
/// the chat, checking every `FREE_EVERY`.
const FREE_WAIT: Duration = Duration::from_secs(3);
const FREE_EVERY: Duration = Duration::from_millis(150);

/// Whether a check says the turn can start now.
pub fn starts_early(check: &UtteranceCheck) -> bool {
    check.addressed >= EARLY_SURE && check.complete >= EARLY_SURE
}

/// What letting go does to a turn started early from `early`, now that
/// the whole of what was said is `full`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finish {
    /// The same request: the turn goes on.
    Same,
    /// More or other words: the turn stops, and this goes instead.
    Correction(String),
}

impl Finish {
    pub fn of(early: &str, full: &str) -> Self {
        let words = |text: &str| -> Vec<String> {
            text.split(|c: char| !c.is_alphanumeric() && c != '\'')
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase)
                .collect()
        };

        if words(early) == words(full) {
            Self::Same
        } else {
            Self::Correction(format!(
                "The user finished speaking; full request: {}",
                full.trim()
            ))
        }
    }
}

/// What a press of the key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// The key is still down, as a repeat says.
    Nothing,
    /// Listen while it is held.
    Talk,
    /// The second press of a double tap: start or end live mode.
    ToggleLive,
}

/// What letting go of the key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// A release whose press was the second of a double tap, or none.
    Nothing,
    /// Send what was said.
    Send,
    /// Let go at once: nothing meant to be said.
    Tap,
}

/// Tells holds from taps and double taps.
#[derive(Debug, Default)]
pub struct Keys {
    down_at: Option<Instant>,
    tapped_at: Option<Instant>,
}

impl Keys {
    pub fn press(&mut self, now: Instant) -> Press {
        if self.down_at.is_some() {
            return Press::Nothing;
        }

        let double = self
            .tapped_at
            .take()
            .is_some_and(|tapped| now.saturating_duration_since(tapped) <= DOUBLE);
        if double {
            return Press::ToggleLive;
        }

        self.down_at = Some(now);
        Press::Talk
    }

    pub fn release(&mut self, now: Instant) -> Release {
        let Some(down) = self.down_at.take() else {
            return Release::Nothing;
        };

        if now.saturating_duration_since(down) <= TAP {
            self.tapped_at = Some(now);
            Release::Tap
        } else {
            Release::Send
        }
    }
}

/// The chat a drive turn goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveChat {
    /// The Drive chat used within `IDLE`, for follow-ups.
    Same(Uuid),
    /// A new one, named `TITLE` once its first turn starts.
    New(Uuid),
}

impl DriveChat {
    /// The chat to use at `now`, given the last one and when it was used.
    pub fn at(last: Option<(Uuid, Instant)>, now: Instant) -> Self {
        match last {
            Some((chat, used)) if now.saturating_duration_since(used) < IDLE => Self::Same(chat),
            _ => Self::New(Uuid::new_v4()),
        }
    }

    pub fn id(self) -> Uuid {
        match self {
            Self::Same(id) | Self::New(id) => id,
        }
    }
}

/// The key that drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    ControlSpace,
    OptionSpace,
}

impl Hotkey {
    /// Control+Space, unless macOS switches input sources with it.
    pub fn pick(control_space_taken: bool) -> Self {
        if control_space_taken {
            Self::OptionSpace
        } else {
            Self::ControlSpace
        }
    }

    /// As the global shortcut plugin reads it.
    pub fn shortcut(self) -> &'static str {
        match self {
            Self::ControlSpace => "Control+Space",
            Self::OptionSpace => "Alt+Space",
        }
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ControlSpace => "Control+Space",
            Self::OptionSpace => "Option+Space",
        })
    }
}

/// macOS's "Select the previous input source" shortcut, as its settings
/// keep it. `None` fields were not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SymbolicKey {
    pub enabled: Option<bool>,
    pub key_code: Option<i64>,
    pub modifiers: Option<i64>,
}

/// The Space key's code.
const SPACE: i64 = 49;
/// The Control modifier's flag in those settings.
const CONTROL: i64 = 1 << 18;

/// Whether Control+Space switches input sources: the shortcut is on (it is
/// unless the settings say otherwise) and bound to Control+Space, and there
/// is more than one input source to switch between.
pub fn control_space_switches(key: Option<SymbolicKey>, input_sources: usize) -> bool {
    if input_sources < 2 {
        return false;
    }

    let key = key.unwrap_or_default();
    key.enabled.unwrap_or(true)
        && key.key_code.unwrap_or(SPACE) == SPACE
        && key.modifiers.unwrap_or(CONTROL) == CONTROL
}

impl Voice {
    /// The drive key went down (`pressed`) or came up.
    pub fn on_drive_key(self: &Arc<Self>, pressed: bool) {
        if !(LIVE_ENABLED && self.thingy.linked()) {
            return;
        }

        let now = Instant::now();

        if pressed {
            let press = self.state().drive_keys.press(now);

            match press {
                Press::Nothing => {}
                Press::Talk => self.drive_talk(),
                Press::ToggleLive => self.drive_toggle_live(),
            }
        } else {
            let release = self.state().drive_keys.release(now);

            match release {
                Release::Nothing => {}
                Release::Send => self.release(),
                Release::Tap => self.drive_tap(),
            }
        }
    }

    /// Listens while the key is held: in the live session there is, or in
    /// a new one on the Drive chat.
    fn drive_talk(self: &Arc<Self>) {
        let running = self.state().live.as_ref().map(|s| (s.id, s.note));

        match running {
            Some((_, false)) => return self.input_now(Input::HoldStart),
            // A voice note being read gives way.
            Some((id, true)) => self.leave(id, None, Leaving::Asked),
            None => {}
        }

        let chat = self.drive_chat();
        self.start(Start::Drive { hold: true }, Some(chat));
    }

    /// The key was let go at once. A drive that never sent anything ends
    /// quietly, so a tap leaves nothing on screen; otherwise the hold is
    /// dropped.
    fn drive_tap(self: &Arc<Self>) {
        let unused = self
            .state()
            .live
            .as_ref()
            .filter(|s| s.drive && s.reply == 0)
            .map(|s| s.id);

        match unused {
            Some(id) => self.leave(id, None, Leaving::Asked),
            None => self.input_now(Input::HoldCancel),
        }
    }

    /// Two taps: end live mode when it runs, else start it on the Drive
    /// chat, ending a push-to-talk drive first.
    fn drive_toggle_live(self: &Arc<Self>) {
        let running = self
            .state()
            .live
            .as_ref()
            .map(|s| (s.id, !s.note && !s.live.hold_only()));

        match running {
            Some((_, true)) => return self.leave_live(),
            Some((id, false)) => self.leave(id, None, Leaving::Asked),
            None => {}
        }

        let chat = self.drive_chat();
        self.start(Start::Drive { hold: false }, Some(chat));
    }

    /// New words while a drive's key is held: checks them, once at a time,
    /// and starts the turn when they are a whole request meant for Thingy.
    pub(super) fn check_early(self: &Arc<Self>, id: u64) {
        let text = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| {
                s.id == id
                    && s.drive
                    && s.live.hold_only()
                    && s.live.phase() == Phase::Holding
                    && s.early.is_none()
                    && !s.checking
            }) else {
                return;
            };
            let text = s.live.text();

            if text.split_whitespace().count() < EARLY_WORDS {
                return;
            }

            s.checking = true;
            text
        };
        let me = self.clone();
        let task = tauri::async_runtime::spawn(async move {
            let check = me.thingy.call(CheckUtterance { text: text.clone() }).await;
            let start = match &check {
                Ok(check) => starts_early(check),
                Err(e) => {
                    log::debug!("checking the words so far: {e}");
                    false
                }
            };
            let (go, unsure) = {
                let mut state = me.state();
                let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                    return;
                };
                // A server that cannot tell (no Jev, or an older one) is not
                // asked again in this session.
                let unsure = match &check {
                    Ok(check) => check.addressed == 0.0 && check.complete == 0.0,
                    Err(_) => true,
                };
                s.checking = unsure;
                let go = start
                    && s.live.phase() == Phase::Holding
                    && s.early.is_none()
                    && s.live.text() == text;

                if go {
                    s.early = Some(text.clone());
                }

                (go, unsure)
            };

            if go {
                log::info!("live {id}: starting the turn before the key is let go");
                me.send(id, text, false);
            } else if !unsure {
                // Words that came during the check get theirs.
                me.check_early(id);
            }
        });

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.tasks.push(task.inner().abort_handle());
        }
    }

    /// What live mode sends. A drive turn that started early goes on when
    /// the words are the same, and is corrected when they are not.
    pub(super) fn send_or_finish(self: &Arc<Self>, id: u64, text: String, new_chat: bool) {
        let early = {
            let mut state = self.state();
            state
                .live
                .as_mut()
                .filter(|s| s.id == id)
                .and_then(|s| s.early.take().map(|early| (early, s.early_end.take())))
        };
        let Some((early, ended)) = early else {
            return self.send(id, text, new_chat);
        };

        match Finish::of(&early, &text) {
            Finish::Same => {
                // The reply may have started aloud while the key was held,
                // which live mode, holding then, did not hear.
                let spoken = self.state().live.as_ref().is_some_and(|s| {
                    s.id == id && (s.playing.is_some() || !s.last_reply.is_empty())
                });
                if spoken {
                    self.input(id, Input::ReplyReady);
                }

                if let Some(ended) = ended {
                    self.ended_as(id, ended);
                }
            }
            Finish::Correction(correction) => self.correct(id, correction),
        }
    }

    /// The hold ended without sending, such as on another key: a turn
    /// started early from it stops too.
    pub(super) fn drop_early(self: &Arc<Self>, id: u64) {
        let stopping = {
            let mut state = self.state();
            let Some(s) = state
                .live
                .as_mut()
                .filter(|s| s.id == id && s.early.is_some())
            else {
                return;
            };
            s.early = None;
            s.early_end = None;
            s.hush();
            s.reader.stop();
            let run = if s.run_done { None } else { s.run.take() };
            s.run_done = true;
            run
        };

        if let Some(run) = stopping {
            let thingy = self.thingy.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = thingy.call(CancelRun { id: run }).await {
                    log::warn!("stopping an early drive turn: {e}");
                }
            });
        }
    }

    /// Stops the early turn and sends `correction` in the same chat once
    /// the chat is free.
    fn correct(self: &Arc<Self>, id: u64, correction: String) {
        let stopping = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            s.hush();
            s.reader.stop();
            let run = if s.run_done { None } else { s.run.take() };
            s.run_done = true;
            (s.chat, run)
        };
        let me = self.clone();
        let task = tauri::async_runtime::spawn(async move {
            let (chat, run) = stopping;

            if let Some(run) = run
                && let Err(e) = me.thingy.call(CancelRun { id: run }).await
            {
                log::warn!("stopping an early drive turn: {e}");
            }

            if let Some(chat) = chat {
                let started = Instant::now();

                while started.elapsed() < FREE_WAIT {
                    match me.thingy.active_run(&chat.to_string()).await {
                        Ok(Some(_)) => sleep(FREE_EVERY).await,
                        _ => break,
                    }
                }
            }

            me.send(id, correction, false);
        });

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.tasks.push(task.inner().abort_handle());
        }
    }

    /// The Drive chat to use now, keeping whether it is new for its name.
    fn drive_chat(&self) -> Uuid {
        let mut state = self.state();
        let chat = DriveChat::at(state.drive_chat, Instant::now());
        state.drive_new = matches!(chat, DriveChat::New(_)).then_some(chat.id());
        state.drive_chat = Some((chat.id(), Instant::now()));
        chat.id()
    }

    /// A drive used `chat` just now; a new one gets its name once.
    pub(super) fn drive_used(&self, chat: Uuid) {
        let name = {
            let mut state = self.state();
            state.drive_chat = Some((chat, Instant::now()));
            state.drive_new.take_if(|new| *new == chat)
        };

        let Some(chat) = name else {
            return;
        };
        let thingy = self.thingy.clone();
        tauri::async_runtime::spawn(async move {
            let rename = RenameSession {
                id: chat.to_string(),
                title: TITLE.to_owned(),
            };

            if let Err(e) = thingy.call(rename).await {
                log::debug!("naming the Drive chat: {e}");
            }
        });
    }
}

/// Registers the drive key, telling `voice` when it goes down and up.
/// Returns the key it got, or `None` when neither could be registered.
#[cfg(target_os = "macos")]
pub fn install(app: &tauri::AppHandle) -> Option<Hotkey> {
    use tauri::Manager;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _, event| {
            if let Some(voice) = app.try_state::<Arc<Voice>>() {
                voice.on_drive_key(event.state == ShortcutState::Pressed);
            }
        })
        .build();

    if let Err(e) = app.plugin(plugin) {
        log::warn!("the drive key is unavailable: {e}");
        return None;
    }

    let first = Hotkey::pick(settings::control_space_taken());
    let keys = [first, Hotkey::OptionSpace];

    for key in keys
        .into_iter()
        .take(if first == Hotkey::OptionSpace { 1 } else { 2 })
    {
        match app.global_shortcut().register(key.shortcut()) {
            Ok(()) => {
                log::info!("drive with {key}");
                return Some(key);
            }
            Err(e) => log::warn!("could not register {key}: {e}"),
        }
    }

    None
}

#[cfg(target_os = "macos")]
mod settings {
    //! Reads macOS's keyboard settings for the input source shortcut.

    use super::{SymbolicKey, control_space_switches};
    use objc2::{rc::Retained, runtime::AnyObject};
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUserDefaults};

    /// "Select the previous input source" in the symbolic hotkeys.
    const PREVIOUS_SOURCE: &str = "60";

    /// Whether macOS switches input sources with Control+Space here.
    pub fn control_space_taken() -> bool {
        let taken = control_space_switches(previous_source(), input_sources());

        if taken {
            log::info!(
                "macOS switches input sources with Control+Space; driving with Option+Space"
            );
        }

        taken
    }

    fn domain(name: &str) -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
        NSUserDefaults::standardUserDefaults().persistentDomainForName(&NSString::from_str(name))
    }

    fn get(dict: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<Retained<AnyObject>> {
        dict.objectForKey(&NSString::from_str(key))
    }

    fn as_dict(value: Retained<AnyObject>) -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
        value
            .downcast::<NSDictionary>()
            .ok()
            // SAFETY: property lists key their dictionaries by strings.
            .map(|dict| unsafe { Retained::cast_unchecked(dict) })
    }

    fn as_array(value: Retained<AnyObject>) -> Option<Retained<NSArray<AnyObject>>> {
        value.downcast::<NSArray>().ok()
    }

    fn number(value: Option<Retained<AnyObject>>) -> Option<i64> {
        value
            .and_then(|v| v.downcast::<NSNumber>().ok())
            .map(|n| n.as_i64())
    }

    fn previous_source() -> Option<SymbolicKey> {
        let keys = domain("com.apple.symbolichotkeys")
            .and_then(|d| get(&d, "AppleSymbolicHotKeys"))
            .and_then(as_dict)?;
        let entry = get(&keys, PREVIOUS_SOURCE).and_then(as_dict)?;
        let parameters = get(&entry, "value")
            .and_then(as_dict)
            .and_then(|value| get(&value, "parameters"))
            .and_then(as_array);
        let parameter = |i: usize| {
            parameters
                .as_ref()
                .filter(|p| p.count() > i)
                .and_then(|p| number(Some(p.objectAtIndex(i))))
        };
        Some(SymbolicKey {
            enabled: number(get(&entry, "enabled")).map(|n| n != 0),
            key_code: parameter(1),
            modifiers: parameter(2),
        })
    }

    /// Keyboard layouts and input methods turned on.
    fn input_sources() -> usize {
        let Some(sources) = domain("com.apple.HIToolbox")
            .and_then(|d| get(&d, "AppleEnabledInputSources"))
            .and_then(as_array)
        else {
            return 1;
        };

        sources
            .iter()
            .filter_map(as_dict)
            .filter(|source| {
                get(source, "InputSourceKind")
                    .and_then(|kind| kind.downcast::<NSString>().ok())
                    .is_some_and(|kind| {
                        let kind = kind.to_string();
                        kind == "Keyboard Layout" || kind == "Input Mode"
                    })
            })
            .count()
    }
}

#[cfg(test)]
#[path = "../tests/voice_drive.rs"]
mod tests;
