//! What the app remembers between launches, in `state.json`.

use crate::{
    address::AssistantAddress,
    desktop::{background, privacy::Shield},
};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use thingy_proto::desktop::Access;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    /// Showing a link code. The app does not connect, so the server never
    /// makes an account for this key.
    #[default]
    Unlinked,
    Linked,
    /// The phone removed this computer.
    Revoked,
}

/// What a new notice does while the user is at this Mac and not on a call.
/// Otherwise it is only a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeVoice {
    /// The orb shows a card with Play and Open.
    Ask,
    /// It is read aloud right away.
    Aloud,
    /// Only the notification.
    Off,
}

/// How long a pause in live mode waits before it sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PauseLength {
    /// 0.6 seconds.
    Short,
    /// 1 second.
    #[default]
    Normal,
    /// 1.5 seconds.
    Long,
}

impl From<PauseLength> for std::time::Duration {
    fn from(length: PauseLength) -> Self {
        Self::from_millis(match length {
            PauseLength::Short => 600,
            PauseLength::Normal => 1000,
            PauseLength::Long => 1500,
        })
    }
}

/// The page zoom of every window, in percent, from 70 to 200.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Zoom(u16);

impl Zoom {
    const MIN: u16 = 70;
    const MAX: u16 = 200;

    /// `percent`, brought into range.
    pub fn new(percent: u16) -> Self {
        Self(percent.clamp(Self::MIN, Self::MAX))
    }

    /// In range even when a hand-edited file says otherwise.
    pub fn percent(self) -> u16 {
        self.0.clamp(Self::MIN, Self::MAX)
    }

    /// The webview's zoom factor, 1.0 at 100%.
    pub fn factor(self) -> f64 {
        f64::from(self.percent()) / 100.0
    }
}

impl Default for Zoom {
    fn default() -> Self {
        Self(100)
    }
}

/// Where a command center window was last, in logical pixels: its outer top left
/// corner and its inner size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One open command center window saved for the next launch: its frame and
/// the view it was showing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub frame: WindowFrame,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::center::CenterTarget>,
}

/// Where the avatar is: the centre of the robot in physical screen pixels,
/// none until the user moves it, and whether Hide tucked it into the edge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AvatarSpot {
    #[serde(default)]
    pub at: Option<AvatarPoint>,
    #[serde(default)]
    pub tucked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AvatarPoint {
    pub x: f64,
    pub y: f64,
}

/// A skin's id, as `data-skin` names it: `classic`, `paper` and so on. Each
/// app knows its own skins and draws its default for an id it does not.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SkinId(String);

impl From<String> for SkinId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl AsRef<str> for SkinId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Everything shows in the windows, or only what a chat needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    #[default]
    Simple,
    Full,
}

/// How a long reply reads: all of it by scrolling, or one section at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reading {
    #[default]
    Scroll,
    Pages,
}

/// The main window's sidebar width in logical pixels, from 180 to 420.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SideWidth(u16);

impl SideWidth {
    const MIN: u16 = 180;
    const MAX: u16 = 420;

    /// `pixels`, brought into range.
    pub fn new(pixels: u16) -> Self {
        Self(pixels.clamp(Self::MIN, Self::MAX))
    }

    /// In range even when a hand-edited file says otherwise.
    pub fn pixels(self) -> u16 {
        self.0.clamp(Self::MIN, Self::MAX)
    }
}

impl Default for SideWidth {
    fn default() -> Self {
        Self(224)
    }
}

/// How the windows look: each part is none until the user picks it, so
/// the web pages can hand over what they kept before it was saved here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    #[serde(default)]
    pub skin: Option<SkinId>,
    /// The skins `system` switches between.
    #[serde(default)]
    pub light_skin: Option<SkinId>,
    #[serde(default)]
    pub dark_skin: Option<SkinId>,
    #[serde(default, deserialize_with = "known_or_none")]
    pub detail: Option<Detail>,
    #[serde(default, deserialize_with = "known_or_none")]
    pub reading: Option<Reading>,
    #[serde(default)]
    pub side_width: Option<SideWidth>,
}

