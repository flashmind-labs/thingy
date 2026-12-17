//! The privacy shield: what of the screen never leaves this Mac. Apps the
//! user blocks, password managers by default, and the system's password
//! prompts are left out of screenshots and never read through
//! accessibility. Password fields and text that looks like a secret (API
//! keys, tokens, private keys, card and social security numbers) are blacked
//! out in screenshots and blanked in the text read from the screen.
//!
//! The design and the secret patterns follow Benson's Local Privacy Shield
//! (MIT, see THIRD_PARTY_NOTICES.md).

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    sync::{LazyLock, PoisonError, RwLock},
};

/// Password managers blocked until the user unblocks them.
pub const PRESET: &[&str] = &[
    "1Password",
    "Bitwarden",
    "Dashlane",
    "Enpass",
    "KeePassXC",
    "Keychain Access",
    "LastPass",
    "NordPass",
    "Passwords",
    "Proton Pass",
];

/// Bundle identifiers of preset apps whose names differ by version or
/// language, as `(name, prefixes)`. A prefix matches itself and what
/// follows it after a dot.
const BUNDLES: &[(&str, &[&str])] = &[
    ("1password", &["com.1password", "com.agilebits.onepassword"]),
    ("bitwarden", &["com.bitwarden"]),
    ("keychain access", &["com.apple.keychainaccess"]),
    ("passwords", &["com.apple.passwords"]),
    ("keepassxc", &["org.keepassxc"]),
];

/// The system's password and Touch ID prompts, blocked while the shield
/// is on whatever the list says.
const SYSTEM: &[&str] = &[
    "com.apple.securityagent",
    "com.apple.localauthentication.uiagent",
    "com.apple.coreservicesuiagent",
];

/// Words in a text field's name that make its contents private.
const PRIVATE_FIELDS: &[&str] = &[
    "password",
    "passcode",
    "pin",
    "cvv",
    "cvc",
    "otp",
    "secret",
    "api key",
    "private key",
    "token",
];

/// What stands in for a secret in text.
const SECRET: &str = "[redacted secret]";
const CARD: &str = "[redacted card]";

/// The shield's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shield {
    pub on: bool,
    /// Apps never captured or read, by name or bundle identifier.
    pub blocked: Vec<String>,
}

impl Default for Shield {
    fn default() -> Self {
        Self {
            on: true,
            blocked: PRESET.iter().map(|&name| name.to_owned()).collect(),
        }
    }
}

impl Shield {
    /// Whether the app called `name`, with bundle identifier `bundle`, is
    /// kept out of screenshots and accessibility reads.
    pub fn blocks(&self, name: &str, bundle: &str) -> bool {
        if !self.on {
            return false;
        }

        let name = name.trim().to_lowercase();
        let bundle = bundle.trim().to_lowercase();

        if SYSTEM.iter().any(|prefix| has_prefix(&bundle, prefix)) {
            return true;
        }

        self.blocked.iter().any(|entry| {
            let entry = entry.trim().to_lowercase();

            if entry.is_empty() {
                return false;
            }

            let by_name =
                !name.is_empty() && (name == entry || name.starts_with(&format!("{entry} ")));
            let by_bundle = has_prefix(&bundle, &entry)
                || BUNDLES
                    .iter()
                    .filter(|(known, _)| *known == entry)
                    .flat_map(|(_, prefixes)| prefixes.iter())
                    .any(|prefix| has_prefix(&bundle, prefix));
            by_name || by_bundle
        })
    }

    /// The shield with its list trimmed, without blanks or repeats, in
    /// the order the user added them.
    pub fn tidy(mut self) -> Self {
        let mut seen = Vec::new();
        self.blocked = self
            .blocked
            .into_iter()
            .map(|entry| entry.trim().to_owned())
            .filter(|entry| {
                let key = entry.to_lowercase();
                let new = !entry.is_empty() && !seen.contains(&key);
                seen.push(key);
                new
            })
            .collect();
        self
    }

    /// `text` with secrets blanked out, when the shield is on.
    pub fn redact<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self.on {
            true => redact(text),
            false => Cow::Borrowed(text),
        }
    }
}

