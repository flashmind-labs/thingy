//! Hiding secrets the user typed into a command from what the assistant
//! reads: the secret itself and the usual ways a command could print it
//! encoded, each replaced by [`MARK`], or by a mark of its own such as
//! `[SECRET:GITHUB_TOKEN]` for a secret with a name.

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use secrecy::{ExposeSecret, SecretString};
use std::borrow::Cow;
use zeroize::Zeroizing;

/// What stands in for a secret.
pub const MARK: &str = "[secret]";

/// The forms of some secrets to hide, longest first, so a longer encoding
/// is hidden whole before a shorter form inside it.
#[derive(Default)]
pub struct Scrubber {
    /// Each form and what stands in for it.
    forms: Vec<(SecretString, String)>,
}

impl Scrubber {
    /// A scrubber for `secrets`, each hidden as [`MARK`].
    pub fn new<'a>(secrets: impl IntoIterator<Item = &'a SecretString>) -> Self {
        Self::named(secrets.into_iter().map(|secret| (MARK, secret)))
    }

    /// A scrubber for `secrets`, each hidden as the mark it comes with.
    pub fn named<'a>(secrets: impl IntoIterator<Item = (&'a str, &'a SecretString)>) -> Self {
        let mut forms: Vec<(SecretString, String)> = Vec::new();

        for (mark, secret) in secrets {
            for form in forms_of(secret.expose_secret()) {
                if !forms
                    .iter()
                    .any(|(kept, _)| kept.expose_secret() == form.as_str())
                {
                    forms.push((SecretString::from(form.as_str()), mark.to_owned()));
                }
            }
        }

        forms.sort_by_key(|(form, _)| std::cmp::Reverse(form.expose_secret().len()));
        Self { forms }
    }

    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    /// `text` with every form of the secrets replaced by its mark.
    pub fn scrub<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let mut text = Cow::Borrowed(text);

        for (form, mark) in &self.forms {
            let form = form.expose_secret();

            if text.contains(form) {
                text = Cow::Owned(text.replace(form, mark));
            }
        }

        text
    }

    /// How many bytes at the end of `output` could be the start of a secret
    /// whose rest has not arrived yet: a reader holds them back until it
    /// knows, so a secret split between two reads is still hidden.
    pub fn unfinished(&self, output: &[u8]) -> usize {
        self.forms
            .iter()
            .map(|(form, _)| {
                let form = form.expose_secret().as_bytes();
                let longest = form.len().saturating_sub(1).min(output.len());

                (1..=longest)
                    .rev()
                    .find(|len| output.ends_with(&form[..*len]))
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    }
}

/// The secret, and the forms a command would print it in: base64 (both
/// alphabets, with and without padding), hex in either case and
/// percent-encoded, each also for the secret with the newline or carriage
/// return a terminal adds, as `cat | base64` would encode it.
fn forms_of(secret: &str) -> Vec<Zeroizing<String>> {
    if secret.is_empty() {
        return Vec::new();
    }

    let mut forms = vec![Zeroizing::new(secret.to_owned())];
    let encoded = Zeroizing::new(utf8_percent_encode(secret, NON_ALPHANUMERIC).to_string());
    if encoded.as_str() != secret {
        forms.push(Zeroizing::new(encoded.replace("%20", "+")));
        forms.push(encoded);
    }

    for ending in ["", "\n", "\r", "\r\n"] {
        let bytes = Zeroizing::new([secret.as_bytes(), ending.as_bytes()].concat());

        for engine in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
            forms.push(Zeroizing::new(engine.encode(bytes.as_slice())));
        }

        let lower = Zeroizing::new(hex::encode(bytes.as_slice()));
        forms.push(Zeroizing::new(lower.to_uppercase()));
        forms.push(lower);
    }

    forms
}

#[cfg(test)]
#[path = "tests/scrub.rs"]
mod tests;
