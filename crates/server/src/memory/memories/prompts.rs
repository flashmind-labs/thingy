//! The prompts that learn memories from a reading and merge finished task logs.

use super::{Hit, days};
use crate::{protocol::MemorySource, store::MemoryRef};
use chrono::{DateTime, NaiveDate, Utc};
use std::fmt::Write;

/// The memories shown to a learner, with ids it can update or forget.
pub(super) fn write_known(text: &mut String, known: &[Hit]) {
    let _ = writeln!(text, "\nKnown memories:");

    if known.is_empty() {
        let _ = writeln!(text, "(none related)");
    }

    for h in known {
        let _ = writeln!(
            text,
            "- {} [{}, {}, {}]{}: {}",
            h.id,
            h.category,
            h.source.as_ref(),
            h.date,
            days(&h.valid),
            h.content
        );
    }
}

/// What the learner reads besides chats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingKind {
    Email,
    Slack,
}

impl ReadingKind {
    pub(crate) fn source(self) -> MemorySource {
        match self {
            ReadingKind::Email => MemorySource::Email {},
            ReadingKind::Slack => MemorySource::Slack {},
        }
    }

    pub(crate) fn intro(self) -> &'static str {
        match self {
            ReadingKind::Email => EMAIL_INTRO,
            ReadingKind::Slack => SLACK_INTRO,
        }
    }
}

/// An email or a Slack conversation for the learner.
pub struct Reading {
    pub kind: ReadingKind,
    /// Tells attempts apart in the log; never content.
    pub id: String,
    /// Searched to bring up the memories it may touch.
    pub query: String,
    /// What the learner reads, headed by what it is.
    pub text: String,
    /// When it was written.
    pub at: DateTime<Utc>,
    /// Structured references pointing back to this email or Slack thread.
    pub refs: Vec<MemoryRef>,
}

pub(super) const EMAIL_INTRO: &str = "You keep the long-term memory of Thingy, a personal assistant app. \
You get one email from the user's own mailbox: either sent by the user, or received by them. Decide what it \
teaches about the user that is worth remembering. Most emails teach nothing lasting, such as newsletters, \
marketing, notifications and routine receipts; then reply {\"ops\": []}. A quick screen let this email \
through because it might be about the user, but the screen is loose and you are the final judge. \
The older the email, the higher the bar: from an email more than a few weeks old keep only stable facts, like \
where the user lives, who they know, what they do and what they like, and nothing about what they were doing then.";

pub(super) const SLACK_INTRO: &str = "You keep the long-term memory of Thingy, a personal assistant app. \
You get a stretch of one Slack conversation around messages the user wrote, messages that mention them, or \
direct messages to them, with the user's own messages marked. Decide what it teaches about the user that is worth \
remembering. Most chat teaches nothing lasting, such as status updates, quick questions, links, jokes and small \
talk; then reply {\"ops\": []}. Facts about the user's work count, like their role, team and the projects they own, \
but not the day-to-day of tasks and tickets. One exception: a request made to the user with a date or deadline \
still ahead, like someone asking them to send something by Friday, is kept as a short fact naming who asked, with \
valid_until on that day. Drop requests without a date.";

/// How the learner judges and answers, whatever it reads.
pub(crate) const LEARN_RULES: &str = "Worth keeping: the user's name, the people in their life and how they relate, where \
they live and work, homes and property they own, their job and ongoing projects, stable likes, dislikes and dietary \
needs, health conditions and insurance, beliefs, religion and politics, money: the banks, investments and debts \
they have, residency and visas, routines, important dates, goals, and plans such as trips, visits and \
appointments that are still ahead. Only what the text clearly shows about the user, not about anyone else, and \
only what is still likely true today. \
Never keep one-off errands and admin (utilities, meters, deliveries, repairs, support requests), single \
payments and statements, events and episodes that only mattered at the time, plans that are already over by \
today, guesses (nothing \"likely\" or \"probably\"), general knowledge, or secrets and numbers such as \
passwords, codes, tokens, card, account, contract or ID numbers.
Known memories are listed with their ids. If a fact is already known, even in other words (the same address \
written another way), do nothing. If a known memory is already about the same person, project, place, or topic, \
fold the new detail into it (or update outdated wording) by id with the complete revised text, keeping every \
still-true detail instead of adding another fragment row. Forget a memory by id only when the text \
shows it is no longer true; never because the text does not mention it. Otherwise add one concise subject memory.
A fact that only holds for a while (a trip, a visit, a stay, an appointment, a temporary job) gets valid_from \
and/or valid_until as YYYY-MM-DD, worked out from the date the text was written. Lasting facts leave both out.
Write each memory as a concise self-contained third-person card (1 to 2 short sentences) about the user or subject, \
like \"Has a dog named Rex.\" or \"Works at Acme as a designer in Lisbon.\", in the language most known memories are in, \
English when there are none. Never translate a known memory.
Reply with only JSON: {\"ops\": [{\"op\": \"add\" | \"update\" | \"forget\", \"id\": string, \"content\": string, \
\"valid_from\": string, \"valid_until\": string, \"quote\": string}]}. \
id only for update and forget; content only for add and update. quote, for add and update, is the \
few words of the text that show the fact, copied exactly, at most 20 words. At most 5 ops.";

pub(crate) fn reading_prompt(known: &[Hit], reading: &Reading) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "Today: {}", Utc::now().format("%A %Y-%m-%d"));
    write_known(&mut text, known);
    let _ = writeln!(text, "\n{}", reading.text);
    text
}

/// How the log of one task becomes one summary memory.
pub(crate) const LOG_MERGE_SYSTEM: &str = "You merge the log of what Thingy, a personal assistant, did for the user in one chat on one day into one memory. Write one or two short sentences in the third person, in the language of the log, starting with the date you are given, then what was done and how it ended, keeping names, places, counts and folders (\"2026-03-14: Thingy cleaned the work mailbox: job applications moved to Jobs, newsletters trashed, 3 receipts restored.\"). Leave out each click and retry, and never copy secrets such as passwords, codes or card numbers. Answer with the memory only.";

/// The log of one chat on `day`, one line per memory, oldest first.
pub(crate) fn log_merge_prompt(day: NaiveDate, lines: &[String]) -> String {
    let mut text = format!("Date: {}\nLog:\n", day.format("%Y-%m-%d"));

    for line in lines {
        let _ = writeln!(text, "- {line}");
    }

    text
}