/// Whether `bundle` is `prefix` or starts with `prefix` then a dot.
fn has_prefix(bundle: &str, prefix: &str) -> bool {
    !bundle.is_empty()
        && bundle
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The shield the Mac's hands use, set from the settings.
static CURRENT: LazyLock<RwLock<Shield>> = LazyLock::new(|| RwLock::new(Shield::default()));

/// Uses `shield` from now on.
pub fn set(shield: Shield) {
    *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = shield;
}

/// Whether the shield in use blocks the app called `name`, with bundle
/// identifier `bundle`.
pub fn blocked(name: &str, bundle: &str) -> bool {
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .blocks(name, bundle)
}

/// `text` as the shield in use lets it leave this Mac.
pub fn shown(text: &str) -> Cow<'_, str> {
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .redact(text)
}

/// Whether the shield is on.
pub fn on() -> bool {
    CURRENT.read().unwrap_or_else(PoisonError::into_inner).on
}

/// Whether a text field named `name` holds something private, such as a
/// password or a card's security code.
pub fn private_field(role: &str, subrole: Option<&str>, name: &str) -> bool {
    if role == "AXSecureTextField" || subrole == Some("AXSecureTextField") {
        return true;
    }

    let name = name.to_lowercase();
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    matches!(role, "AXTextField" | "AXTextArea")
        && PRIVATE_FIELDS.iter().any(|hint| {
            let hint: Vec<&str> = hint.split(' ').collect();
            words.windows(hint.len()).any(|run| run == hint.as_slice())
        })
}

/// Keys, tokens and numbers by their shape, as one pattern.
static SECRETS: LazyLock<Regex> = LazyLock::new(|| {
    let branches = [
        // A whole PEM private key, or what of it shows.
        r"(?s:-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z))",
        // A URL with a password in it.
        r"(?:postgres|postgresql|mysql|mongodb(?:\+srv)?|redis|amqp|https?)://[^:\s/@]+:[^@\s/]+@",
        // OpenAI, Anthropic, OpenRouter and Stripe keys.
        r"sk-(?:ant-|proj-|live-|test-|or-v1-)?[A-Za-z0-9_\-]{16,}",
        r"(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}",
        r"whsec_[A-Za-z0-9]{16,}",
        // GitHub, GitLab, Hugging Face, npm and PyPI tokens.
        r"gh[pousr]_[A-Za-z0-9]{20,}",
        r"github_pat_[A-Za-z0-9_]{22,}",
        r"glpat-[A-Za-z0-9_\-]{20,}",
        r"hf_[A-Za-z0-9]{20,}",
        r"npm_[A-Za-z0-9]{20,}",
        r"pypi-[A-Za-z0-9_\-]{20,}",
        // Google, Vercel, AWS, Slack, Groq and xAI keys.
        r"AIza[0-9A-Za-z\-_]{25,}",
        r"vck_[A-Za-z0-9_\-]{20,}",
        r#"AWS_SECRET_ACCESS_KEY\s*[:=]\s*['"]?[A-Za-z0-9/+=]{32,}['"]?"#,
        r"(?:AKIA|ASIA)[0-9A-Z]{16}",
        r"xox[baprs]-[0-9A-Za-z\-]{12,}",
        r"gsk_[A-Za-z0-9]{20,}",
        r"xai-[A-Za-z0-9]{20,}",
        // Authorization headers.
        r"(?:Bearer|Basic)\s+[A-Za-z0-9\-_\.\+/=]{16,}",
        // JSON web tokens.
        r"eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
        // US social security numbers.
        r"\b\d{3}-\d{2}-\d{4}\b",
    ];
    Regex::new(&format!("(?:{})", branches.join("|"))).expect("the secret patterns compile")
});

/// What may be a card number: 13 to 16 digits, maybe in groups.
static CARD_LIKE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d(?:[ \-]?\d){12,15}\b").expect("the card pattern compiles"));

/// Whether `text` holds a key, token, private key, social security number
/// or card number.
pub fn contains_secret(text: &str) -> bool {
    SECRETS.is_match(text)
        || CARD_LIKE
            .find_iter(text)
            .any(|found| passes_luhn(found.as_str()))
}