impl Appearance {
    /// Takes the parts `change` sets, and keeps the rest.
    pub fn apply(&mut self, change: Appearance) {
        if change.skin.is_some() {
            self.skin = change.skin;
        }
        if change.light_skin.is_some() {
            self.light_skin = change.light_skin;
        }
        if change.dark_skin.is_some() {
            self.dark_skin = change.dark_skin;
        }
        if change.detail.is_some() {
            self.detail = change.detail;
        }
        if change.reading.is_some() {
            self.reading = change.reading;
        }
        if change.side_width.is_some() {
            self.side_width = change.side_width;
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub link: LinkState,
    /// The chat the bar shows when it opens.
    #[serde(default)]
    pub session: Option<String>,
    /// The Voice notes switch from before `notice_voice`, still written so
    /// an older app reads a matching value.
    #[serde(default = "on")]
    pub voice_notes: bool,
    /// What a new notice does while the user is here and not on a call.
    /// Set only once the user picks one in Settings.
    #[serde(default)]
    pub notice_voice: Option<NoticeVoice>,
    /// In live mode a pause sends; otherwise only saying "send" does.
    #[serde(default = "on")]
    pub send_on_pause: bool,
    /// How long that pause is.
    #[serde(default)]
    pub pause_length: PauseLength,
    /// Live mode reads Thingy's replies aloud. Off, a reply shows as a line
    /// by the avatar and in the bar.
    #[serde(default)]
    pub speak_replies: bool,
    /// Live mode plays short, quiet sounds when it is ready, takes a
    /// request, is done, stops or fails.
    #[serde(default = "on")]
    pub voice_sounds: bool,
    /// Microphones that sent no sound with voice processing on, which live
    /// mode opens without it.
    #[serde(default)]
    pub mics_without_processing: BTreeSet<DeviceUid>,
    /// Chats live mode talked in, newest last.
    #[serde(default)]
    pub live_chats: Vec<Uuid>,
    /// Signed out of the Thingy server from Settings: the key and `link` stay,
    /// and this Mac makes no server calls until it signs in again.
    #[serde(default)]
    pub signed_out: bool,
    /// Page zoom of every window, ⌘= ⌘- ⌘0.
    #[serde(default)]
    pub zoom: Zoom,
    /// The assistant's address, set on the connect screen or by a
    /// `thingy://assistant` link. None until the user gives one.
    #[serde(default, deserialize_with = "address_or_none")]
    pub assistant: Option<AssistantAddress>,
    /// The old "Let Thingy use this Mac" switch, which allowed both groups
    /// of `mac_access`. Kept as either group being on, for an older app
    /// reading this file.
    #[serde(default = "on")]
    use_mac: bool,
    /// What the assistant may do on this Mac, once the user set it; until
    /// then both groups follow `use_mac`. Read it with `mac_access`.
    #[serde(default)]
    mac_access: Option<Access>,
    /// The privacy shield: apps never captured or read, and whether
    /// secrets are masked before the screen leaves this Mac.
    #[serde(default)]
    pub privacy: Shield,
    /// Work in the background: the user keeps their pointer, keyboard and
    /// front window while the assistant works in another app.
    #[serde(default)]
    pub background: background::Setting,
    /// The main window's last frame, which the next launch opens it at.
    #[serde(default)]
    pub window: Option<WindowFrame>,
    /// Open command center windows (frame and view), restored on startup.
    #[serde(default)]
    pub windows: Vec<SavedWindow>,
    /// Show the assistant on screen: the avatar stays up while the rest of
    /// Thingy is out of sight.
    #[serde(default = "on")]
    pub show_avatar: bool,
    /// Where the avatar was put, and whether it is tucked into the edge.
    #[serde(default)]
    pub avatar: AvatarSpot,
    /// The skin, how much the windows show and the sidebar's width.
    #[serde(default)]
    pub appearance: Appearance,
    /// Whether the user picked a timezone manually in Profile instead of syncing the OS timezone.
    #[serde(default)]
    pub timezone_manual: bool,
    /// Whether this phone's position goes to the assistant.
    #[serde(default)]
    pub location_sharing: LocationSharing,
    /// Whether this phone has asked for the location on its own, which it does once.
    #[serde(default)]
    pub location_asked: bool,
    /// The language this phone writes dictation in; `None` while the server writes it.
    #[serde(default)]
    pub dictation_language: Option<SpeechLanguage>,
}

/// Whether this phone shares its position with the assistant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationSharing {
    #[default]
    Off,
    On,
    /// Off, with the last position still to delete on the server.
    Deleting,
}

fn on() -> bool {
    true
}

/// A saved address that no longer reads is none, so the rest of the file
/// still loads and the app asks for the address again.
fn address_or_none<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AssistantAddress>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.and_then(|text| text.parse().ok()))
}

