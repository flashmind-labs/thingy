//! What the user said in one turn: phrases already settled, and the one
//! still coming in from the live transcript.

use crate::command::{Command, phrase_command, send_at_end, sentences, strip_send};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Turn {
    /// Phrases kept, in order. Commands never land here.
    said: Vec<String>,
    /// The transcript since the last pause.
    current: String,
}

/// How a phrase closed at a pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// Nothing new since the last pause.
    Nothing,
    /// Words kept as part of the message.
    Kept,
    /// The phrase was a command, taken out of the words.
    Command(Command),
}

impl Turn {
    /// Adds words the transcript gave.
    pub fn hear(&mut self, delta: &str) {
        self.current.push_str(delta);
    }

    pub fn is_empty(&self) -> bool {
        self.text().is_empty()
    }

    /// Whether words came in since the last pause.
    pub fn is_open(&self) -> bool {
        !self.current.trim().is_empty()
    }

    /// The words so far, without a send word at the end.
    pub fn text(&self) -> String {
        let mut parts: Vec<&str> = self.said.iter().map(|s| s.trim()).collect();
        parts.push(strip_send(self.current.trim()));
        parts.retain(|p| !p.is_empty());
        parts.join(" ")
    }

    /// Settles the phrase since the last pause. When its last sentence is
    /// a command on its own, or ends in a send word, the words before it
    /// are kept and the command is returned.
    pub fn close(&mut self) -> Closed {
        let current = std::mem::take(&mut self.current);
        let parts = sentences(&current);
        let Some((last, before)) = parts.split_last() else {
            return Closed::Nothing;
        };
        let (kept, command) = match phrase_command(last) {
            Some(command) => (before.concat(), Some(command)),
            None if send_at_end(last).is_some() => {
                (before.concat() + strip_send(last), Some(Command::Send))
            }
            None => (parts.concat(), None),
        };
        if !kept.trim().is_empty() {
            self.said.push(kept.trim().to_owned());
        }
        match command {
            Some(command) => Closed::Command(command),
            None => Closed::Kept,
        }
    }

    /// Drops every word.
    pub fn clear(&mut self) {
        self.said.clear();
        self.current.clear();
    }

    /// Adds `text`, typed, after the words as it is: it is never a command.
    pub fn add(&mut self, text: &str) {
        let said = self.text();
        self.clear();
        self.said.extend(
            [said.as_str(), text.trim()]
                .into_iter()
                .filter(|words| !words.is_empty())
                .map(str::to_owned),
        );
    }

    /// Puts `text`, said before, in front of the words.
    pub fn restore(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.said.insert(0, text.to_owned());
        }
    }
}