/// `text` with keys, tokens, private keys, social security numbers and
/// card numbers blanked out.
pub fn redact(text: &str) -> Cow<'_, str> {
    let text = SECRETS.replace_all(text, SECRET);

    if !CARD_LIKE
        .find_iter(&text)
        .any(|found| passes_luhn(found.as_str()))
    {
        return text;
    }

    Cow::Owned(
        CARD_LIKE
            .replace_all(&text, |found: &regex::Captures<'_>| {
                let number = &found[0];
                match passes_luhn(number) {
                    true => CARD.to_owned(),
                    false => number.to_owned(),
                }
            })
            .into_owned(),
    )
}

/// Whether `number`'s digits are a card number by the Luhn check. Runs of
/// one or two digits, such as `0000 0000 0000 0000`, are not.
pub fn passes_luhn(number: &str) -> bool {
    let digits: Vec<u32> = number.chars().filter_map(|c| c.to_digit(10)).collect();

    if !(13..=16).contains(&digits.len()) {
        return false;
    }

    let mut kinds = digits.clone();
    kinds.sort_unstable();
    kinds.dedup();

    if kinds.len() <= 2 {
        return false;
    }

    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(at, &digit)| match at % 2 {
            1 if digit * 2 > 9 => digit * 2 - 9,
            1 => digit * 2,
            _ => digit,
        })
        .sum();
    sum.is_multiple_of(10)
}

/// A box in an image's pixels, from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mask {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A rectangle in global screen points, as accessibility gives them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Points {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Pixels a field's mask reaches past its edge.
const FIELD_PAD: f64 = 4.0;

/// The masks over `fields` in a picture of `display` that is `image`
/// pixels wide and high. Fields off the picture have none.
pub fn field_masks(fields: &[Points], display: Points, image: (f64, f64)) -> Vec<Mask> {
    if display.width <= 0.0 || display.height <= 0.0 {
        return Vec::new();
    }

    let (sx, sy) = (image.0 / display.width, image.1 / display.height);
    fields
        .iter()
        .filter_map(|field| {
            clamp(
                Mask {
                    x: (field.x - display.x) * sx - FIELD_PAD,
                    y: (field.y - display.y) * sy - FIELD_PAD,
                    width: field.width * sx + FIELD_PAD * 2.0,
                    height: field.height * sy + FIELD_PAD * 2.0,
                },
                image,
            )
        })
        .collect()
}