/// A detail level this app does not know is none, as if never picked.
fn known_or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

impl Saved {
    /// The Voice notes choice. Without one a notice is only a notification.
    pub fn notice_voice(&self) -> NoticeVoice {
        self.notice_voice.unwrap_or(NoticeVoice::Off)
    }

    /// Where the link stands as the rest of the app sees it: a Mac signed
    /// out of the server is unlinked until it signs in, with its key kept.
    pub fn effective_link(&self) -> LinkState {
        if self.signed_out {
            LinkState::Unlinked
        } else {
            self.link
        }
    }

    pub fn set_notice_voice(&mut self, choice: NoticeVoice) {
        self.notice_voice = Some(choice);
        self.voice_notes = choice != NoticeVoice::Off;
    }

    /// What the assistant may do on this Mac. Until the user sets it, both
    /// groups are what the old single switch said.
    pub fn mac_access(&self) -> Access {
        self.mac_access.unwrap_or(Access {
            commands: self.use_mac,
            screen: self.use_mac,
        })
    }

    pub fn set_mac_access(&mut self, access: Access) {
        self.mac_access = Some(access);
        self.use_mac = access.any();
    }
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            link: LinkState::default(),
            session: None,
            voice_notes: true,
            notice_voice: None,
            send_on_pause: true,
            pause_length: PauseLength::default(),
            speak_replies: false,
            voice_sounds: true,
            mics_without_processing: BTreeSet::new(),
            live_chats: Vec::new(),
            signed_out: false,
            zoom: Zoom::default(),
            assistant: None,
            use_mac: true,
            mac_access: None,
            privacy: Shield::default(),
            background: background::Setting::default(),
            window: None,
            windows: Vec::new(),
            show_avatar: true,
            avatar: AvatarSpot::default(),
            appearance: Appearance::default(),
            timezone_manual: false,
            location_sharing: LocationSharing::Off,
            location_asked: false,
            dictation_language: None,
        }
    }
}

/// Where the saved state is kept.
pub struct StateFile {
    path: PathBuf,
}

impl StateFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Saved {
        fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, saved: &Saved) {
        let result = serde_json::to_vec_pretty(saved)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| write(&self.path, &bytes));
        if let Err(e) = result {
            log::warn!("saving {}: {e:#}", self.path.display());
        }
    }
}

/// A language the phone's own speech recognition writes, as Android names it,
/// such as "en-US".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpeechLanguage(String);

/// An audio device as Core Audio names it, the same across launches.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceUid(String);

impl From<String> for DeviceUid {
    fn from(uid: String) -> Self {
        Self(uid)
    }
}

impl std::fmt::Display for DeviceUid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Writes `bytes` to `path` through a temporary file, so a reader never
/// sees half of it.
pub fn write(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".part");
    fs::write(&partial, bytes)?;
    fs::rename(&partial, path)?;
    Ok(())
}

#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;
