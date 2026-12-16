//! What the Report a problem sheet shows, as `report/report-state.ts` has
//! it: the steps, the moves between them and the labels, with no drawing.

use thingy_report::{Answer, Draft, Period};

/// Where the sheet is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Form,
    Collecting,
    Files,
    Sending,
    Sent,
    Issue,
    Failed,
}

#[derive(Debug, Clone)]
pub struct ReportState {
    pub step: Step,
    pub text: String,
    pub period: Period,
    pub draft: Option<Draft>,
    pub reference: Option<String>,
    /// Whether `gh` is signed in, so the sent step offers the issue.
    pub gh: bool,
    pub issue_url: Option<String>,
    pub error: Option<String>,
}

impl Default for ReportState {
    fn default() -> Self {
        Self {
            step: Step::Form,
            text: String::new(),
            period: Period::Today,
            draft: None,
            reference: None,
            gh: false,
            issue_url: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ReportEvent {
    Text(String),
    Period(Period),
    Collect,
    Collected(Box<Draft>),
    Send,
    Sent { reference: String, gh: bool },
    Issued(String),
    Failed(String),
    Back,
}

/// The period chips, in order.
pub const PERIODS: [(Period, &str); 3] = [
    (Period::Hour, "Last hour"),
    (Period::Today, "Today"),
    (Period::Day, "Last day"),
];

/// The line under a failure when the issue timed out.
pub const ISSUE_HINT: &str = "Check GitHub before trying again: the issue may have opened.";

impl ReportState {
    /// Collecting or sending: the sheet stays open and its fields still.
    pub fn busy(&self) -> bool {
        matches!(self.step, Step::Collecting | Step::Sending)
    }

    /// Whether Send can go: on the files step with something to send.
    pub fn can_send(&self) -> bool {
        self.step == Step::Files && self.draft.as_ref().is_some_and(|d| !d.files.is_empty())
    }

    /// The sheet's title.
    pub fn title(&self) -> &'static str {
        match self.step {
            Step::Sent | Step::Issue => "Sent",
            _ => "Report a problem",
        }
    }

    /// The state after `event`. `Back` leaves a failure for the step it
    /// came from: the sent step once a reference is in, else the files,
    /// else the form.
    pub fn next(mut self, event: ReportEvent) -> Self {
        match event {
            ReportEvent::Text(text) => self.text = text,
            ReportEvent::Period(period) if self.step == Step::Form => self.period = period,
            ReportEvent::Period(_) => {}
            ReportEvent::Collect if matches!(self.step, Step::Form | Step::Failed) => {
                self.step = Step::Collecting;
                self.error = None;
            }
            ReportEvent::Collect => {}
            ReportEvent::Collected(draft) if self.step == Step::Collecting => {
                self.step = Step::Files;
                self.draft = Some(*draft);
            }
            ReportEvent::Collected(_) => {}
            ReportEvent::Send => {
                let again =
                    self.step == Step::Failed && self.draft.is_some() && self.reference.is_none();

                if self.can_send() || again {
                    self.step = Step::Sending;
                    self.error = None;
                }
            }
            ReportEvent::Sent { reference, gh } if self.step == Step::Sending => {
                self.step = Step::Sent;
                self.reference = Some(reference);
                self.gh = gh;
            }
            ReportEvent::Sent { .. } => {}
            ReportEvent::Issued(url) if self.reference.is_some() => {
                self.step = Step::Issue;
                self.issue_url = Some(url);
                self.error = None;
            }
            ReportEvent::Issued(_) => {}
            ReportEvent::Failed(error) => {
                self.step = Step::Failed;
                self.error = Some(error);
            }
            ReportEvent::Back if self.step == Step::Failed => {
                self.step = match () {
                    _ if self.reference.is_some() => Step::Sent,
                    _ if self.draft.is_some() => Step::Files,
                    _ => Step::Form,
                };
                self.error = None;
            }
            ReportEvent::Back => {}
        }

        self
    }

    /// The line under a failure when the issue timed out: it may have
    /// opened anyway.
    pub fn issue_hint(&self) -> Option<&'static str> {
        let timed_out = self
            .error
            .as_deref()
            .is_some_and(|e| e.contains("did not finish in time"));

        (self.step == Step::Failed && self.reference.is_some() && timed_out).then_some(ISSUE_HINT)
    }
}

/// How a machine's row reads its answer.
pub fn answer_label(answer: &Answer) -> String {
    match answer {
        Answer::Answered => "answered".into(),
        Answer::OlderNode => "older node".into(),
        Answer::Silent => "did not answer".into(),
        Answer::Offline { .. } => "offline".into(),
        Answer::Failed { reason } => format!("failed: {reason}"),
    }
}

/// Whether a machine's answer shows in the error color.
pub fn answer_bad(answer: &Answer) -> bool {
    matches!(answer, Answer::Silent | Answer::Failed { .. })
}

/// "512 B", "412 KB", "1.2 MB": a file's size, in units of 1024.
pub fn size_label(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: f64 = (KB * KB) as f64;

    if bytes < KB {
        return format!("{bytes} B");
    }

    if bytes < KB * KB {
        return format!("{} KB", (bytes as f64 / KB as f64).round());
    }

    let mb = bytes as f64 / MB;
    match mb < 10. {
        true => format!("{mb:.1} MB"),
        false => format!("{} MB", mb.round()),
    }
}

/// `text` split around each `[redacted]`, as byte ranges of the marks, for
/// drawing them apart.
pub fn redactions(text: &str) -> Vec<std::ops::Range<usize>> {
    const MARK: &str = "[redacted]";

    text.match_indices(MARK)
        .map(|(at, _)| at..at + MARK.len())
        .collect()
}
