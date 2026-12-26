//! Files the user hands Thingy, shown to the model.

use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::ContentPart;
use strum::EnumString;

/// Most characters of a text file shown to the model inline.
const MAX_INLINE: usize = 40_000;

/// Types that are text without a `text/` prefix.
const TEXT_TYPES: &[&str] = &[
    "application/json",
    "application/xml",
    "application/yaml",
    "application/x-yaml",
    "application/toml",
    "application/javascript",
    "application/x-sh",
    "application/sql",
    "application/x-ndjson",
    "application/ld+json",
];

/// A kind of audio file Thingy hears, by its type or its name's extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumString)]
#[strum(ascii_case_insensitive)]
pub enum AudioKind {
    #[strum(
        serialize = "audio/wav",
        serialize = "audio/x-wav",
        serialize = "audio/wave",
        serialize = "audio/vnd.wave",
        serialize = "wav"
    )]
    Wav,
    #[strum(serialize = "audio/mpeg", serialize = "audio/mp3", serialize = "mp3")]
    Mp3,
    #[strum(
        serialize = "audio/mp4",
        serialize = "audio/m4a",
        serialize = "audio/x-m4a",
        serialize = "m4a"
    )]
    M4a,
    #[strum(
        serialize = "audio/ogg",
        serialize = "audio/opus",
        serialize = "ogg",
        serialize = "oga",
        serialize = "opus"
    )]
    Ogg,
    #[strum(serialize = "audio/webm")]
    Webm,
    #[strum(serialize = "audio/aac", serialize = "audio/x-aac", serialize = "aac")]
    Aac,
    #[strum(
        serialize = "audio/flac",
        serialize = "audio/x-flac",
        serialize = "flac"
    )]
    Flac,
}

impl AudioKind {
    /// The type to send a model that hears, or `None` for a kind some of them
    /// refuse: OpenAI's take no AAC or FLAC. Flashmind makes the wire format
    /// from what follows the slash, and OpenAI's refuse `mp4`.
    fn heard_as(self) -> Option<&'static str> {
        match self {
            Self::Wav => Some("audio/wav"),
            Self::Mp3 => Some("audio/mpeg"),
            Self::M4a => Some("audio/m4a"),
            Self::Ogg => Some("audio/ogg"),
            Self::Webm => Some("audio/webm"),
            Self::Aac | Self::Flac => None,
        }
    }

    /// The type to transcribe it as, one of `VOICE_TYPES`.
    pub fn transcribed_as(self) -> &'static str {
        match self {
            Self::Wav => "audio/wav",
            Self::Mp3 => "audio/mpeg",
            Self::M4a => "audio/mp4",
            Self::Ogg => "audio/ogg",
            Self::Webm => "audio/webm",
            Self::Aac => "audio/aac",
            Self::Flac => "audio/flac",
        }
    }
}

/// A file to show the model.
pub struct Handed<'a> {
    pub name: &'a str,
    pub mime: &'a str,
    pub data: &'a [u8],
}

impl Handed<'_> {
    /// The kind of audio it is, when it is audio.
    pub fn audio(&self) -> Option<AudioKind> {
        let mime = self.mime.split(';').next().unwrap_or("").trim();

        if !mime.is_empty() && mime != "application/octet-stream" {
            return mime.parse().ok();
        }

        self.name.rsplit_once('.')?.1.parse().ok()
    }

    /// The file as text, when it is text.
    fn text(&self) -> Option<&str> {
        let mime = self.mime.split(';').next().unwrap_or("").trim();
        let texty = mime.starts_with("text/")
            || TEXT_TYPES.contains(&mime)
            || mime.ends_with("+json")
            || mime.ends_with("+xml");
        // Browsers give an empty or generic type for many text files, so a
        // file that decodes cleanly counts too.
        let unknown = mime.is_empty() || mime == "application/octet-stream";
        let text = std::str::from_utf8(self.data).ok()?;
        (texty || (unknown && !text.contains('\0'))).then_some(text)
    }
}

/// What the model reads of `file`.
pub fn describe(file: &Handed<'_>) -> String {
    let body = match file.text() {
        Some(text) if text.chars().count() <= MAX_INLINE => text.to_owned(),
        Some(text) => {
            let shown: String = text.chars().take(MAX_INLINE).collect();
            format!("{shown}\n[Cut here.]")
        }
        None => "[Its contents cannot be read here.]".to_owned(),
    };
    tagged(file, &body)
}

/// What the model reads of the audio `file` it does not hear, or no longer
/// does: the words `said` in it.
pub fn transcript(file: &Handed<'_>, said: Option<&str>) -> String {
    let body = match said {
        Some(said) => format!("[Audio. A transcript of it:]\n{said}"),
        None => "[Audio that could not be transcribed.]".to_owned(),
    };
    tagged(file, &body)
}

fn tagged(file: &Handed<'_>, body: &str) -> String {
    format!(
        "<file name=\"{}\" type=\"{}\" size=\"{}\">\n{body}\n</file>",
        attribute(file.name),
        attribute(file.mime),
        size(file.data.len())
    )
}

/// `file` as audio for a model that hears, or `None` when it has to be
/// transcribed or is no audio.
pub fn heard(file: &Handed<'_>) -> Option<ContentPart> {
    let media_type = file.audio()?.heard_as()?;
    Some(ContentPart::Audio {
        media_type: media_type.to_owned(),
        filename: file.name.to_owned(),
        data: STANDARD.encode(file.data),
    })
}

/// What names the audio that follows it: only the audio itself is sent.
pub fn audio_label(name: &str) -> ContentPart {
    ContentPart::Text {
        text: format!("Audio file \"{}\":", attribute(name)),
    }
}

/// Whether `part` is one of the files `parts` makes.
pub fn is_file(part: &ContentPart) -> bool {
    matches!(part, ContentPart::Text { text } if text.starts_with("<file name=\""))
}

fn attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// `bytes` for reading, such as "240 KB".
fn size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

#[cfg(test)]
#[path = "../tests/agent_attachments.rs"]
mod tests;
