//! Files, images and voice sent with a message.

use crate::{Dictate, Duplex, LiveTalk, Transcribe, TranscribeMeeting};
use uuid::Uuid;

/// The MIME type of a media file `GetAgentFile` reads, by the extension of
/// `path`, any case; `None` for any other file.
pub fn media_mime(path: &str) -> Option<&'static str> {
    let name = path.rsplit(['/', '\\']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;

    if stem.is_empty() {
        return None;
    }

    Some(match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "obj" => "model/obj",
        "stl" => "model/stl",
        "pdf" => "application/pdf",
        _ => return None,
    })
}

/// A short name for an image's bytes, the same on the node and the server.
pub fn image_key(data: &[u8]) -> String {
    blake3::hash(data).to_hex()[..16].to_owned()
}

/// The longest text `Say` speaks.
pub const MAX_SAY_CHARS: usize = 600;

impl Duplex for Transcribe {
    type Up = serde_bytes::ByteBuf;
}

impl Duplex for Dictate {
    type Up = serde_bytes::ByteBuf;
}

impl Duplex for TranscribeMeeting {
    type Up = serde_bytes::ByteBuf;
}

/// The most sound one `TranscribeMeeting` may carry: over eight hours of
/// both tracks as the app records them.
pub const MAX_MEETING_BYTES: usize = 256 * 1024 * 1024;
/// The most text one `MeetingSoFar` may carry.
pub const MAX_MEETING_CHARS: usize = 512 * 1024;

ffi_structs! {
    /// What one person said in a meeting before another spoke.
    #[derive(Eq)]
    pub struct MeetingLine {
        /// 0 is the user; the others count from 1 as they first speak.
        pub speaker: u32,
        /// When it began, from the start of the recording.
        pub start_ms: u64,
        pub text: String,
    }

    /// What a speaker of a meeting is likely called, from what was said.
    #[derive(Eq)]
    pub struct MeetingName {
        pub speaker: u32,
        pub name: String,
    }
}

ffi_enum! {
    /// How `TranscribeMeeting` goes.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum MeetingHeard {
        0 Working {}
        1 Done { lines: Vec<MeetingLine>, names: Vec<MeetingName> }
        2 Unavailable {}
    }
}

impl Duplex for LiveTalk {
    type Up = serde_bytes::ByteBuf;
}

/// What hears and answers the user in live mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveEngine {
    /// ElevenLabs hears the words, the server's model answers and drives
    /// the Mac line by line (`Dictate`, then `Chat`).
    ElevenLabs,
    /// One OpenAI Realtime model hears and answers, in text, and drives the
    /// Mac through tools (`LiveTalk`).
    OpenaiRealtime,
    /// An engine this app does not know.
    #[serde(other)]
    Unknown,
}

/// The most frames one `ChatLive` carries.
pub const MAX_LIVE_FRAMES: usize = 4;

/// What the user shows in live mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveSource {
    /// The screen of the device they ask from.
    Screen,
    /// The device's camera.
    Camera,
    /// Something a later app shows that this server does not know.
    #[serde(other)]
    Unknown,
}

/// The only rate `Transcribe` takes.
pub const TRANSCRIBE_RATE: u32 = 16_000;

/// The most audio one `Transcribe` may carry: five minutes at `TRANSCRIBE_RATE`.
pub const MAX_TRANSCRIBE_BYTES: usize = 5 * 60 * 16_000 * 2;

ffi_enum! {
    /// What `Transcribe` heard: each `Delta` adds `text` to the words so
    /// far, and `Done` gives the whole text once the audio ended.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Transcription {
        0 Delta { text: String }
        1 Done { text: String }
        2 Unavailable {}
    }
}

ffi_structs! {
    /// A live engine the server offers, and whether it is set up there.
    pub struct LiveEngineInfo {
        pub engine: LiveEngine,
        /// The name Settings shows.
        pub name: String,
        /// The server has what it needs, such as its key.
        pub configured: bool,
        /// What is missing, when it is not, such as "Needs an OpenAI key on the server".
        pub hint: String,
    }
}

ffi_enum! {
    /// What a `LiveTalk` session says. `Heard` is what the user said, once
    /// settled. `Text` adds to the reply. `Step` and `StepDone` are a step
    /// on the Mac. `Interrupted` says the user talked over the reply, which
    /// stops. `ReplyDone` ends a reply; the session keeps listening.
    /// `Unavailable` alone says the server cannot run the engine.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum LiveTalkEvent {
        0 Heard { text: String }
        1 Text { delta: String }
        2 Step { id: String, description: String }
        3 StepDone { id: String, success: bool }
        4 Interrupted {}
        5 ReplyDone {}
        6 Unavailable {}
        7 Failed { message: String }
    }
}

ffi_enum! {
    /// What `Dictate` heard. `Words` adds settled `text` to the words so far
    /// and drops the last `Partial`; `Partial` is the words after them that
    /// may still change, replacing the last one, starting with a space when
    /// it follows words, and empty when none are left. `Done` gives the
    /// whole settled text once the audio ended.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Dictation {
        0 Words { text: String }
        1 Partial { text: String }
        2 Done { text: String }
        3 Unavailable {}
    }
}

