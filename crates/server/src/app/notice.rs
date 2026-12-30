//! Notices for a user's devices and the messages that start a turn.

use crate::{
    protocol::{
        ApprovalDecision, DeviceKind, LiveFrame, LiveSource, Mention, Notice, Platform, Upload,
    },
    routines::wake::Woken,
};
use flashmind::types::{Model, ReasoningLevel};
use iroh::EndpointId;
use uuid::Uuid;

/// A `Notice` addressed to one user's open notification streams.
#[derive(Debug, Clone)]
pub struct UserNotice {
    pub user: String,
    pub notice: Notice,
    /// What the user's computers get instead of `notice`, when it differs.
    pub desktop: Option<Notice>,
    /// Which of the user's devices get it.
    pub to: Reach,
}

/// Which of a user's devices a `UserNotice` goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Everyone,
    /// The computers only, never a phone.
    Desktops,
    /// Only the device with this key, such as one that started a coding-agent session.
    Device(EndpointId),
}

impl Reach {
    pub(super) fn includes(self, id: &EndpointId, kind: &DeviceKind) -> bool {
        match self {
            Self::Everyone => true,
            Self::Desktops => matches!(kind, DeviceKind::Desktop {}),
            Self::Device(device) => device == *id,
        }
    }
}

impl UserNotice {
    /// Tells the user's phones `session_id` changed, or the chat list when empty.
    pub fn changed(user: &str, session_id: &str) -> Self {
        Self {
            user: user.to_owned(),
            notice: Notice {
                title: String::new(),
                body: String::new(),
                session_id: session_id.to_owned(),
                app: None,
                approval: None,
                changed: true,
                group: false,
                waiting: false,
            },
            desktop: None,
            to: Reach::Everyone,
        }
    }

    /// The notice device `id` of `kind` gets; `None` when the notice is not for it.
    pub fn for_device(&self, id: &EndpointId, kind: &DeviceKind) -> Option<&Notice> {
        if !self.to.includes(id, kind) {
            return None;
        }

        Some(match &self.desktop {
            Some(desktop) if matches!(kind, DeviceKind::Desktop {}) => desktop,
            _ => &self.notice,
        })
    }
}

pub struct Message {
    pub session_id: Uuid,
    pub request_id: Uuid,
    pub message: String,
    /// Custom bot id for a new chat or a bot-scoped run; existing bot chats inherit theirs from storage.
    pub bot_id: Option<String>,
    pub cron_id: Option<String>,
    /// A routine's label, empty when it has none. Set for routine runs only.
    pub scheduled: Option<String>,
    /// A routine whose reply always reaches the user; set for the evening digest only.
    pub always_sent: bool,
    /// An event's label when an event woke the agent (see `crate::routines::wake`).
    pub woken: Option<Woken>,
    pub images: Vec<String>,
    /// Other files sent with the message, such as a PDF.
    pub files: Vec<Upload>,
    /// What the user picked in the app's `@` menu.
    pub mentions: Vec<Mention>,
    /// The recording a held reply came as; `message` holds its transcript.
    pub voice: Option<Upload>,
    /// Said aloud in live mode; `message` is what was heard.
    pub spoken: bool,
    /// Set when the run resumes a session that stopped to ask the user.
    pub answer: Option<Answer>,
    /// A one-off model for this run, instead of the user's picked one.
    pub model: Option<Model>,
    /// A thinking level the user fixed for the chat, instead of Auto's pick.
    pub thinking: Option<ReasoningLevel>,
    /// The device the message came from. A computer has no phone to act on.
    pub origin: DeviceKind,
    /// The app the message came from, when it says.
    pub platform: Option<Platform>,
    /// What the app draws under a reply, so the run gets those tools.
    pub draws: Draws,
    /// What live mode's planner already did on the Mac before it handed
    /// the message to the full assistant.
    pub handed: Option<String>,
    /// What the Mac showed when a spoken message was sent, from an app that
    /// keeps element tables: live mode acts on it without reading it first.
    pub screen: Option<crate::protocol::desktop::Tree>,
    /// What the user shows in live mode, for this turn only: it is never
    /// kept, and the turn uses nothing on their screen itself.
    pub sight: Option<Sight>,
    /// Picks up a turn a server restart cut off, from its saved history:
    /// `message` is what that run was started with.
    pub resumed: bool,
    /// Carries outside text, such as the events that started a routine, so the run only reads.
    pub untrusted: bool,
    /// A routine's `message` can repeat text that another person shared, so what the run
    /// keeps for good asks the user.
    pub read_shared: bool,
}

/// What the user shows in live mode: pictures of it, oldest first.
#[derive(Clone)]
pub struct Sight {
    pub source: LiveSource,
    pub frames: Vec<LiveFrame>,
}

impl Message {
    /// Something the user typed, not a routine, event or card answer.
    pub(crate) fn is_prompt(&self) -> bool {
        self.cron_id.is_none()
            && !self.resumed
            && self.scheduled.is_none()
            && self.woken.is_none()
            && self.answer.is_none()
    }

    /// Whether nobody asked for the turn: a routine or an event started it.
    pub(super) fn is_background(&self) -> bool {
        self.cron_id.is_some() || self.woken.is_some()
    }

    /// Said aloud for the fast voice model and the planner to act on. What
    /// the user shows live needs the chat model instead.
    pub(super) fn is_voice_turn(&self) -> bool {
        self.is_spoken() && self.sight.is_none()
    }

    /// A prompt said aloud, live or as a held reply.
    pub(super) fn is_spoken(&self) -> bool {
        self.is_prompt() && (self.spoken || self.voice.is_some())
    }
}

/// What an app draws under a reply; a run only gets tools whose results its app shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Draws {
    /// The `StockChart` and `Cards` components, in an OpenUI block of the reply.
    pub openui: bool,
    /// Source chips: the app shows the web pages a reply used, so the model need not list them.
    pub sources: bool,
    /// Secret cards (`DeviceQuery::Secret`), so the turn may ask for a password with `ask_secret`.
    pub secrets: bool,
    /// Choice cards (`DeviceQuery::Choice`): `ask_user` shows its options as
    /// buttons, rather than asking the model to write them out.
    pub choices: bool,
    /// The server's browser (`WatchBrowser`), so the turn may ask the user to
    /// sign in there.
    pub browser: bool,
    /// `show_route`.
    pub trips: bool,
}

/// The user's answer to the tool call a session stopped on.
#[derive(Debug, Clone)]
pub struct Answer {
    /// The card it is on.
    pub card: String,
    /// The call that the card asked about.
    pub call_id: String,
    pub decision: ApprovalDecision,
    /// With `Allow`, the action also runs without asking for the rest of the chat.
    pub for_session: bool,
}

impl Message {
    /// The run's request id, keyed by the card so answering twice returns the same run.
    pub(crate) fn request(&self) -> String {
        match &self.answer {
            Some(answer) => format!("approval:{}:{}", self.session_id, answer.card),
            None => self.request_id.to_string(),
        }
    }
}