/// `mask` cut to the picture, or `None` when none of it is on it.
fn clamp(mask: Mask, (width, height): (f64, f64)) -> Option<Mask> {
    let (x0, y0) = (mask.x.max(0.0), mask.y.max(0.0));
    let (x1, y1) = (
        (mask.x + mask.width).min(width),
        (mask.y + mask.height).min(height),
    );
    (x1 > x0 && y1 > y0).then_some(Mask {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// A line of text read from a picture, with its box as Vision gives it:
/// from 0 to 1 of the picture, from its bottom left corner.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadLine {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl ReadLine {
    fn mid_y(&self) -> f64 {
        self.y + self.height / 2.0
    }
}

/// Pixels a text line's mask reaches past its edge, across and down.
const LINE_PAD: (f64, f64) = (6.0, 4.0);
/// How many line heights below a key's first line, or above its last, a
/// private key's mask reaches, and at least how many pixels; how wide it
/// is, at least.
const PEM_LINES: f64 = 14.0;
const PEM_MIN_HEIGHT: f64 = 160.0;
const PEM_MIN_WIDTH: f64 = 380.0;

/// The masks over the secrets among `lines` read from a picture `image`
/// pixels wide and high. A secret wrapped over two lines masks both; a
/// private key's header or footer masks the block it starts or ends.
pub fn text_masks(lines: &[ReadLine], image: (f64, f64)) -> Vec<Mask> {
    let (width, height) = image;
    let (pad_x, pad_y) = LINE_PAD;
    let line_mask = |line: &ReadLine| Mask {
        x: line.x * width - pad_x,
        y: (1.0 - line.y - line.height) * height - pad_y,
        width: line.width * width + pad_x * 2.0,
        height: line.height * height + pad_y * 2.0,
    };
    let mut masks = Vec::new();
    let mut masked = vec![false; lines.len()];

    for (at, line) in lines.iter().enumerate() {
        let upper = line.text.to_uppercase();
        let header = upper.contains("BEGIN") && upper.contains("PRIVATE KEY");
        let footer = upper.contains("-----END") && upper.contains("PRIVATE KEY-----");
        let top = (1.0 - line.y - line.height) * height;
        let tall = PEM_MIN_HEIGHT.max(line.height * height * PEM_LINES);
        let wide = (line.width * width * 1.4).max(PEM_MIN_WIDTH) + pad_x * 2.0;

        let mask = if header && contains_secret(&line.text) {
            // The key goes on below its header.
            Mask {
                x: line.x * width - pad_x,
                y: top - pad_y,
                width: wide,
                height: tall + line.height * height + pad_y * 2.0,
            }
        } else if footer {
            // The key came above its footer.
            Mask {
                x: line.x * width - pad_x,
                y: top - tall,
                width: wide,
                height: tall + line.height * height + pad_y,
            }
        } else if contains_secret(&line.text) {
            line_mask(line)
        } else {
            continue;
        };

        masks.push(mask);
        masked[at] = true;
    }

    // Lines from the top down, then left to right.
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&lines[a], &lines[b]);
        match (a.mid_y() - b.mid_y()).abs() > 0.002 {
            true => b.mid_y().total_cmp(&a.mid_y()),
            false => a.x.total_cmp(&b.x),
        }
    });

    for pair in order.windows(2) {
        let (i, j) = (pair[0], pair[1]);

        if masked[i] && masked[j] {
            continue;
        }

        let (upper, lower) = (&lines[i], &lines[j]);
        let line_height = ((upper.height + lower.height) / 2.0).max(0.004);
        let gap = upper.mid_y() - lower.mid_y();

        if !(0.0..=line_height * 2.2).contains(&gap)
            || !contains_secret(&format!("{}{}", upper.text, lower.text))
        {
            continue;
        }

        for at in [i, j] {
            if !masked[at] {
                masked[at] = true;
                masks.push(line_mask(&lines[at]));
            }
        }
    }

    masks
        .into_iter()
        .filter_map(|mask| clamp(mask, image))
        .collect()
}

/// How a picture's pixels lie in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub width: usize,
    pub height: usize,
    pub bytes_per_row: usize,
    /// Samples a pixel, colour and alpha.
    pub samples: usize,
    pub bytes_per_sample: usize,
    /// Which sample is alpha, when there is one.
    pub alpha: Option<usize>,
}

/// Paints `masks` opaque black into `pixels` laid out as `layout`. Fails
/// before painting when the pixels do not fit the layout.
pub fn paint(pixels: &mut [u8], layout: Layout, masks: &[Mask]) -> Result<(), String> {
    let pixel = layout.samples * layout.bytes_per_sample;
    let needed = layout
        .bytes_per_row
        .checked_mul(layout.height)
        .ok_or("The picture is too large to mask.")?;

    if pixels.len() < needed || layout.bytes_per_row < layout.width * pixel {
        return Err("The picture's pixels are not as described.".to_owned());
    }

    for mask in masks {
        let Some(mask) = clamp(*mask, (layout.width as f64, layout.height as f64)) else {
            continue;
        };
        // Pixel edges, taking in every pixel the mask touches.
        let (x0, y0) = (mask.x.floor() as usize, mask.y.floor() as usize);
        let (x1, y1) = (
            ((mask.x + mask.width).ceil() as usize).min(layout.width),
            ((mask.y + mask.height).ceil() as usize).min(layout.height),
        );

        for row in y0..y1 {
            let start = row * layout.bytes_per_row;

            for column in x0..x1 {
                let at = start + column * pixel;

                for sample in 0..layout.samples {
                    let value = match layout.alpha == Some(sample) {
                        true => 0xFF,
                        false => 0x00,
                    };
                    let from = at + sample * layout.bytes_per_sample;
                    pixels[from..from + layout.bytes_per_sample].fill(value);
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "../tests/desktop_privacy.rs"]
mod tests;