/// The most a `Chat`'s `voice` may hold: a minute of 16 kHz mono WAV, with
/// room to spare.
pub const MAX_VOICE: usize = 3 * 1024 * 1024;

/// The audio types a `Chat`'s `voice` may be.
pub const VOICE_TYPES: &[&str] = &[
    "audio/wav",
    "audio/x-wav",
    "audio/mpeg",
    "audio/mp4",
    "audio/m4a",
    "audio/aac",
    "audio/ogg",
    "audio/webm",
    "audio/flac",
];

ffi_structs! {
    /// What `CheckUtterance` makes of words said so far: how likely they
    /// are addressed to Thingy, and how likely they are a whole request
    /// already, each from 0 to 1.
    pub struct UtteranceCheck {
        pub addressed: f64,
        pub complete: f64,
    }

    /// A notice read out: the words spoken and the audio, an MP3.
    pub struct VoiceNote {
        pub text: String,
        pub audio: Upload,
    }
}

/// The most a message's `files` may hold in all, so the request stays
/// under a frame.
pub const MAX_UPLOAD: usize = 5 * 1024 * 1024;

ffi_structs! {
    /// A file sent with a message, such as a PDF or a spreadsheet.
    #[derive(Eq)]
    pub struct Upload {
        pub name: String,
        pub mime: String,
        #[serde(with = "serde_bytes")]
        pub data: Vec<u8>,
    }

    /// One picture of what the user shows in live mode.
    #[derive(Eq)]
    pub struct LiveFrame {
        #[serde(with = "serde_bytes")]
        pub jpeg: Vec<u8>,
        /// How long before the question it stopped showing: 0 for what
        /// shows now.
        pub age_ms: u32,
    }

    /// A file someone sent with a message, kept on the server as long as its
    /// chat. Read its bytes with `GetFile`.
    pub struct FileRef {
        pub id: String,
        pub name: String,
        pub mime: String,
        pub size: u64,
    }

    /// The files one message carried, in the order they were sent.
    pub struct SentFiles {
        /// The `HistoryEntry::User` `timestamp`.
        pub message: i64,
        pub files: Vec<FileRef>,
    }

    /// A picture someone sent, kept on the server as long as its chat. Read its
    /// bytes with `GetFile`.
    pub struct ImageRef {
        pub id: String,
        pub mime: String,
        pub width: u32,
        pub height: u32,
    }

    /// The pictures one message carried, in the order they were sent.
    pub struct SentImages {
        /// The `HistoryEntry::User` `timestamp` in a session, the `GroupMessage`
        /// `seq` in a group.
        pub message: i64,
        pub images: Vec<ImageRef>,
    }

    /// Normalized 0..=1000 bounding box for pixel-locked or cropped image edits.
    #[derive(Eq)]
    pub struct ImageEditBox {
        pub ymin: u16,
        pub xmin: u16,
        pub ymax: u16,
        pub xmax: u16,
    }

    /// Normalized 0..=2000 expansion margins (in thousandths of base width/height) for outpainting.
    #[derive(Eq)]
    pub struct ImageExpandPadding {
        pub top: u16,
        pub right: u16,
        pub bottom: u16,
        pub left: u16,
    }

    /// Normalized 0..=1000 vertex of a freeform lasso polygon.
    #[derive(Copy, Eq)]
    pub struct ImageEditPoint {
        pub x: u16,
        pub y: u16,
    }

    /// Normalized 0..=1000 closed polygon for pixel-locked freeform lasso image edits.
    #[derive(Eq)]
    pub struct ImageEditPolygon {
        pub points: Vec<ImageEditPoint>,
    }

    /// Why a direct image edit call did not return an edited file.
    #[derive(Eq)]
    pub struct ImageEditFailure {
        pub service: String,
        pub model: String,
        pub refusal: bool,
        pub message: String,
    }

    /// A silent Photo Studio edit kept for a session without adding a chat turn.
    pub struct StudioImageEdit {
        pub id: Uuid,
        pub file: FileRef,
        pub tool_arguments: String,
        pub tool_output: String,
        pub created_at_ms: i64,
    }

    /// Result of `EditImage`: either the saved picture in `file`, or `failure` with no turn saved.
    pub struct EditImageReply {
        pub session_id: Uuid,
        pub file: Option<FileRef>,
        #[serde(default)]
        pub extra_files: Vec<FileRef>,
        pub model: Option<String>,
        pub cost_usd: Option<String>,
        pub failure: Option<ImageEditFailure>,
        #[serde(default)]
        pub input_tokens: Option<u64>,
        #[serde(default)]
        pub output_tokens: Option<u64>,
        #[serde(default)]
        pub total_tokens: Option<u64>,
        #[serde(default)]
        pub edits: Vec<StudioImageEdit>,
    }
}

/// The most of a file one `GetFile` returns, well under a frame.
pub const FILE_PART: u64 = 4 * 1024 * 1024;

wire_structs! {
    /// Part of a sent file.
    pub struct FilePart {
        #[serde(with = "serde_bytes")]
        pub data: Vec<u8>,
        /// The whole file's size, so the caller knows when it has it all.
        pub size: u64,
    }

    /// A compact thumbnail of a kept picture.
    pub struct PictureThumb {
        #[serde(with = "serde_bytes")]
        pub data: Vec<u8>,
        pub mime: String,
    }
}
